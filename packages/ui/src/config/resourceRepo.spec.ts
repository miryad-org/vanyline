import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY, provideResourceRepo, useResourceRepo } from './resourceRepo';
import type { ResourceRepo } from './resourceRepo';

// Scenario « injection » de resourceRepo.sdd : un ResourceRepo fourni à la racine est reçu par
// useResourceRepo() ; sans fourniture, une erreur explicite.

function fakeRepo(): ResourceRepo {
  return {
    list: vi.fn(),
    get: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    duplicateToPrivate: vi.fn(),
    me: vi.fn(),
    probeProviderModels: vi.fn(),
    probeMcpTools: vi.fn(),
    listGroups: vi.fn().mockResolvedValue([]),
    activateToolset: vi.fn(),
    discardToolsetDraft: vi.fn(),
  };
}

function childSpy(onUse: (repo: ResourceRepo | null, err: unknown) => void) {
  return defineComponent({
    setup() {
      try {
        onUse(useResourceRepo(), null);
      } catch (err) {
        onUse(null, err);
      }
      return () => null;
    },
  });
}

describe('resourceRepo', () => {
  it('injection : useResourceRepo reçoit le dépôt fourni à la racine', () => {
    const repo = fakeRepo();
    let received: ResourceRepo | null = null;
    const Child = childSpy((r) => {
      received = r;
    });
    mount(Child, { global: { provide: { [RESOURCE_REPO_KEY]: repo } } });
    expect(received).toBe(repo);
  });

  it('injection : provideResourceRepo (dans le setup parent) fournit le dépôt aux enfants', () => {
    const repo = fakeRepo();
    let received: ResourceRepo | null = null;
    const Child = childSpy((r) => {
      received = r;
    });
    mount(
      defineComponent({
        setup() {
          provideResourceRepo(repo);
          return () => h(Child);
        },
      }),
    );
    expect(received).toBe(repo);
  });

  it('injection : sans fourniture, erreur explicite', () => {
    let received: ResourceRepo | null = null;
    let err: unknown = null;
    const Child = childSpy((r, e) => {
      received = r;
      err = e;
    });
    mount(Child);
    expect(received).toBeNull();
    expect(err).toBeInstanceOf(Error);
    expect((err as Error).message).toContain(RESOURCE_REPO_KEY);
  });

  // Contrat « listGroups » (resourceRepo.sdd `Exposes` : noms des groupes, `string[]`) :
  // le port le porte et l'injection délègue à l'implémentation fournie.
  it('injection : le dépôt injecté expose listGroups (noms des groupes)', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.listGroups).mockResolvedValue(['admin', 'me']);
    let received: ResourceRepo | null = null;
    const Child = childSpy((r) => {
      received = r;
    });
    mount(Child, { global: { provide: { [RESOURCE_REPO_KEY]: repo } } });
    expect(received).not.toBeNull();
    await expect(received!.listGroups()).resolves.toEqual(['admin', 'me']);
    expect(repo.listGroups).toHaveBeenCalledTimes(1);
  });

  // Contrat « activer et abandonner un brouillon » (resourceClient.sdd) au port : les deux
  // méthodes font partie du dépôt injecté et se délèguent à l'implémentation fournie.
  it('injection : le dépôt injecté expose activateToolset et discardToolsetDraft', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.activateToolset).mockResolvedValue({ name: 'ops', version: '1.1.0', previous_version: null });
    let received: ResourceRepo | null = null;
    const Child = childSpy((r) => {
      received = r;
    });
    mount(Child, { global: { provide: { [RESOURCE_REPO_KEY]: repo } } });
    expect(received).not.toBeNull();
    await expect(received!.activateToolset('ops')).resolves.toEqual({
      name: 'ops',
      version: '1.1.0',
      previous_version: null,
    });
    await received!.discardToolsetDraft('ops');
    expect(repo.activateToolset).toHaveBeenCalledWith('ops');
    expect(repo.discardToolsetDraft).toHaveBeenCalledWith('ops');
  });
});