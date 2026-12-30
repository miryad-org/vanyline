import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { mount } from '@vue/test-utils';
import { createAttachments, type AttachmentsRegistry } from '@vanyline/ui';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ArtifactView from './ArtifactView.vue';
import ArtifactFrame from './ArtifactFrame.vue';
import { routes } from '../../router';

// Scenarios de ArtifactView.sdd (page d'un artefact) : la page rend son contenu par
// `ArtifactFrame` et par lui seul, zoome (+, −, ajuster), se met en plein écran, permet
// de renommer et de supprimer (confirmé, `remove("artifacts", id)` puis retour à la
// liste), et gère les états vide / introuvable / erreur (Réessayer). Les données
// passent par `resourceClient` (`artifacts`) : le `fetch` global est mocké comme dans
// DashboardsWidget.spec.ts / DashboardScreen.spec.ts.

type Responder = (method: string, url: string, init?: RequestInit) => Response | Promise<Response> | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    // Fallback SPA de l'app : une URL erronée rend une page HTML en 200 et ne peut
    // donc pas passer inaperçue (comme dans DashboardScreen.spec.ts).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const settle = async (rounds = 6): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

/** Ligne `artifacts` (colonnes de `app/src/db/entities/artifacts.rs` — `format` vaut
 *  `html` ou `svg`, défaut `html`). */
function row(fields: Partial<{ id: number; title: string; html: string; format: 'html' | 'svg' }> = {}) {
  return {
    id: 7,
    owner_id: 1,
    project_id: 3,
    group: 'maquettes',
    title: 'Maquette accueil',
    format: 'html' as const,
    html: '<h1>Accueil</h1>',
    created_at: '2026-12-10T00:00:00Z',
    updated_at: '2026-12-11T00:00:00Z',
    ...fields,
  };
}

function createTestRouter(): Router {
  return createRouter({ history: createMemoryHistory(), routes });
}

