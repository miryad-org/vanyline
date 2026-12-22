import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { describe, expect, it } from 'vitest';
import { installRouteGuards, routes } from './router';
import DashboardScreen from './components/dashboards/DashboardScreen.vue';
import ArtifactView from './components/artifacts/ArtifactView.vue';
import NotificationsScreen from './components/shell/NotificationsScreen.vue';

function createTestRouter(): Router {
  return createRouter({
    history: createMemoryHistory(),
    routes,
  });
}

describe('router', () => {
  it('/ résout sur / (plus de redirect)', async () => {
    const router = createTestRouter();
    await router.push('/');
    await router.isReady();
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('/p/:projectName résout params.projectName et route.name', async () => {
    const router = createTestRouter();
    await router.push('/p/foo');
    await router.isReady();
    expect(router.currentRoute.value.params.projectName).toBe('foo');
    expect(router.currentRoute.value.name).toBe('project');
  });

  it('/p/:projectName/s/:sandboxName résout les deux params et route.name', async () => {
    const router = createTestRouter();
    await router.push('/p/foo/s/bar');
    await router.isReady();
    expect(router.currentRoute.value.params.sandboxName).toBe('bar');
    expect(router.currentRoute.value.params.projectName).toBe('foo');
    expect(router.currentRoute.value.name).toBe('ide');
  });

  it('/p/:projectName/s/:sandboxName/overview résout la vue de sandbox', async () => {
    const router = createTestRouter();
    await router.push('/p/foo/s/bar/overview');
    await router.isReady();
    expect(router.currentRoute.value.name).toBe('sandbox-overview');
    expect(router.currentRoute.value.params.sandboxName).toBe('bar');
  });

  it('/p/:projectName/runs/:runId résout le détail d un run', async () => {
    const router = createTestRouter();
    await router.push('/p/foo/runs/r42');
    await router.isReady();
    expect(router.currentRoute.value.name).toBe('run');
    expect(router.currentRoute.value.params.runId).toBe('r42');
  });

  it('ide_redirige_sous_lg', async () => {
    const router = createTestRouter();
    installRouteGuards(router, () => 800);
    await router.push('/p/demo/s/s1');
    await router.isReady();
    expect(router.currentRoute.value.path).toBe('/p/demo/s/s1/overview');
  });

  it('ide_disponible_a_partir_de_lg', async () => {
    const router = createTestRouter();
    installRouteGuards(router, () => 1280);
    await router.push('/p/demo/s/s1');
    await router.isReady();
    expect(router.currentRoute.value.path).toBe('/p/demo/s/s1');
    expect(router.currentRoute.value.name).toBe('ide');
  });

  it('/ide/foo ne matche aucune route de tableau : la page introuvable', async () => {
    const router = createTestRouter();
    await router.push('/ide/foo');
    await router.isReady();
    expect(router.currentRoute.value.name).toBe('not-found');
  });

  it('Scenario: routes des écrans — les quatre routes de tableaux montent DashboardScreen avec le bon scope et les bons paramètres', async () => {
    const cas = [
      { path: '/', name: 'home', props: { scope: 'home' } },
      {
        path: '/p/foo',
        name: 'project',
        props: { scope: 'project', projectName: 'foo' },
      },
      {
        path: '/p/foo/s/sb/overview',
        name: 'sandbox-overview',
        props: { scope: 'sandbox', projectName: 'foo', sandboxName: 'sb' },
      },
      {
        path: '/p/foo/d/42',
        name: 'dashboard',
        props: { scope: 'complementary', projectName: 'foo', dashboardId: 42 },
      },
    ] as const;
    for (const c of cas) {
      const router = createTestRouter();
      await router.push(c.path);
      await router.isReady();
      const route = router.currentRoute.value;
      expect(route.name, c.path).toBe(c.name);
      const record = route.matched.at(-1)!;
      expect(record.components?.default, `${c.path} monte DashboardScreen`).toBe(DashboardScreen);
      // router.sdd : chaque route de tableau porte `meta.dashboardScreen` (clé de
      // remontée dans App.vue) ; les autres routes, IDE compris, ne le portent pas.
      expect(record.meta.dashboardScreen, `${c.path} porte meta.dashboardScreen`).toBe(true);
      // vue-router normalise les props en `{ default: … }` : fonction appelable avec la
      // route résolue, ou objet statique.
      const stored = record.props as { default?: unknown } | undefined;
      const raw = stored?.default;
      const props = typeof raw === 'function' ? raw(route) : raw;
      expect(props, c.path).toMatchObject(c.props);
    }
  });

  it('Scenario: identifiant invalide — /p/demo/d/abc mène à la page introuvable', async () => {
    const router = createTestRouter();
    await router.push('/p/demo/d/abc');
    await router.isReady();
    expect(router.currentRoute.value.name).toBe('not-found');
  });

  // Tâche « Route `artifact` » (router.sdd) : /p/:projectName/a/:artifactId, :artifactId
  // entier (Exposes de router.sdd), monte ArtifactView avec ses props (ArtifactView.sdd).
  it('route artifact — /p/foo/a/42 monte ArtifactView avec projectName et artifactId entier', async () => {
    const router = createTestRouter();
    await router.push('/p/foo/a/42');
    await router.isReady();
    const route = router.currentRoute.value;
    expect(route.name).toBe('artifact');
    const record = route.matched.at(-1)!;
    expect(record.components?.default).toBe(ArtifactView);
    const stored = record.props as { default?: unknown } | undefined;
    const raw = stored?.default;
    const props = typeof raw === 'function' ? raw(route) : raw;
    expect(props).toMatchObject({ projectName: 'foo', artifactId: 42 });
  });

  it('route artifact — /p/foo/a/abc (:artifactId non entier) mène à la page introuvable', async () => {
    const router = createTestRouter();
    await router.push('/p/foo/a/abc');
    await router.isReady();
    expect(router.currentRoute.value.name).toBe('not-found');
  });

  // Route `/notifications` (`router.sdd`, `Exposes` : nom `notifications`, boîte de
  // réception, ./components/shell/notifications.sdd, alpha.21 — montée au lot 16).
  it('route notifications — /notifications porte le nom `notifications` et monte NotificationsScreen', async () => {
    const router = createTestRouter();
    await router.push('/notifications');
    await router.isReady();
    const route = router.currentRoute.value;
    expect(route.name).toBe('notifications');
    const record = route.matched.at(-1)!;
    expect(record.components?.default).toBe(NotificationsScreen);
    // Ce n'est pas un écran de tableau : jamais remonté par un changement de requête.
    expect(record.meta.dashboardScreen).toBeUndefined();
  });
});
