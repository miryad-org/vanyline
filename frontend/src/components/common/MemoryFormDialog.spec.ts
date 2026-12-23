import { flushPromises, mount } from '@vue/test-utils';
import { defineComponent, h } from 'vue';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MemoryEntry, MemoryScope } from '../../api/memoryClient';
// Source du SFC : tests de structure (le rendu réel n'est pas vérifié en jsdom),
// comme dans MemoryWidget.spec.ts.
import formSource from './MemoryFormDialog.vue?raw';
import MemoryFormDialog from './MemoryFormDialog.vue';

// Scenarios « ajouter et modifier » de MemorySettingsScreen.sdd et « ajout et
// modification » de MemoryWidget.sdd, côté formulaire partagé : titre requis, corps ;
// création → `createMemory(scope, { id, title, body })` (l'`id` vient de
// `generateMemoryId`) ; modification → `updateMemory(id, scope, { title, body })` ;
// succès → `saved` (la ligne apparaît ou se met à jour côté appelant) et fermeture ;
// erreur affichée DANS le formulaire, saisie conservée.
//
// Tâches « Refus lisibles » et « Envoi en cours » (MemorySettingsScreen.sdd) : la
// REST de la crate rend ses erreurs en `text/plain` (pas en JSON) — le formulaire
// traduit par statut (422, 409, 404 ; autre statut : message du client), saisie
// conservée ; pendant la requête le formulaire ne se ferme pas (Annuler désactivé,
// Échap et clic extérieur sans effet) — une réponse tardive ne peut pas viser un
// autre formulaire. Les réponses d'erreur sont simulées en `text/plain`, via le
// VRAI client (fetch mocké) pour les refus.

const mocks = vi.hoisted(() => ({
  createMemory: vi.fn(),
  updateMemory: vi.fn(),
  generateMemoryId: vi.fn(),
}));

// Module original capturé : les tests « refus lisibles » pilotent le VRAI client
// avec un fetch simulé — les réponses `text/plain` de la crate atteignent le
// composant comme en production.
const real = vi.hoisted(() => ({
  mod: undefined as undefined | typeof import('../../api/memoryClient'),
}));

// Le module n'est mocké que sur les trois fonctions d'écriture ; le reste (types,
// fonctions de lecture) reste réel.
vi.mock('../../api/memoryClient', async (importOriginal) => {
  const original = await importOriginal<typeof import('../../api/memoryClient')>();
  real.mod = original;
  return {
    ...original,
    ...mocks,
  };
});

const USER_SCOPE: MemoryScope = { level: 'user' };
const PROJET_SCOPE: MemoryScope = { level: 'shared', reference: 'demo' };

type FormProps = InstanceType<typeof MemoryFormDialog>['$props'];

/** Hôte reflétant `v-model:open` et capturant `saved`, comme les appelants réels
 *  (widget, écran des paramètres) : la fermeture effective est observable. Le
 *  portail reka-ui rend son contenu après le montage : flush avant de lire. */
async function mountForm(overrides: Partial<FormProps> = {}) {
  const state = { open: true, saved: [] as MemoryEntry[] };
  const Host = defineComponent({
    setup() {
      return () =>
        h(MemoryFormDialog, {
          ...overrides,
          open: state.open,
          'onUpdate:open': (v: boolean) => {
            state.open = v;
          },
          onSaved: (entry: MemoryEntry) => {
            state.saved.push(entry);
          },
        } as FormProps);
    },
  });
  const wrapper = mount(Host);
  await flushPromises();
  return { wrapper, state };
}

// Le contenu du dialogue est téléporté hors du wrapper (DialogShell, reka-ui) :
// les contrôles se lisent et s'actionnent depuis le document, comme dans
// MemoryWidget.spec.ts.

function fieldEl(test: string): HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement {
  const el = document.querySelector<HTMLElement>(`[data-test="${test}"]`);
  if (el === null) throw new Error(`élément absent : ${test}`);
  return el as HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement;
}

async function setField(test: string, value: string): Promise<void> {
  const el = fieldEl(test);
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  await flushPromises();
}

async function clickButton(test: string): Promise<void> {
  fieldEl(test).click();
  await flushPromises();
}

function fieldValue(test: string): string {
  return (fieldEl(test) as HTMLInputElement).value;
}

/** Route l'écriture via le VRAI client (`createMemory`/`updateMemory` réels) : les
 *  réponses fetch simulées atteignent le composant comme en production. */
function useRealClient(): void {
  mocks.createMemory.mockImplementation(
    (scope: MemoryScope, entry: { id: string; title: string; body: string }) =>
      real.mod!.createMemory(scope, entry),
  );
  mocks.updateMemory.mockImplementation(
    (id: string, scope: MemoryScope, entry: { title: string; body: string }) =>
      real.mod!.updateMemory(id, scope, entry),
  );
}

/** Réponse d'erreur de la crate en `text/plain` (pas en JSON) : le client ne rend
 *  donc que le statut (`HTTP <status>`). */
