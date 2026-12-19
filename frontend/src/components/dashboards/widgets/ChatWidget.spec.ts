/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ChatWidget from './ChatWidget.vue';
import { dashboardEventsKey } from '../WidgetFrame.vue';

// Scenarios de ChatWidget.sdd. Le widget rend `ContextChat` avec le `kind` et les
// `data` de l'écran (contexte project/sandbox/home) et relaie `turn-finished` au
// tableau via le canal `dashboardEventsKey` fourni par `DashboardRenderer`.
// `ContextChat` est remplacé par une souche qui enregistre ses props et son émetteur.

const chat = vi.hoisted(() => ({
  // La proxy reactive des props est conservée telle quelle : les assertions lisent
  // la valeur courante (les `data` d'une sandbox arrivent après GET /api/me).
  instances: [] as Array<{
    props: { kind: string; data: unknown };
    emit: (event: 'turn-finished' | 'update:session') => void;
  }>,
}));

vi.mock('../../ContextChat.vue', async () => {
  const { defineComponent, h } = await import('vue');
  return {
    default: defineComponent({
      name: 'ContextChatStub',
      props: {
        kind: { type: String, default: '' },
        data: { type: Object, default: () => ({}) },
      },
      emits: ['turn-finished', 'update:session'],
      setup(props, { emit }) {
        chat.instances.push({ props, emit });
        return () => h('div', { 'data-test': 'context-chat-stub' });
      },
    }),
  };
});

type Responder = (method: string, url: string, init?: RequestInit) => Response | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** Canal d'événements factice (contrat `DashboardEvents` de `WidgetFrame.vue`). */
function fakeEvents() {
  const listeners: Array<() => void> = [];
  return {
    listeners,
    events: {
      onTurnFinished(listener: () => void): () => void {
        listeners.push(listener);
        return () => {
          const i = listeners.indexOf(listener);
          if (i >= 0) listeners.splice(i, 1);
        };
      },
      emitTurnFinished(): void {
        for (const listener of [...listeners]) listener();
      },
    },
  };
}

beforeEach(() => {
  chat.instances = [];
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ChatWidget', () => {
  it('Scenario: contexte de l\'écran — un tableau de projet demo monte ContextChat avec kind project et data { project_name }', () => {
    const wrapper = mount(ChatWidget, { props: { config: {}, project: 'demo' } });
    expect(wrapper.find('[data-test="context-chat-stub"]').exists()).toBe(true);
    const instance = chat.instances.at(-1)!;
    expect(instance.props.kind).toBe('project');
    expect(instance.props.data).toEqual({ project_name: 'demo' });
  });

  it('Scenario: fin de tour — turn-finished de ContextChat est relaie au tableau', async () => {
    const { events } = fakeEvents();
    const spy = vi.fn();
    events.onTurnFinished(spy);
    mount(ChatWidget, {
      props: { config: {}, project: 'demo' },
      global: { provide: { [dashboardEventsKey]: events } },
    });
    chat.instances.at(-1)!.emit('turn-finished');
    await settle();
    expect(spy).toHaveBeenCalledTimes(1);
  });

  it('Contexte sandbox — kind sandbox et data { owner, sandbox } issues de GET /api/me', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/me') {
        return json({ k8s_owner_name: 'alice' });
      }
      return undefined;
    });
    mount(ChatWidget, { props: { config: {}, sandbox: 'sb-1' } });
    await settle();
    const instance = chat.instances.at(-1)!;
    expect(instance.props.kind).toBe('sandbox');
    expect(instance.props.data).toEqual({ owner: 'alice', sandbox: 'sb-1' });
  });

  it('Contexte home — sans project ni sandbox, kind home et data vide', () => {
    mount(ChatWidget, { props: { config: {} } });
    const instance = chat.instances.at(-1)!;
    expect(instance.props.kind).toBe('home');
    expect(instance.props.data).toEqual({});
  });
});

describe('ChatWidget — le_chat_est_borne_en_hauteur (DashboardScreen.sdd)', () => {
  // Garde sur le source : le conteneur du widget est une colonne flex bornée, jamais
  // un bloc (défaut vu au test du 2026-12-19 : `.chat-widget` en `display: block`
  // laissait le chat grandir hors de la colonne, la saisie sortait de l'écran).
  const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'ChatWidget.vue'), 'utf8');

  it('`.chat-widget` est une colonne flex bornée (display flex, column, min-height 0), pas un bloc avec overflow auto', () => {
    const rule = /\.chat-widget\s*\{([^}]*)\}/.exec(source)?.[1] ?? '';
    expect(rule, 'règle .chat-widget présente').not.toBe('');
    expect(rule).toMatch(/display\s*:\s*flex/);
    expect(rule).toMatch(/flex-direction\s*:\s*column/);
    expect(rule).toMatch(/min-height\s*:\s*0/);
    expect(rule, 'pas de défilement du conteneur (le défilement est interne au chat)').not.toMatch(
      /overflow[^:]*:\s*(auto|scroll)/,
    );
  });
});