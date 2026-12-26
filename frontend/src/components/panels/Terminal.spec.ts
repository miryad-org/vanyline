/* eslint-disable @typescript-eslint/no-explicit-any */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import Terminal from './Terminal.vue';
import { openSandboxWs } from '../../api/sandboxWs';

// vi.hoisted : exécuté avant vi.mock — mêmes références entre module et test.
const { terminalInstances, wsInstances, resizeInstances } = vi.hoisted(() => {
  const terminalInstances: Array<{
    onDataCb?: (d: string) => void;
    written: unknown[];
    cols: number;
    rows: number;
    options: Record<string, unknown>;
    openedWith?: HTMLElement;
  }> = [];
  const wsInstances: Array<{
    url: string;
    binaryType: string;
    readyState: number;
    sent: unknown[];
    listeners: Record<string, any[]>;
    addEventListener(t: string, cb: (ev: any) => void): void;
    emitMessage(ev: any): void;
    close(): void;
  }> = [];
  const resizeInstances: Array<{ cb: () => void }> = [];

  return {
    terminalInstances,
    wsInstances,
    resizeInstances,
  };
});

vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    onDataCb?: (d: string) => void;
    written: unknown[] = [];
    options: Record<string, unknown>;
    openedWith?: HTMLElement;

    constructor(opts: Record<string, unknown>) {
      this.options = opts;
      (terminalInstances as any).push(this as any);
    }

    loadAddon() {}
    open(el: HTMLElement) {
      this.openedWith = el;
    }

    getSelection() {
      return '';
    }

    onData(cb: (d: string) => void) {
      this.onDataCb = cb;
    }

    write(data: unknown) {
      this.written.push(data);
    }

    dispose() {}
  },
}));

vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fit() {}
  },
}));

// Addon WebGL : `available` simule un navigateur avec ou sans WebGL.
const webgl = vi.hoisted(() => ({ available: true, created: 0 }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    constructor() {
      if (!webgl.available) throw new Error('WebGL indisponible');
      webgl.created += 1;
    }
    onContextLoss() {}
    dispose() {}
  },
}));

vi.mock('../../api/sandboxWs', () => ({
  openSandboxWs: vi.fn(),
}));

// Stubs globaux : ResizeObserver + WebSocket (OPEN = 1).
const g = globalThis as { ResizeObserver?: unknown; ResizeObserverStub?: unknown };
g.ResizeObserver = g.ResizeObserverStub =
  class ResizeObserverStub {
    cb: () => void;
    // eslint-disable-next-line @typescript-eslint/no-unused-vars
    constructor(cb: () => void) {
      this.cb = cb;
      (resizeInstances as any[]).push({ cb });
    }
    observe() {}
    disconnect() {}
  };

class FakeWebSocket {
  static CONNECTING = 0;
  static OPEN = 1;
  listeners: Record<string, any[]> = {};
  url: string;
  binaryType = '';
  // CONNECTING au départ, comme un vrai WebSocket — la promesse d'ouverture
  // se résout à la construction, pas à l'ouverture réelle (cf. Terminal.vue).
  readyState = 0;
  sent: unknown[] = [];

  constructor(url: string) {
    this.url = url;
    (wsInstances as any[]).push(this as any);
  }

  addEventListener(type: string, cb: (ev: any) => void) {
    (this.listeners[type] ??= []).push(cb);
  }

  removeEventListener(_type: string, _cb: (ev: any) => void) {
    /* no-op */
  }

  send(data: unknown) {
    this.sent.push(data);
  }

  emitMessage(data: unknown) {
    for (const cb of [...(this.listeners['message'] ?? [])]) {
      cb({ data });
    }
  }

  /** Simule l'event 'open' réel — readyState passe à OPEN et les listeners
   *  { once: true } enregistrés (ex. sendResize dans Terminal.vue) se déclenchent. */
  emitOpen() {
    this.readyState = FakeWebSocket.OPEN;
    for (const cb of [...(this.listeners['open'] ?? [])]) {
      cb({});
    }
  }