function mountView(router: Router, projectName = 'foo', artifactId = 7) {
  return mount(ArtifactView, {
    props: { projectName, artifactId },
    global: { plugins: [router] },
  });
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ArtifactView', () => {
  it('état de chargement pendant la première lecture', async () => {
    let release: (() => void) | undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') {
        return gate.then(() => json(row()));
      }
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    expect(wrapper.find('[data-test="artifact-loading"]').exists()).toBe(true);
    release?.();
    await settle();
  });

  it('affiche le titre de l\'artefact', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    expect(wrapper.find('[data-test="artifact-title"]').text()).toBe('Maquette accueil');
  });

  it('Must: rend tout le contenu d\'artefact par ArtifactFrame et par lui seul', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    // Le HTML est passé au cadre…
    const frame = wrapper.findComponent(ArtifactFrame);
    expect(frame.exists(), 'ArtifactFrame monté').toBe(true);
    expect(frame.props('html')).toBe('<h1>Accueil</h1>');
    // …et nulle part ailleurs dans le DOM de la page : le `srcdoc` n'est pas parsé
    // par jsdom, donc toute occurrence du html HORS de l'attribut `srcdoc` trahit un
    // `v-html`. Les guillemets internes du `srcdoc` étant sérialisés en `&quot;`,
    // retirer l'attribut avant contrôle ne masque aucune fuite.
    const domWithoutSrcdoc = wrapper.html().replace(/ srcdoc="[^"]*"/g, '');
    expect(domWithoutSrcdoc).not.toContain('<h1>Accueil</h1>');
    expect(wrapper.find('iframe').exists()).toBe(true);
  });

  it('passe le format de l\'artefact au cadre : html par défaut', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    expect(wrapper.findComponent(ArtifactFrame).props('format')).toBe('html');
  });

  it('passe le format de l\'artefact au cadre : un dessin est rendu en svg', async () => {
    const svg = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>';
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') {
        return json(row({ format: 'svg', html: svg, title: 'Dessin' }));
      }
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    const frame = wrapper.findComponent(ArtifactFrame);
    expect(frame.exists()).toBe(true);
    expect(frame.props('format')).toBe('svg');
    expect(frame.props('html')).toBe(svg);
  });

  it('Scenario: zoom — la valeur de zoom passée au cadre change (+, −, ajuster)', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    const frame = () => wrapper.findComponent(ArtifactFrame);
    expect(frame().props('zoom')).toBe(1);

    await wrapper.find('[data-test="btn-zoom-in"]').trigger('click');
    expect(frame().props('zoom')).toBe(1.25);

    await wrapper.find('[data-test="btn-zoom-out"]').trigger('click');
    expect(frame().props('zoom')).toBe(1);

    await wrapper.find('[data-test="btn-zoom-in"]').trigger('click');
    await wrapper.find('[data-test="btn-zoom-in"]').trigger('click');
    expect(frame().props('zoom')).toBe(1.5);

    await wrapper.find('[data-test="btn-zoom-fit"]').trigger('click');
    expect(frame().props('zoom')).toBe(1);
  });

  it('plein écran : le bouton bascule l\'état et l\'attribut annoncé', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    const button = wrapper.find('[data-test="btn-fullscreen"]');
    expect(wrapper.classes()).not.toContain('artifact-view--fullscreen');
    expect(button.attributes('aria-pressed')).toBe('false');

    await button.trigger('click');
    expect(wrapper.classes()).toContain('artifact-view--fullscreen');
    expect(button.attributes('aria-pressed')).toBe('true');

    await button.trigger('click');
    expect(wrapper.classes()).not.toContain('artifact-view--fullscreen');
    expect(button.attributes('aria-pressed')).toBe('false');
  });

  it('renommer : PUT du corps complet fusionné (update de resourceClient), titre mis à jour', async () => {
    const current = row();
    const renamed = { ...current, title: 'Nouveau titre' };
    const seen: { method: string; url: string; body?: unknown }[] = [];
    setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(current);
      if (method === 'PUT' && url === '/api/v1/artifacts/7') {
        seen.push({ method, url, body: JSON.parse(String(init?.body)) });
        return json(renamed);
      }
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();

    await wrapper.find('[data-test="btn-rename"]').trigger('click');
    const input = wrapper.find<HTMLInputElement>('[data-test="rename-input"]');
    expect(input.exists()).toBe(true);
    expect(input.element.value).toBe('Maquette accueil');
    await input.setValue('Nouveau titre');
    await wrapper.find('[data-test="btn-rename-confirm"]').trigger('click');
    await settle();

    expect(seen).toHaveLength(1);
    expect(seen[0]?.body).toMatchObject({ ...current, title: 'Nouveau titre' });
    expect(wrapper.find('[data-test="artifact-title"]').text()).toBe('Nouveau titre');
  });

  it('renommer annulé : aucune requête d\'écriture', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    await wrapper.find('[data-test="btn-rename"]').trigger('click');
    await wrapper.find('[data-test="rename-input"]').setValue('Autre');
    await wrapper.find('[data-test="btn-rename-cancel"]').trigger('click');
    await settle();
    expect(seen).toEqual(['GET /api/v1/artifacts/7']);
  });

  it('Scenario: suppression confirmée — remove("artifacts", id) puis retour à la liste', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      if (method === 'DELETE' && url === '/api/v1/artifacts/7') return new Response(null, { status: 204 });
      return undefined;
    });
    const router = createTestRouter();
    await router.push('/p/foo/a/7');
    await router.isReady();
    const wrapper = mountView(router);
    await settle();

    // La suppression est confirmée : un premier clic n'écrit rien.
    await wrapper.find('[data-test="btn-delete"]').trigger('click');
    expect(wrapper.find('[data-test="btn-delete-confirm"]').exists()).toBe(true);
    expect(seen).toEqual(['GET /api/v1/artifacts/7']);

    await wrapper.find('[data-test="btn-delete-confirm"]').trigger('click');
    await settle();
    expect(seen).toEqual(['GET /api/v1/artifacts/7', 'DELETE /api/v1/artifacts/7']);
    // Retour à la liste : l'écran projet du projet de l'artefact.
    expect(router.currentRoute.value.name).toBe('project');
    expect(router.currentRoute.value.path).toBe('/p/foo');
  });

  it('Supprimer annulé : aucune requête de suppression', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    await wrapper.find('[data-test="btn-delete"]').trigger('click');
    await wrapper.find('[data-test="btn-delete-cancel"]').trigger('click');
    await settle();
    expect(seen).toEqual(['GET /api/v1/artifacts/7']);
  });

  it('Handle: état vide — « demandez à l\'assistant une maquette »', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row({ html: '' }));
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    const empty = wrapper.find('[data-test="artifact-empty"]');
    expect(empty.exists()).toBe(true);
    expect(empty.text()).toContain("demandez à l'assistant une maquette");
    expect(wrapper.findComponent(ArtifactFrame).exists()).toBe(false);
  });

  it('Handle: état introuvable — un 404 ne monte pas le cadre', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json({ message: 'introuvable' }, 404);
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    expect(wrapper.find('[data-test="artifact-not-found"]').exists()).toBe(true);
    expect(wrapper.findComponent(ArtifactFrame).exists()).toBe(false);
  });

  it('Handle: état erreur avec Réessayer — la nouvelle lecture ouvre l\'artefact', async () => {
    let calls = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') {
        calls += 1;
        if (calls === 1) return json({ message: 'panne' }, 500);
        return json(row());
      }
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    const error = wrapper.find('[data-test="artifact-error"]');
    expect(error.exists()).toBe(true);
    expect(error.text()).toContain('panne');
    expect(wrapper.findComponent(ArtifactFrame).exists()).toBe(false);

    await wrapper.find('[data-test="btn-retry"]').trigger('click');
    await settle();
    expect(calls).toBe(2);
    expect(wrapper.findComponent(ArtifactFrame).exists()).toBe(true);
  });

  it('relit l\'artefact quand artifactId change', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/8') return json(row({ id: 8, title: 'Deuxième' }));
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mount(ArtifactView, {
      props: { projectName: 'foo', artifactId: 7 },
      global: { plugins: [createTestRouter()] },
    });
    await settle();
    expect(wrapper.find('[data-test="artifact-title"]').text()).toBe('Maquette accueil');
    await wrapper.setProps({ artifactId: 8 });
    await settle();
    expect(wrapper.find('[data-test="artifact-title"]').text()).toBe('Deuxième');
  });
});

