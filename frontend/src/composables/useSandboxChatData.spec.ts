import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises } from '@vue/test-utils';
import { ref } from 'vue';
import { useSandboxChatData } from './useSandboxChatData';

// Contrats `Exposes` de `panels/Chat.sdd` pour le composable : `data` vaut
// `{ owner, sandbox }` une fois `GET /api/me` répondu, `null` avant ; `error`
// porte un message lisible si la requête échoue ou si l'utilisateur n'a pas
// d'Owner. Le fetch est mocké : le vrai client API tourne dans le test.

const { fetchSpy } = vi.hoisted(() => ({ fetchSpy: vi.fn() }));
vi.stubGlobal('fetch', fetchSpy);

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

beforeEach(() => {
  fetchSpy.mockReset();
});

afterEach(() => {
  vi.clearAllMocks();
});

describe('useSandboxChatData', () => {
  it('data vaut { owner, sandbox } une fois GET /api/me répondu, null avant', async () => {
    fetchSpy.mockResolvedValue(jsonResponse({ k8s_owner_name: 'ana' }));

    const { data, error } = useSandboxChatData('web-dev');
    // Avant la réponse : rien.
    expect(data.value).toBeNull();
    expect(error.value).toBeNull();

    await flushPromises();
    expect(data.value).toEqual({ owner: 'ana', sandbox: 'web-dev' });
    expect(error.value).toBeNull();
  });

  it("error porte un message lisible si l'utilisateur n'a pas d'Owner", async () => {
    fetchSpy.mockResolvedValue(jsonResponse({ k8s_owner_name: null }));

    const { data, error } = useSandboxChatData('web-dev');
    await flushPromises();

    expect(data.value).toBeNull();
    expect(error.value).toMatch(/owner/i);
  });

  it('error porte un message lisible si la requête échoue', async () => {
    fetchSpy.mockResolvedValue(jsonResponse({ error: 'boom' }, 500));

    const { data, error } = useSandboxChatData('web-dev');
    await flushPromises();

    expect(data.value).toBeNull();
    expect(error.value).toBeTruthy();
  });

  it('relance la requête quand le nom de la sandbox change', async () => {
    // Une `Response` neuve par appel : son corps ne se lit qu'une fois.
    fetchSpy.mockImplementation(async () => jsonResponse({ k8s_owner_name: 'ana' }));

    const sandboxName = ref('web-dev');
    const { data, error } = useSandboxChatData(sandboxName);
    await flushPromises();
    expect(data.value).toEqual({ owner: 'ana', sandbox: 'web-dev' });

    sandboxName.value = 'api';
    await flushPromises();
    expect(data.value).toEqual({ owner: 'ana', sandbox: 'api' });
    expect(error.value).toBeNull();
  });
});