  /** Simule la trame Close reçue du serveur (event 'close' avec code et
   *  raison — le CloseEvent du navigateur) : readyState passe à CLOSED.
   *  Scenario « exit ferme le terminal » (ide.sdd) : le serveur annonce la
   *  fin du shell par Close 1000 raison « exit » ; toute autre fin ferme
   *  sans message applicatif. */
  emitClose(code: number, reason: string) {
    this.readyState = 3; // CLOSED
    for (const cb of [...(this.listeners['close'] ?? [])]) {
      cb({ code, reason });
    }
  }

  close() {}
}

vi.stubGlobal('WebSocket', FakeWebSocket);

function flushTwo() {
  return Promise.resolve().then(() => Promise.resolve());
}

describe('Terminal.vue — PTY réel', () => {
  afterEach(() => {
    (openSandboxWs as any).mockClear();
    (terminalInstances as any[]).length = 0;
    (wsInstances as any[]).length = 0;
    (resizeInstances as any[]).length = 0;
    delete (globalThis as any).navigator.clipboard;
  });

  it('term.open() reçoit le vrai DOM node .terminal-host (régression : le wrapper du menu contextuel pouvait le laisser undefined)', async () => {
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    const wrapper = mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });
    await flushTwo();

    expect(terminalInstances[0]?.openedWith).toBeInstanceOf(HTMLElement);
    expect(terminalInstances[0]?.openedWith).toBe(wrapper.get('.terminal-host').element);
  });

  it("menu contextuel du terminal expose Copier et Coller", async () => {
    const spyClipboard = {
      writeText: vi.fn().mockResolvedValue(undefined),
      readText: vi.fn(),
    };
    Object.defineProperty(navigator, 'clipboard', { value: spyClipboard, configurable: true });

    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    const wrapper = mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    const el = wrapper.get('.terminal-host');
    el.trigger('contextmenu');
    await flushTwo();

    expect(document.body.querySelectorAll('[role="menuitem"]')).toHaveLength(2);
    expect(document.body.querySelector('[role="menuitem"]')?.textContent).toBe('Copier');
    const items = document.body.querySelectorAll('[role="menuitem"]');
    expect(items[1]?.textContent).toBe('Coller');
  });

  it('Copier écrit la sélection xterm dans le presse-papiers', async () => {
    const spyClipboard = {
      writeText: vi.fn().mockResolvedValue(undefined),
      readText: vi.fn(),
    };
    Object.defineProperty(navigator, 'clipboard', { value: spyClipboard, configurable: true });

    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    const wrapper = mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    (terminalInstances[0] as any).getSelection = vi.fn(() => 'abc');
    wrapper.vm.copySelection();
    await flushTwo();

    expect(spyClipboard.writeText).toHaveBeenCalledWith('abc');
  });

  it('Copier sans sélection n\'écrit rien', async () => {
    const spyClipboard = {
      writeText: vi.fn().mockResolvedValue(undefined),
      readText: vi.fn(),
    };
    Object.defineProperty(navigator, 'clipboard', { value: spyClipboard, configurable: true });

    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    const wrapper = mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    (terminalInstances[0] as any).getSelection = vi.fn(() => '');
    wrapper.vm.copySelection();
    await flushTwo();

    expect(spyClipboard.writeText).not.toHaveBeenCalled();
  });

  it('Coller envoie le texte au PTY via le canal WS', async () => {
    const spyClipboard = {
      writeText: vi.fn(),
      readText: vi.fn().mockResolvedValue('collé'),
    };
    Object.defineProperty(navigator, 'clipboard', { value: spyClipboard, configurable: true });

    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    const wrapper = mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    wrapper.vm.pasteClipboard();
    await flushTwo();

    expect(ws.sent).toContainEqual(new TextEncoder().encode('collé'));
  });

  it('ouvre une connexion /ws/terminal dédiée', async () => {
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen(); // openSandboxWs ne résout qu'à l'event 'open' réel (cf. sandboxWs.ts)
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    expect(openSandboxWs).toHaveBeenCalledWith('foo', '/ws/terminal');
    expect((wsInstances as any[]).length).toBe(1);
    const w = (wsInstances as any[])[0];
    expect(w.binaryType).toBe('arraybuffer');
    expect(w.listeners['message']).toHaveLength(1);
  });

  it("envoie le resize initial dès la résolution — le socket est déjà OPEN", async () => {
    // openSandboxWs (cf. sandboxWs.ts) ne résout sa promesse qu'à l'event
    // 'open' réel du WebSocket — jamais à sa construction (CONNECTING).
    // Terminal.vue peut donc envoyer dès son .then(), sans attendre un
    // second event local.
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    expect(ws.readyState).toBe(FakeWebSocket.OPEN);
    expect(ws.sent).toHaveLength(1);
    expect(ws.sent[0]).toBe('{"type":"resize","cols":80,"rows":24}');
  });

  it('entrée utilisateur → frame binaire', async () => {
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    const term = (terminalInstances as any[])[0];
    expect(term.onDataCb).toBeDefined();

    // Simuler un input utilisateur
    term.onDataCb!('x');
    // ws.sent contient d'abord le resize initial, puis la frame data
    expect(ws.sent.length).toBeGreaterThanOrEqual(2);
    // La dernière frame est celle de l'entrée utilisateur
    const expectedBytes = new TextEncoder().encode('x');
    const last = ws.sent[ws.sent.length - 1] as unknown;
    expect(last).toEqual(expectedBytes);
  });

  it('frame binaire entrante → term.write(Uint8Array)', async () => {
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    const term = (terminalInstances as any[])[0];
    expect(term.onDataCb).toBeDefined();

    // Déclenche le handler message sur le ws
    ws.emitMessage(new Uint8Array([104, 105]));

    const written = (term as any)?.written?.[0];
    const expected = new Uint8Array([104, 105]);
    expect(written).toEqual(expected);
  });

  it('resize → frame texte {"type":"resize",cols,rows}', async () => {
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));

    mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo(); // envoie le resize initial (socket déjà OPEN)

    const term = (terminalInstances as any[])[0];
    expect(term.onDataCb).toBeDefined();

    (term as any).cols = 100;
    (term as any).rows = 40;
    resizeInstances[0].cb();

    // après resize, ws.sent contient au moins 2 frames
    expect(ws.sent.length).toBeGreaterThanOrEqual(2);
    const msg = ws.sent[ws.sent.length - 1];
    expect(msg).toBe('{"type":"resize","cols":100,"rows":40}');
  });

  it('échec du ticket → terminal vide sans crash', async () => {
    (openSandboxWs as any).mockRejectedValueOnce(new Error('ticket'));

    mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });

    await flushTwo();

    // Le ws du composant n'a pas été connecté (rejet du ticket).
    expect((wsInstances as any[]).length).toBe(0);
  });

  // Scenario « terminal au thème » (ide.sdd) : xterm reçoit `--bg` en fond,
  // `--text` en texte et curseur, `--accent-bg` en sélection, lus sur la racine
  // du document ; un jeton absent est omis, jamais remplacé par une couleur en
  // dur ; le conteneur du terminal est sur `--bg`.
  describe('Scenario: terminal au thème', () => {
    const TOKENS: Record<string, string> = {
      '--bg': '#0f1012',
      '--text': '#e8eaed',
      '--accent-bg': '#1f2547',
    };

    function setTokens(tokens: Record<string, string>): void {
      for (const [name, value] of Object.entries(tokens)) {
        document.documentElement.style.setProperty(name, value);
      }
    }

    function clearTokens(): void {
      for (const name of Object.keys(TOKENS)) {
        document.documentElement.style.removeProperty(name);
      }
    }

    /** Monte un terminal (ticket déjà ouvert) et rend les options passées à
     *  `new Terminal(...)`. */
    async function mountTerminal(): Promise<Record<string, unknown>> {
      const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
      ws.emitOpen();
      (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));
      mount(Terminal, { global: { provide: { 'sandbox-name': 'foo' } } });
      await flushTwo();
      return ((terminalInstances[0] as any)?.options ?? {}) as Record<string, unknown>;
    }

    afterEach(() => {
      clearTokens();
    });

    it('xterm reçoit --bg, --text et --accent-bg lus sur la racine du document', async () => {
      setTokens(TOKENS);

      const options = await mountTerminal();

      expect(options.theme).toEqual({
        background: '#0f1012',
        foreground: '#e8eaed',
        cursor: '#e8eaed',
        selectionBackground: '#1f2547',
      });
    });

    it('un jeton absent est omis, jamais remplacé par une couleur en dur', async () => {
      // Aucun jeton d'accent : la sélection n'est pas déclarée (xterm garde la
      // sienne), mais aucune couleur en dur n'apparaît.
      setTokens({ '--bg': TOKENS['--bg'] ?? '', '--text': TOKENS['--text'] ?? '' });

      const options = await mountTerminal();

      expect(options.theme).toEqual({
        background: '#0f1012',
        foreground: '#e8eaed',
        cursor: '#e8eaed',
      });
    });

    it('racine sans jeton : aucune couleur passée à xterm', async () => {
      const options = await mountTerminal();

      expect(options.theme).toEqual({});
    });

    it('le conteneur du terminal est sur --bg', () => {
      const source = readFileSync(
        join(dirname(fileURLToPath(import.meta.url)), 'Terminal.vue'),
        'utf8',
      );
      const host = /(?:^|\})\s*\.terminal-host\s*\{([^}]*)\}/m.exec(source)?.[1] ?? '';
      expect(host).toMatch(/background:\s*var\(--bg\)/);
      expect(host).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    });
  });
});