// -----------------------------------------------------------------------------
// Bouton « Envoyer à l'assistant » de la page d'un artefact
// (sendToAssistant.sdd, tâche 0.2.0 « boutons flux et artefact », Handles
// « artefact ») : la page joint une pièce `artefact` (titre ; son contenu
// source — le texte part tel quel) au registre `ide-attachments` injecté puis
// ouvre l'assistant — et n'envoie rien (Must not « envoyer un message »),
// n'émet aucune requête supplémentaire. Sans registre (tableau sans widget
// chat), le bouton n'est pas rendu (Exposes « null sans registre »). La moitié
// « diagnostic » du Scenario « joindre un diagnostic et un artefact » est
// verrouillée côté widget santé (CodeHealthWidget.spec.ts).
describe('sendToAssistant — bouton artefact (sendToAssistant.sdd)', () => {
  function mountWithRegistry(registry: AttachmentsRegistry, open: () => void) {
    return mount(ArtifactView, {
      props: { projectName: 'foo', artifactId: 7 },
      global: {
        plugins: [createTestRouter()],
        provide: { 'ide-attachments': registry, 'open-assistant': open },
      },
    });
  }

  it("Scenario: joindre un diagnostic et un artefact — la pièce `artefact` attend avec titre et contenu source ; rien n'est envoyé", async () => {
    const calls: string[] = [];
    setupFetch((method, url) => {
      calls.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });

    const registry = createAttachments();
    const takeSpy = vi.spyOn(registry, 'takeMessage');
    const open = vi.fn();
    const wrapper = mountWithRegistry(registry, open);
    await settle();

    // Bouton natif, nom accessible « Envoyer à l'assistant » (sendToAssistant.sdd, Must).
    const bouton = wrapper.find('[data-test="btn-send"]');
    expect(bouton.exists(), 'bouton rendu avec registre').toBe(true);
    expect(bouton.element!.tagName).toBe('BUTTON');
    expect(bouton.text()).toBe("Envoyer à l'assistant");

    await bouton.trigger('click');

    // Une pièce `artefact` attend dans la saisie : titre, contenu SOURCE tel
    // quel (sendToAssistant.sdd, Handles « artefact » ; Must « le texte part
    // tel quel, en texte »).
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'artefact',
      label: 'Maquette accueil',
      text: '<h1>Accueil</h1>',
    });
    // L'assistant est ouvert…
    expect(open).toHaveBeenCalledTimes(1);
    // …rien n'est envoyé : la composition (chemin de l'envoi) n'est jamais
    // appelée (sendToAssistant.sdd, Must not « envoyer un message »).
    expect(takeSpy).not.toHaveBeenCalled();
    // Aucune requête au-delà de la lecture initiale de la page.
    expect(calls).toEqual(['GET /api/v1/artifacts/7']);
  });

  it("sans chat à l'écran (aucun registre fourni) : aucun bouton « Envoyer à l'assistant »", async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/artifacts/7') return json(row());
      return undefined;
    });
    const wrapper = mountView(createTestRouter());
    await settle();
    expect(wrapper.find('[data-test="btn-send"]').exists()).toBe(false);
  });
});