function mockPlainError(status: number, texte: string) {
  return vi
    .spyOn(globalThis, 'fetch')
    .mockResolvedValue(new Response(texte, { status, headers: { 'Content-Type': 'text/plain' } }));
}

beforeEach(() => {
  mocks.generateMemoryId.mockReturnValue('id-genre-xxxxxx');
});

afterEach(() => {
  // DialogShell se téléporte hors du wrapper : nettoyage du corps du document.
  document.body.querySelectorAll('[role="dialog"]').forEach((d) => d.remove());
  vi.restoreAllMocks();
  mocks.createMemory.mockReset();
  mocks.updateMemory.mockReset();
  mocks.generateMemoryId.mockReset();
});

describe('MemoryFormDialog — formulaire partagé (MémoireSettingsScreen.sdd, MemoryWidget.sdd)', () => {
  it('création : createMemory(scope, {id, title, body}) avec l\'id généré ; saved émis, formulaire fermé', async () => {
    const entry: MemoryEntry = { id: 'id-genre-xxxxxx', title: 'Ma note', body: 'du corps' };
    mocks.createMemory.mockResolvedValue(entry);

    const { state } = await mountForm({ mode: 'create', scope: USER_SCOPE });
    await setField('memory-form-title', 'Ma note');
    await setField('memory-form-body', 'du corps');
    await clickButton('memory-form-submit');

    expect(mocks.generateMemoryId).toHaveBeenCalledWith('Ma note');
    expect(mocks.createMemory).toHaveBeenCalledWith(USER_SCOPE, {
      id: 'id-genre-xxxxxx',
      title: 'Ma note',
      body: 'du corps',
    });
    expect(mocks.updateMemory).not.toHaveBeenCalled();
    expect(state.saved).toEqual([entry]);
    expect(state.open).toBe(false);
  });

  it('modification : champs préremplis (titre, corps) puis updateMemory(id, scope, {title, body})', async () => {
    const entry: MemoryEntry = { id: 'm-1', title: 'Nouveau titre', body: 'ac' };
    mocks.updateMemory.mockResolvedValue(entry);

    const { state } = await mountForm({
      mode: 'edit',
      scope: PROJET_SCOPE,
      id: 'm-1',
      title: 'Ancien titre',
      body: 'ac',
    });
    // Préremplissage : le formulaire ouvre sur le contenu existant.
    expect(fieldValue('memory-form-title')).toBe('Ancien titre');
    expect(fieldValue('memory-form-body')).toBe('ac');

    await setField('memory-form-title', 'Nouveau titre');
    await clickButton('memory-form-submit');

    expect(mocks.updateMemory).toHaveBeenCalledWith('m-1', PROJET_SCOPE, {
      title: 'Nouveau titre',
      body: 'ac',
    });
    expect(mocks.createMemory).not.toHaveBeenCalled();
    expect(state.saved).toEqual([entry]);
    expect(state.open).toBe(false);
  });

  it('422 : refus lisible traduit par statut (réponse text/plain), saisie conservée', async () => {
    useRealClient();
    const fetchSpy = mockPlainError(422, 'titre de 201 caractères');

    const { state } = await mountForm({ mode: 'create', scope: USER_SCOPE });
    await setField('memory-form-title', 'Ma note');
    await setField('memory-form-body', 'du corps');
    await clickButton('memory-form-submit');

    // Le vrai client a bien appelé la REST de la crate.
    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/v1/lymaille/memories?level=user',
      expect.objectContaining({ method: 'POST' }),
    );
    // Traduction par statut : message dédié, jamais le corps `text/plain` du serveur.
    const erreur = fieldEl('memory-form-error');
    expect(erreur.getAttribute('role')).toBe('alert');
    expect(erreur.textContent).toContain(
      'Refusé : titre non vide de 200 caractères au plus, contenu de 65 536 au plus.',
    );
    expect(erreur.textContent).not.toContain('titre de 201 caractères');
    // Saisie conservée, formulaire ouvert, rien émis.
    expect(state.open).toBe(true);
    expect(fieldValue('memory-form-title')).toBe('Ma note');
    expect(fieldValue('memory-form-body')).toBe('du corps');
    expect(state.saved).toHaveLength(0);
  });

  it('409 : refus lisible traduit par statut (réponse text/plain), saisie conservée', async () => {
    useRealClient();
    mockPlainError(409, 'identifiant déjà pris');

    const { state } = await mountForm({ mode: 'create', scope: USER_SCOPE });
    await setField('memory-form-title', 'Ma note');
    await clickButton('memory-form-submit');

    expect(fieldEl('memory-form-error').textContent).toContain(
      'Cet identifiant existe déjà, réessayez.',
    );
    expect(state.open).toBe(true);
    expect(fieldValue('memory-form-title')).toBe('Ma note');
    expect(state.saved).toHaveLength(0);
  });

  it('404 : la mémoire n\'existe plus — message dédié, saisie conservée (réponse text/plain)', async () => {
    useRealClient();
    const fetchSpy = mockPlainError(404, 'mémoire introuvable');

    const { state } = await mountForm({
      mode: 'edit',
      scope: USER_SCOPE,
      id: 'm-1',
      title: 'Titre',
      body: 'corps',
    });
    await setField('memory-form-title', 'Titre modifié');
    await clickButton('memory-form-submit');

    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/v1/lymaille/memories/m-1?level=user',
      expect.objectContaining({ method: 'PUT' }),
    );
    expect(fieldEl('memory-form-error').textContent).toContain("Cette mémoire n'existe plus.");
    expect(state.open).toBe(true);
    expect(fieldValue('memory-form-title')).toBe('Titre modifié');
    expect(state.saved).toHaveLength(0);
  });

  it('autre statut : le message du client passe tel quel (réponse text/plain)', async () => {
    useRealClient();
    mockPlainError(500, 'panne interne');

    const { state } = await mountForm({ mode: 'create', scope: USER_SCOPE });
    await setField('memory-form-title', 'Ma note');
    await clickButton('memory-form-submit');

    // La REST de la crate rend ses erreurs en `text/plain` : le client ne rend que
    // le statut — c'est le message du client qui s'affiche (pas le corps brut).
    expect(fieldEl('memory-form-error').textContent).toContain('HTTP 500');
    expect(fieldEl('memory-form-error').textContent).not.toContain('panne interne');
    expect(state.open).toBe(true);
  });

  it('titre requis : sans titre, aucune requête n\'est envoyée', async () => {
    await mountForm({ mode: 'create', scope: USER_SCOPE });
    await clickButton('memory-form-submit');

    expect(mocks.createMemory).not.toHaveBeenCalled();
    expect(mocks.updateMemory).not.toHaveBeenCalled();
    expect(fieldEl('memory-form-error').textContent?.toLowerCase()).toContain('titre');
  });

  it('annuler : le formulaire se ferme sans envoyer aucune requête', async () => {
    const { state } = await mountForm({ mode: 'create', scope: USER_SCOPE });
    await setField('memory-form-title', 'Ma note');
    await clickButton('memory-form-cancel');

    expect(mocks.createMemory).not.toHaveBeenCalled();
    expect(mocks.updateMemory).not.toHaveBeenCalled();
    expect(state.open).toBe(false);
    expect(state.saved).toHaveLength(0);
  });

  it('hors envoi : Échap ferme le formulaire ; un clic extérieur ferme aussi (contrôle de la simulation)', async () => {
    // Contrôle : ces tests verrouillent que la simulation (touche Échap sur
    // `window`, `pointerdown` hors du dialogue) déclenche bien la fermeture de
    // reka-ui dans jsdom — sans quoi les tests « envoi en cours » ci-dessous
    // passeraient à vide.
    const premier = await mountForm({ mode: 'create', scope: USER_SCOPE });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await flushPromises();
    expect(premier.state.open).toBe(false);

    const second = await mountForm({ mode: 'create', scope: USER_SCOPE });
    document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    await flushPromises();
    expect(second.state.open).toBe(false);
  });

  it('envoi en cours : Annuler désactivé, Échap et clic extérieur sans effet ; la réponse tardive ferme le formulaire', async () => {
    // La requête reste en attente : l'envoi est « en cours ».
    let repondre: (entry: MemoryEntry) => void = () => {};
    mocks.createMemory.mockImplementation(
      () => new Promise<MemoryEntry>((resolve) => { repondre = resolve; }),
    );

    const { state } = await mountForm({ mode: 'create', scope: USER_SCOPE });
    await setField('memory-form-title', 'Ma note');
    await clickButton('memory-form-submit');
    expect(mocks.createMemory).toHaveBeenCalledTimes(1);

    // Annuler désactivé pendant l'envoi.
    expect(fieldEl('memory-form-cancel').disabled).toBe(true);

    // Échap sans effet : une réponse tardive ne peut pas viser un autre formulaire.
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await flushPromises();
    expect(state.open).toBe(true);

    // Clic extérieur sans effet.
    document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    await flushPromises();
    expect(state.open).toBe(true);

    // Réponse tardive : le formulaire (toujours le bon) se ferme, `saved` émis.
    repondre({ id: 'id-genre-xxxxxx', title: 'Ma note', body: '' });
    await flushPromises();
    expect(state.saved).toEqual([{ id: 'id-genre-xxxxxx', title: 'Ma note', body: '' }]);
    expect(state.open).toBe(false);
  });

  it('structure : jamais v-html, pas de console.log, jetons de thème', () => {
    const style = formSource.split('<style scoped>')[1] ?? '';
    expect(formSource).not.toMatch(/v-html/);
    expect(formSource).not.toMatch(/console\.log/);
    // Aucune couleur en dur dans le style du formulaire (jetons de theme.css seulement).
    expect(style).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  });
});