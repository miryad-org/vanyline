/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import AppBreadcrumb from './AppBreadcrumb.vue';
import { activeNav } from './settings/navState';
import { useScreenTitle } from '../composables/screenTitle';

describe('AppBreadcrumb', () => {
  function mountBreadcrumb(): VueWrapper {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', name: 'home', component: { template: '<div>Home</div>' } },
        { path: '/p/:projectName', name: 'project', component: { template: '<div>Project</div>' }, props: true },
        {
          path: '/p/:projectName/s/:sandboxName',
          name: 'ide',
          component: { template: '<div>IdeShell</div>' },
          props: true,
        },
        {
          path: '/p/:projectName/s/:sandboxName/overview',
          name: 'sandbox-overview',
          component: { template: '<div>Overview</div>' },
          props: true,
        },
        {
          path: '/p/:projectName/d/:dashboardId(\\d+)',
          name: 'dashboard',
          component: { template: '<div>Dashboard</div>' },
          props: true,
        },
        { path: '/settings', name: 'settings', component: { template: '<div>Settings</div>' } },
      ],
    });
    return mount(AppBreadcrumb, { global: { plugins: [router] } });
  }

  // Le titre partagé (screenTitle.ts) est un état de module : il est retiré après
  // chaque test pour ne pas fuiter dans les autres.
  afterEach(() => {
    useScreenTitle().clear();
  });

  it('affiche Accueil sur /', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/');
    await wrapper.vm.$router.isReady();
    expect(wrapper.text()).toContain('Accueil');
    // Un seul segment = segment courant → texte simple, pas un lien.
    const links = wrapper.findAll('a');
    expect(links.length).toBe(0);
    expect(wrapper.find('.current').text()).toBe('Accueil');
  });

  it('affiche Accueil + projectName sur /p/:projectName', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/p/foo');
    await wrapper.vm.$router.isReady();
    expect(wrapper.text()).toContain('Accueil');
    expect(wrapper.text()).toContain('foo');

    // Un seul lien de segment : Accueil. "foo" est le dernier segment → texte simple,
    // pas un lien. Le lien « retour » (sous md uniquement, cf. fil_d_ariane_sous_md)
    // est exclu du comptage des liens de segments.
    const links = wrapper.findAll('a:not(.breadcrumb__back)');
    expect(links.length).toBe(1);
    expect(links[0].attributes('href')).toBe('/');
    expect(wrapper.find('.current').text()).toBe('foo');
  });

  it('affiche Accueil / Paramètres / Compte / Compte sur /settings', async () => {
    // Reset activeNav aux valeurs par défaut (écran Compte de ConfigShell, resources.ts)
    activeNav.value = { groupLabel: 'Compte', screenLabel: 'Compte' };

    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/settings');
    await wrapper.vm.$router.isReady();
    expect(wrapper.text()).toContain('Accueil');
    expect(wrapper.text()).toContain('Paramètres');
    expect(wrapper.text()).toContain('Compte');

    // 3 liens de segments (Accueil, Paramètres, Compte) — le dernier segment "Compte"
    // n'est pas un lien ; le lien « retour » est exclu du comptage.
    const links = wrapper.findAll('a:not(.breadcrumb__back)');
    expect(links.length).toBe(3);
    expect(links[0].attributes('href')).toBe('/');
    expect(links[1].attributes('href')).toBe('/settings');
    expect(links[2].attributes('href')).toBe('/settings');
    expect(wrapper.find('.current').text()).toBe('Compte');
  });

  it('affiche Accueil / projectName / sandboxName sur /p/:projectName/s/:sandboxName', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/p/foo/s/bar');
    await wrapper.vm.$router.isReady();
    expect(wrapper.text()).toContain('Accueil');
    expect(wrapper.text()).toContain('foo');
    expect(wrapper.text()).toContain('bar');

    // 2 liens de segments : Accueil, foo. "bar" est le dernier segment → texte simple,
    // pas un lien ; le lien « retour » est exclu du comptage.
    const links = wrapper.findAll('a:not(.breadcrumb__back)');
    expect(links.length).toBe(2);
    expect(links[0].attributes('href')).toBe('/');
    expect(links[1].attributes('href')).toBe('/p/foo');
    expect(wrapper.find('.current').text()).toBe('bar');
  });

  it('affiche Agents quand activeNav est modifié', async () => {
    activeNav.value = { groupLabel: 'Configuration', screenLabel: 'Agents' };

    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/settings');
    await wrapper.vm.$router.isReady();
    expect(wrapper.text()).toContain('Configuration');
    expect(wrapper.text()).toContain('Agents');
    expect(wrapper.find('.current').text()).toBe('Agents');
  });

  // Scenario shell.sdd — fil_d_ariane_de_la_vue_de_sandbox
  it('affiche Accueil / demo / base sur la route sandbox-overview', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/p/demo/s/base/overview');
    await wrapper.vm.$router.isReady();

    // 2 liens de segments : Accueil (`/`), demo (`/p/demo`) ; « base » est le texte
    // courant ; le lien « retour » est exclu du comptage.
    const links = wrapper.findAll('a:not(.breadcrumb__back)');
    expect(links.length).toBe(2);
    expect(links[0].text()).toBe('Accueil');
    expect(links[0].attributes('href')).toBe('/');
    expect(links[1].text()).toBe('demo');
    expect(links[1].attributes('href')).toBe('/p/demo');
    const current = wrapper.find('.current');
    expect(current.text()).toBe('base');
    expect(current.element.tagName).toBe('SPAN');
  });

  // Le dernier segment n'est jamais un lien (toutes les routes).
  it('le dernier segment n est jamais un lien', async () => {
    for (const path of ['/', '/p/demo', '/p/demo/s/base', '/p/demo/s/base/overview']) {
      const wrapper = mountBreadcrumb();
      await wrapper.vm.$router.push(path);
      await wrapper.vm.$router.isReady();
      const current = wrapper.find('.current');
      expect(current.exists(), `segment courant sur ${path}`).toBe(true);
      expect(current.element.tagName, `segment courant sur ${path}`).not.toBe('A');
      // Le texte du segment courant ne figure dans aucun lien.
      const text = current.text();
      for (const link of wrapper.findAll('a')) {
        expect(link.text()).not.toBe(text);
      }
    }
  });

  // Les noms sont encodés dans les URL (caractères réservés).
  it('encode les noms contenant un caractère réservé dans les liens', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/p/a b/s/c d/overview');
    await wrapper.vm.$router.isReady();

    const links = wrapper.findAll('a:not(.breadcrumb__back)');
    expect(links.length).toBe(2);
    expect(links[1].text()).toBe('a b');
    expect(links[1].attributes('href')).toBe('/p/a%20b');
    expect(wrapper.find('.current').text()).toBe('c d');
  });

  // Scenario « titre_du_tableau_complementaire » de shell.sdd : sur la route
  // `dashboard`, le dernier segment est le titre partagé posé par l'écran
  // (screenTitle.ts) ; « Accueil » seul tant qu'il est vide.
  it('route dashboard : « Accueil » seul sans titre, dernier segment = titre partagé posé', async () => {
    const { setTitle, clear } = useScreenTitle();
    clear();

    // Titre vide : « Accueil » seul (segment courant, aucun lien de segment).
    const vide = mountBreadcrumb();
    await vide.vm.$router.push('/p/demo/d/42');
    await vide.vm.$router.isReady();
    expect(vide.findAll('.current').map((c) => c.text()), 'titre vide → « Accueil » seul').toEqual(['Accueil']);
    expect(vide.findAll('a:not(.breadcrumb__back)'), 'un seul segment → aucun lien de segment').toHaveLength(0);
    vide.unmount();

    // Titre posé par l'écran complémentaire : « Accueil / Qualité », le titre en
    // dernier segment (texte courant, pas un lien).
    setTitle('Qualité');
    const pose = mountBreadcrumb();
    await pose.vm.$router.push('/p/demo/d/42');
    await pose.vm.$router.isReady();
    expect(pose.get('.current').text(), 'dernier segment = titre du tableau').toBe('Qualité');
    const links = pose.findAll('a:not(.breadcrumb__back)');
    expect(links).toHaveLength(1);
    expect(links[0]!.text()).toBe('Accueil');
    expect(links[0]!.attributes('href')).toBe('/');
    pose.unmount();
  });

  // Scenario « fil_d_ariane_sous_md » de shell.sdd : sous md le fil d'Ariane se réduit
  // au dernier segment précédé d'un lien « retour » vers l'avant-dernier segment.
  it('le lien « retour » pointe vers l\'avant-dernier segment', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/p/demo/s/base/overview');
    await wrapper.vm.$router.isReady();

    const back = wrapper.get('a.breadcrumb__back');
    expect(back.attributes('aria-label'), 'lien nommé pour les lecteurs d\'écran').toBe('Retour');
    expect(back.text()).toBe('‹');
    expect(back.attributes('href'), 'vers l\'avant-dernier segment').toBe('/p/demo');
  });

  it('pas de lien « retour » quand il n\'y a qu\'un segment', async () => {
    const wrapper = mountBreadcrumb();
    await wrapper.vm.$router.push('/');
    await wrapper.vm.$router.isReady();
    expect(wrapper.find('a.breadcrumb__back').exists()).toBe(false);
  });

  // Garde source du Scenario « fil_d_ariane_sous_md » : la règle @media affiche le
  // lien « retour » et masque les segments non courants (liens et séparateurs).
  it('garde source — @media (max-width: 767px) affiche le lien retour et masque les autres segments', () => {
    const source = readFileSync(
      join(dirname(fileURLToPath(import.meta.url)), 'AppBreadcrumb.vue'),
      'utf8',
    );
    expect(source).toContain('@media (max-width: 767px)');
    const media = source.slice(source.indexOf('@media (max-width: 767px)'));
    expect(media, 'le lien retour est affiché sous md').toMatch(
      /\.breadcrumb__back\s*\{[^}]*display:\s*inline/,
    );
    expect(media, 'les liens de segments sont masqués sous md').toMatch(
      /a:not\(\.breadcrumb__back\)[^{]*\{[^}]*display:\s*none/,
    );
    expect(media, 'les séparateurs sont masqués sous md').toMatch(
      /\.separator\s*\{[^}]*display:\s*none/,
    );
  });

  // Garde source (Must shell.sdd — couleurs issues des jetons uniquement).
  it('AppBreadcrumb.vue ne contient ni rgba(255 ni couleur hexadécimale ni white', () => {
    const source = readFileSync(
      join(dirname(fileURLToPath(import.meta.url)), 'AppBreadcrumb.vue'),
      'utf8',
    );
    expect(source).not.toContain('rgba(255');
    expect(source).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    // « white » comme couleur ; « white-space » (propriété CSS requise) est exclu.
    expect(source).not.toMatch(/\bwhite\b(?!-)/);
  });
});
