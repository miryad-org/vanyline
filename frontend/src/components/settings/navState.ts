import { ref } from 'vue';

/** Sélection courante de SettingsView, lue par AppBreadcrumb pour le fil d'ariane
 *  de /settings. Labels = libellés d'affichage (pas les ids), alimentés par les
 *  `nav-change` de ConfigShell (libellés de `packages/ui` `resources.ts`) ; la valeur
 *  initiale est l'écran ouvert par défaut de ConfigShell (Compte). */
export const activeNav = ref<{ groupLabel: string; screenLabel: string }>({
  groupLabel: 'Compte',
  screenLabel: 'Compte',
});