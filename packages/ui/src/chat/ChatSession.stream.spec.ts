import { afterEach, describe, expect, it } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import type { UIMessageChunk } from 'ai';
import ChatSession from './ChatSession.vue';

// Vrai `useChat` (contrairement à `ChatSession.spec.ts`, qui le mocke avec un
// `ref` profond et ne peut donc pas voir un défaut de rafraîchissement) :
// seuls le transport et le rendu markdown (asynchrone) sont doublés.
const mounted: VueWrapper[] = [];

afterEach(() => {
  while (mounted.length > 0) mounted.pop()!.unmount();
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 10));
  await flushPromises();
}

describe('ChatSession — flux', () => {
  it('chaque_fragment_est_affiche', async () => {
    let controller!: ReadableStreamDefaultController<UIMessageChunk>;
    const stream = new ReadableStream<UIMessageChunk>({
      start: (c) => {
        controller = c;
      },
    });
    const wrapper = mount(ChatSession, {
      props: { conversationId: 'conv-flux' },
      global: {
        provide: {
          'vanyline.chatBackend': { loadMessages: async () => [] },
          'vanyline.chatTransport': {
            sendMessages: async () => stream,
            reconnectToStream: async () => null,
          },
        },
        stubs: { ChatMarkdown: { props: ['text'], template: '<div class="md">{{ text }}</div>' } },
      },
    });
    mounted.push(wrapper);
    await settle();

    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });

    async function push(chunk: UIMessageChunk): Promise<void> {
      controller.enqueue(chunk);
      await settle();
    }
    const reasoning = () => wrapper.find('.chat-message-list__reasoning-text');
    const text = () => wrapper.find('.md');

    await push({ type: 'start' });
    await push({ type: 'reasoning-start', id: 'r' });
    await push({ type: 'reasoning-delta', id: 'r', delta: 'je ' });
    expect(reasoning().element.textContent).toBe('je ');
    await push({ type: 'reasoning-delta', id: 'r', delta: 'pense' });
    expect(reasoning().text()).toBe('je pense');

    await push({ type: 'reasoning-end', id: 'r' });
    await push({ type: 'text-start', id: 't' });
    await push({ type: 'text-delta', id: 't', delta: 'un' });
    expect(text().text()).toBe('un');
    await push({ type: 'text-delta', id: 't', delta: ' deux' });
    expect(text().text()).toBe('un deux');

    await push({ type: 'text-end', id: 't' });
    await push({ type: 'finish' });
    controller.close();
    await settle();
  });
});