// Scenario « exit ferme le terminal » (ide.sdd, tâche 0.2.0) : le serveur
// annonce la fin du shell par une trame Close code 1000, raison `exit`, sur
// /ws/terminal (sandbox/src/ws/terminal.rs). Terminal écoute l'event `close`
// du socket et émet `exit` UNIQUEMENT pour ce couple (code 1000 + raison
// « exit ») ; IdeShell en ferme l'onglet. Toute autre coupure de connexion
// (autre code, autre raison, pas de raison) n'émet rien : l'onglet et son
// historique restent — une coupure ne ferme rien.
describe('Terminal.vue — Scenario « exit ferme le terminal »', () => {
  afterEach(() => {
    (openSandboxWs as any).mockClear();
    (terminalInstances as any[]).length = 0;
    (wsInstances as any[]).length = 0;
    (resizeInstances as any[]).length = 0;
  });

  /** Monte un terminal avec une connexion /ws/terminal ouverte. */
  async function mountConnected(): Promise<{
    wrapper: VueWrapper;
    ws: FakeWebSocket;
  }> {
    const ws = new FakeWebSocket('wss://example.com/ws/terminal?ticket=abc');
    ws.emitOpen();
    (openSandboxWs as any).mockImplementation(() => Promise.resolve(ws));
    const wrapper = mount(Terminal, {
      global: { provide: { 'sandbox-name': 'foo' } },
    });
    await flushTwo();
    return { wrapper, ws };
  }

  it('Close 1000 avec raison « exit » → émet exit (le shell est terminé)', async () => {
    const { wrapper, ws } = await mountConnected();

    ws.emitClose(1000, 'exit');

    expect(wrapper.emitted('exit')).toHaveLength(1);
  });

  it('Close sans cette raison (1006 — coupure réseau) : n\'émet pas exit, la coupure ne ferme rien', async () => {
    const { wrapper, ws } = await mountConnected();

    ws.emitClose(1006, '');

    expect(wrapper.emitted('exit')).toBeUndefined();
  });

  it('Close 1000 avec une autre raison : n\'émet pas exit (seul « exit » ferme)', async () => {
    const { wrapper, ws } = await mountConnected();

    ws.emitClose(1000, 'part autre chose');

    expect(wrapper.emitted('exit')).toBeUndefined();
  });
});

describe('Terminal — glyphes powerline (ide.sdd, Scenario « glyphes powerline au terminal »)', () => {
  afterEach(() => {
    webgl.available = true;
  });

  it.each([true, false])('WebGL disponible : %s — le terminal s’ouvre dans les deux cas', (available) => {
    webgl.available = available;
    webgl.created = 0;
    terminalInstances.length = 0;
    vi.mocked(openSandboxWs).mockReturnValue(new Promise(() => {}));

    const wrapper = mount(Terminal);

    expect(terminalInstances[0]?.openedWith).toBeDefined();
    expect(webgl.created).toBe(available ? 1 : 0);
    wrapper.unmount();
  });
});
