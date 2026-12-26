<script setup lang="ts">
import { onMounted, onBeforeUnmount, useTemplateRef, inject } from 'vue';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import '@xterm/xterm/css/xterm.css';
import ContextMenu, { type ContextMenuEntry } from '../ContextMenu.vue';
import { openSandboxWs } from '../../api/sandboxWs';

const sandboxName = inject<string>('sandbox-name', '');

/** Événements du composant (ide.sdd, Scenario « exit ferme le terminal ») :
 *  `exit` — le shell s'est terminé (Close 1000 raison « exit » du serveur sur
 *  /ws/terminal) ; IdeShell en ferme l'onglet. */
const emit = defineEmits<{ exit: [] }>();

/** Jeton de couleur de `theme.css`, lu sur la racine du document ; `null` quand
 *  le jeton est absent — jamais remplacé par une couleur en dur (ide.sdd,
 *  Scenario « terminal au thème »). */
function token(name: string): string | null {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return value === '' ? null : value;
}

/** Thème xterm dérivé des jetons : `--bg` en fond, `--text` en texte et
 *  curseur, `--accent-bg` en sélection. Un jeton absent laisse la propriété
 *  vide — xterm alors garde la sienne, sans couleur inventée. */
function terminalTheme(): Record<string, string> {
  const theme: Record<string, string> = {};
  const background = token('--bg');
  if (background !== null) theme.background = background;
  const text = token('--text');
  if (text !== null) {
    theme.foreground = text;
    theme.cursor = text;
  }
  const selection = token('--accent-bg');
  if (selection !== null) theme.selectionBackground = selection;
  return theme;
}

const hostRef = useTemplateRef<HTMLDivElement>('host');
let term: Terminal | undefined;
let fit: FitAddon | undefined;
let resizeObserver: ResizeObserver | undefined;
let ws: WebSocket | undefined;

const terminalEntries: ContextMenuEntry[] = [
  { label: 'Copier', action: copySelection },
  { label: 'Coller', action: pasteClipboard },
];

defineExpose({ copySelection, pasteClipboard });

function copySelection(): void {
  if (!term || !navigator.clipboard) return;
  const text = term.getSelection();
  if (!text) return;
  void navigator.clipboard.writeText(text).catch(() => {});
}

function pasteClipboard(): void {
  if (!term || !ws || ws.readyState !== WebSocket.OPEN || !navigator.clipboard) return;
  void navigator.clipboard.readText()
    .then((text) => { ws?.send(new TextEncoder().encode(text)); })
    .catch(() => {});
}

function sendResize() {
  if (!term || !ws || ws.readyState !== WebSocket.OPEN) return;
  ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
}

onMounted(() => {
  term = new Terminal({
    fontFamily: 'ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace',
    fontSize: 12,
    // Couleurs du thème de l'application, lues sur la racine du document
    // (ide.sdd, Scenario « terminal au thème ») — aucune couleur en dur.
    theme: terminalTheme(),
    cursorBlink: true,
    scrollback: 200,
    // disableStdin retiré — l'entrée utilisateur part vers le PTY.
  });

  fit = new FitAddon();
  term.loadAddon(fit);
  term.open(hostRef.value!);
  // Le rendu WebGL dessine lui-même les glyphes « powerline » du prompt, sans
  // police particulière (ide.sdd). Sans WebGL, le rendu par défaut reste.
  try {
    const webgl = new WebglAddon();
    webgl.onContextLoss(() => webgl.dispose());
    term.loadAddon(webgl);
  } catch {
    // Navigateur sans WebGL.
  }
  fit.fit();

  resizeObserver = new ResizeObserver(() => {
    fit?.fit();
    sendResize();
  });
  resizeObserver.observe(hostRef.value!);

  // Connexion binaire dédiée — un ticket propre pour /ws/terminal (jamais
  // réutilisé depuis /ws/fs, cf. sandbox-ws-runtime).
  openSandboxWs(sandboxName, '/ws/terminal')
    .then((socket) => {
      ws = socket;
      // binaryType 'arraybuffer' : event.data des frames binaires est un
      // ArrayBuffer (sinon Blob) — nécessaire pour new Uint8Array(ev.data).
      ws.binaryType = 'arraybuffer';
      term!.onData((data) => ws!.send(new TextEncoder().encode(data)));
      ws.addEventListener('message', (ev: MessageEvent) => {
        if (typeof ev.data === 'string') return; // le serveur n'envoie que du binaire
        term!.write(new Uint8Array(ev.data));
      });
      // Fin du shell annoncée par le serveur (Close code 1000, raison
      // `exit`, sur /ws/terminal — sandbox/src/ws/terminal.rs) : émet
      // `exit`, qu'IdeShell traduit en fermeture de l'onglet (ide.sdd,
      // Scenario « exit ferme le terminal »). TOUTE autre coupure (autre
      // code, autre raison, pas de raison) n'émet rien : l'onglet et son
      // historique restent — une coupure ne ferme rien.
      ws.addEventListener('close', (ev: CloseEvent) => {
        if (ev.code === 1000 && ev.reason === 'exit') emit('exit');
      });
      // openSandboxWs ne résout qu'à l'event 'open' réel (cf. sandboxWs.ts) :
      // le socket est déjà OPEN ici, la taille initiale part immédiatement.
      sendResize();
    })
    .catch(() => {
      // ticket/ingress indisponible (dépendance d'infra) : terminal vide, pas de PTY.
    });
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  term?.dispose();
  ws?.close();
});
</script>

<template>
  <ContextMenu :entries="terminalEntries" fill>
    <div ref="host" class="terminal-host"></div>
  </ContextMenu>
</template>

<!-- Le conteneur est sur le fond du thème : l'éditeur de terminal se fond dans
     le panneau inférieur (ide.sdd, Scenario « terminal au thème »). -->
<style scoped>
.terminal-host {
  height: 100%;
  padding: 6px 0 0 8px;
  background: var(--bg);
}
</style>
