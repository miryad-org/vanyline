import { defineComponent, h } from 'vue';
import { createRouter, createWebHistory, type Router, type RouteRecordRaw } from 'vue-router';
import IdeShell from './components/IdeShell.vue';
import SettingsView from './components/SettingsView.vue';
import DashboardScreen from './components/dashboards/DashboardScreen.vue';
import NotificationsScreen from './components/shell/NotificationsScreen.vue';
import RunDetail from './components/workflows/RunDetail.vue';
import ArtifactView from './components/artifacts/ArtifactView.vue';
import { LG_MIN_WIDTH } from './components/dashboards/viewport';

/** Largeur minimale de l'IDE (breakpoint `lg`, frontend.sdd) : source unique dans viewport.ts. */
export const IDE_MIN_WIDTH = LG_MIN_WIDTH;

/** Métadonnées de route (`vue-router`) : `dashboardScreen` marque les quatre écrans de
 *  tableau de bord (`router.sdd`, tâche « Navigation entre écrans ») — App.vue les clé par
 *  `route.fullPath` pour les remonter à chaque changement de requête ; les autres routes ne
 *  sont jamais remontées par un changement de requête (l'IDE, lui, est clé par le projet et
 *  la sandbox de la route — `ide.sdd`, Scenario « changer de sandbox depuis l'IDE remonte la
 *  coquille »). */
declare module 'vue-router' {
  interface RouteMeta {
    /** Écran de tableau de bord : remonté à chaque changement de requête (App.vue). */
    dashboardScreen?: boolean;
  }
}

/** Page introuvable : toute route non déclarée (dont un `:dashboardId` non entier) y
 *  mène. Composant minimal défini ici — la route vit dans `router.ts` (`router.sdd`). */
const NotFoundView = defineComponent({
  name: 'NotFoundView',
  render() {
    return h('div', { class: 'not-found', 'data-test': 'not-found', style: 'padding: 24px' }, [
      h('h1', null, 'Page introuvable'),
      h('p', null, "Cette page n'existe pas ou n'est plus disponible."),
      h('a', { href: '/' }, 'Retour à l\'accueil'),
    ]);
  },
});

/** Routes du shell. Exportées séparément pour que les tests construisent un
 *  routeur mémoire (`createMemoryHistory`) avec les mêmes routes. Les quatre écrans
 *  « tableau de bord » montent `DashboardScreen` avec le bon scope (`router.sdd`) ;
 *  un `:dashboardId` non entier ne matche pas la route du tableau et tombe sur la
 *  page introuvable. */
export const routes: RouteRecordRaw[] = [
  {
    path: '/',
    name: 'home',
    component: DashboardScreen,
    props: { scope: 'home' },
    meta: { dashboardScreen: true },
  },
  {
    path: '/p/:projectName',
    name: 'project',
    component: DashboardScreen,
    props: (route) => ({ scope: 'project', projectName: route.params.projectName }),
    meta: { dashboardScreen: true },
  },
  {
    path: '/p/:projectName/s/:sandboxName',
    name: 'ide',
    component: IdeShell,
    props: true,
  },
  {
    path: '/p/:projectName/s/:sandboxName/overview',
    name: 'sandbox-overview',
    component: DashboardScreen,
    props: (route) => ({
      scope: 'sandbox',
      projectName: route.params.projectName,
      sandboxName: route.params.sandboxName,
    }),
    meta: { dashboardScreen: true },
  },
  {
    // `:dashboardId` est un entier : une autre valeur ne matche pas cette route.
    path: '/p/:projectName/d/:dashboardId(\\d+)',
    name: 'dashboard',
    component: DashboardScreen,
    props: (route) => ({
      scope: 'complementary',
      projectName: route.params.projectName,
      dashboardId: Number(route.params.dashboardId),
    }),
    meta: { dashboardScreen: true },
  },
  {
    // `:artifactId` est un entier : une autre valeur ne matche pas cette route.
    path: '/p/:projectName/a/:artifactId(\\d+)',
    name: 'artifact',
    component: ArtifactView,
    props: (route) => ({
      projectName: route.params.projectName,
      artifactId: Number(route.params.artifactId),
    }),
  },
  {
    path: '/p/:projectName/runs/:runId',
    name: 'run',
    component: RunDetail,
    props: (route) => ({ runId: String(route.params.runId) }),
  },
  {
    // Boîte de réception des notifications de fin de run (router.sdd, `Exposes` ;
    // ./components/shell/notifications.sdd, alpha.21). Pas d'écran de tableau : pas de
    // `meta.dashboardScreen`.
    path: '/notifications',
    name: 'notifications',
    component: NotificationsScreen,
  },
  { path: '/settings', name: 'settings', component: SettingsView },
  // Attrape-tout : toute URL non déclarée rend la page introuvable.
  { path: '/:pathMatch(.*)*', name: 'not-found', component: NotFoundView },
];

/** Garde de route : l'IDE (bureau seulement) sur une fenêtre plus étroite que `lg`
 *  redirige vers la vue de sandbox responsive de la même sandbox. `width` est
 *  injectable pour les tests. */
export function installRouteGuards(
  r: Router,
  width: () => number = () => window.innerWidth,
): void {
  r.beforeEach((to) => {
    if (to.name === 'ide' && width() < IDE_MIN_WIDTH) {
      return { name: 'sandbox-overview', params: to.params };
    }
    return true;
  });
}

export const router = createRouter({
  history: createWebHistory(),
  routes,
});

installRouteGuards(router);