<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useRoute } from 'vue-router';
import { useFavorites, type Favorite } from '../../composables/favorites';
import NotificationsBell from './NotificationsBell.vue';

// Contrat : ./shell.sdd. Présentationnel : aucune logique métier, aucune API — les listes
// de projets et de sandboxes viennent d'`App.vue` (layout.sdd, « Rail ») et les favoris
// sont mémorisés par `useFavorites` (clé localStorage `vanyline.nav.favorites`). La cloche
// des notifications (`./notifications.sdd`) est une entrée de la nav : son contrat
// (compteur, interrogation) vit dans `NotificationsBell` et le store partagé.

const props = withDefaults(
  defineProps<{
    /** Noms des projets de l'utilisateur (menu « Projets »). */
    projects?: string[];
    /** Sandboxes de l'utilisateur (menu « Sandboxes »). */
    sandboxes?: { project: string; name: string }[];
  }>(),
  { projects: () => [], sandboxes: () => [] },
);

const route = useRoute();
const { favorites, isFavorite, toggle } = useFavorites();

const accueilActive = computed(() => route.path === '/');
/** Route de sandbox (`/p/<projet>/s/<sandbox>/…`) ; les menus s'en servent pour ne porter
 *  `aria-current` que sur une seule entrée (contrat : shell.sdd). */
const sandboxRoute = computed(() => /^\/p\/[^/]+\/s\//.test(route.path));
/** Un favori correspond exactement à la route : il emporte `aria-current` seul. */
const favoriExact = computed(() =>
  favorites.value.some((favorite) => route.path === favoriteTo(favorite)),
);
const projetsActive = computed(
  () => route.path.startsWith('/p/') && !sandboxRoute.value && !favoriExact.value,
);
const sandboxesActive = computed(() => sandboxRoute.value && !favoriExact.value);
const reglagesActive = computed(() => route.path.startsWith('/settings'));

/** Élément d'un menu « Projets » / « Sandboxes » : le favori correspondant et sa route. */
interface MenuItem extends Favorite {
  to: string;
}

const projectItems = computed<MenuItem[]>(() =>
  props.projects.map((name) => ({
    kind: 'project' as const,
    project: name,
    name,
    to: `/p/${encodeURIComponent(name)}`,
  })),
);

const sandboxItems = computed<MenuItem[]>(() =>
  props.sandboxes.map((s) => ({
    kind: 'sandbox' as const,
    project: s.project,
    name: s.name,
    to: `/p/${encodeURIComponent(s.project)}/s/${encodeURIComponent(s.name)}/overview`,
  })),
);

/** Route d'un favori : la vue d'ensemble pour une sandbox, l'écran du projet sinon. */
function favoriteTo(favorite: Favorite): string {
  return favorite.kind === 'sandbox'
    ? `/p/${encodeURIComponent(favorite.project)}/s/${encodeURIComponent(favorite.name)}/overview`
    : `/p/${encodeURIComponent(favorite.project)}`;
}

/** Infobulle d'un favori : « projet / sandbox » (le projet seul pour un favori projet). */
function favoriteTitle(favorite: Favorite): string {
  return favorite.kind === 'sandbox' ? `${favorite.project} / ${favorite.name}` : favorite.project;
}

/** Initiales de l'icône d'un favori : première lettre d'un mot, premières lettres
 *  des deux premiers mots sinon. */
function initials(name: string): string {
  const parts = name.split(/[^A-Za-z0-9]+/).filter((p) => p.length > 0);
  if (parts.length === 0) return '?';
  const first = (parts[0] ?? '').slice(0, 1);
  const second = parts.length >= 2 ? (parts[1] ?? '').slice(0, 1) : '';
  return (first + second).toUpperCase();
}

// --- Menus « Projets » / « Sandboxes » ------------------------------------------------

type MenuName = 'projects' | 'sandboxes';

const openMenu = ref<MenuName | null>(null);
const navRoot = ref<HTMLElement | null>(null);

function toggleMenu(name: MenuName): void {
  openMenu.value = openMenu.value === name ? null : name;
}

/** Un clic dehors ferme le menu ouvert (contrat : shell.sdd). */
function onDocumentClick(event: MouseEvent): void {
  const target = event.target;
  if (target instanceof Node && navRoot.value?.contains(target)) return;
  openMenu.value = null;
}

/** `Échap` ferme le menu ouvert (contrat : shell.sdd). */
function onDocumentKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') openMenu.value = null;
}

onMounted(() => {
  document.addEventListener('click', onDocumentClick);
  document.addEventListener('keydown', onDocumentKeydown);
});

onBeforeUnmount(() => {
  document.removeEventListener('click', onDocumentClick);
  document.removeEventListener('keydown', onDocumentKeydown);
});
</script>

<template>
  <nav ref="navRoot" class="app-nav" aria-label="Navigation principale">
    <ul class="app-nav-list app-nav-list--top">
      <li>
        <RouterLink class="app-nav-link" to="/" :aria-current="accueilActive ? 'page' : undefined">
          <svg class="app-nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
            <path d="M3 10.5 12 3l9 7.5" />
            <path d="M5 9.5V21h14V9.5" />
          </svg>
          <span class="app-nav-label">Accueil</span>
        </RouterLink>
      </li>
      <li class="app-nav-menu">
        <button
          type="button"
          class="app-nav-link app-nav-button"
          :aria-expanded="openMenu === 'projects' ? 'true' : 'false'"
          :aria-current="projetsActive ? 'page' : undefined"
          @click="toggleMenu('projects')"
        >
          <svg class="app-nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
            <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
          </svg>
          <span class="app-nav-label">Projets</span>
        </button>
        <ul v-if="openMenu === 'projects'" class="app-nav-dropdown" role="menu">
          <li v-for="item in projectItems" :key="`${item.kind}:${item.project}:${item.name}`" role="none" class="app-nav-dropdown__item">
            <RouterLink class="app-nav-dropdown__link" role="menuitem" :to="item.to" @click="openMenu = null">{{ item.name }}</RouterLink>
            <button
              type="button"
              class="app-nav-star"
              :aria-pressed="isFavorite(item) ? 'true' : 'false'"
              :aria-label="isFavorite(item) ? `Retirer ${item.name} des favoris` : `Ajouter ${item.name} aux favoris`"
              @click="toggle(item)"
            >
              <svg class="app-nav-star-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
                <path d="m12 3 2.8 5.9 6.2.8-4.5 4.4 1.1 6.4L12 17.4l-5.6 3.1 1.1-6.4L3 9.7l6.2-.8z" />
              </svg>
            </button>
          </li>
          <li v-if="projectItems.length === 0" role="none" class="app-nav-dropdown__empty">Aucun projet</li>
        </ul>
      </li>
      <li class="app-nav-menu">
        <button
          type="button"
          class="app-nav-link app-nav-button"
          :aria-expanded="openMenu === 'sandboxes' ? 'true' : 'false'"
          :aria-current="sandboxesActive ? 'page' : undefined"
          @click="toggleMenu('sandboxes')"
        >
          <svg class="app-nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
            <rect x="3" y="4" width="18" height="7" rx="2" />
            <rect x="3" y="13" width="18" height="7" rx="2" />
            <path d="M7 7.5h.01M7 16.5h.01" />
          </svg>
          <span class="app-nav-label">Sandboxes</span>
        </button>
        <ul v-if="openMenu === 'sandboxes'" class="app-nav-dropdown" role="menu">
          <li v-for="item in sandboxItems" :key="`${item.kind}:${item.project}:${item.name}`" role="none" class="app-nav-dropdown__item">
            <RouterLink class="app-nav-dropdown__link" role="menuitem" :to="item.to" @click="openMenu = null">{{ item.name }}</RouterLink>
            <button
              type="button"
              class="app-nav-star"
              :aria-pressed="isFavorite(item) ? 'true' : 'false'"
              :aria-label="isFavorite(item) ? `Retirer ${item.name} des favoris` : `Ajouter ${item.name} aux favoris`"
              @click="toggle(item)"
            >
              <svg class="app-nav-star-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
                <path d="m12 3 2.8 5.9 6.2.8-4.5 4.4 1.1 6.4L12 17.4l-5.6 3.1 1.1-6.4L3 9.7l6.2-.8z" />
              </svg>
            </button>
          </li>
          <li v-if="sandboxItems.length === 0" role="none" class="app-nav-dropdown__empty">Aucune sandbox</li>
        </ul>
      </li>
      <li v-for="favorite in favorites" :key="`${favorite.kind}:${favorite.project}:${favorite.name}`">
        <RouterLink
          class="app-nav-link"
          :to="favoriteTo(favorite)"
          :title="favoriteTitle(favorite)"
          :aria-label="favorite.name"
          :aria-current="route.path === favoriteTo(favorite) ? 'page' : undefined"
        >
          <span class="app-nav-initials" aria-hidden="true">{{ initials(favorite.name) }}</span>
          <span class="app-nav-label">{{ favorite.name }}</span>
        </RouterLink>
      </li>
    </ul>
    <!-- Groupe secondaire (shell.sdd, « notifications avec les paramètres ») : cloche
         (notifications.sdd) puis « Paramètres » — en bas du rail à partir de md, calés
         contre le bord droit de la barre d'onglets en dessous. -->
    <ul class="app-nav-list app-nav-list--bottom">
      <li>
        <NotificationsBell />
      </li>
      <li>
        <RouterLink class="app-nav-link" to="/settings" :aria-current="reglagesActive ? 'page' : undefined">
          <svg class="app-nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
            <circle cx="12" cy="12" r="3" />
            <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
          </svg>
          <span class="app-nav-label">Paramètres</span>
        </RouterLink>
      </li>
    </ul>
  </nav>
</template>

<style scoped>
/* Rail vertical 60 px à partir de md (768 px) ; barre d'onglets en bas en dessous. */
.app-nav {
  flex: none;
  width: 60px;
  height: 100%;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  background: var(--surface);
  border-right: 1px solid var(--border);
  position: relative;
  font-family: var(--font-sans);
}
.app-nav-list {
  list-style: none;
  margin: 0;
  padding: 6px 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.app-nav-list--top {
  min-height: 0;
}
.app-nav-list--bottom {
  padding-bottom: 8px;
}
.app-nav-link {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  box-sizing: border-box;
  /* Rail aligné (shell.sdd « Alignement ») : toutes les entrées — liens, boutons de menu,
     favoris, « Paramètres » — partagent la MÊME boîte (rail de 60 px moins 2 × 6 px de
     marges), y compris le bouton qui, sans largeur explicite, se rétrécirait à son contenu. */
  width: calc(100% - 12px);
  min-height: var(--ctl-h);
  margin: 0 6px;
  padding: 6px 0;
  border-radius: 6px;
  color: var(--muted);
  text-decoration: none;
}
.app-nav-link:hover {
  color: var(--text);
  background: var(--surface-2);
}
.app-nav-link[aria-current='page'] {
  color: var(--accent-text);
  background: var(--accent-bg);
}
.app-nav-link:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.app-nav-icon {
  width: 20px;
  height: 20px;
  flex: none;
}
/* Bouton de menu (Projets, Sandboxes) : même apparence qu'un lien du rail. */
.app-nav-button {
  appearance: none;
  border: none;
  background: none;
  font: inherit;
  cursor: pointer;
}
/* Icône à initiales d'un favori (décorative : le nom porte aria-label). */
.app-nav-initials {
  width: 20px;
  height: 20px;
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 50%;
  background: var(--accent-bg);
  color: var(--accent-text);
  font-size: 10px;
  font-weight: 600;
}
/* Sur le rail, le libellé reste accessible (nom du lien) sans être affiché. */
.app-nav-label {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

/* Menu déroulant d'une entrée : à droite du rail, le haut aligné sur le haut du bouton
   (shell.sdd, « menu à la hauteur de son bouton ») — jamais ancré en bas, sinon le menu
   montait hors de l'écran pour une entrée proche du haut du rail. */
.app-nav-menu {
  position: relative;
}
.app-nav-dropdown {
  position: absolute;
  left: calc(100% + 6px);
  top: 0;
  z-index: 10;
  min-width: 180px;
  max-width: 260px;
  margin: 0;
  padding: 4px;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 2px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 8px;
}
.app-nav-dropdown__item {
  display: flex;
  align-items: center;
  gap: 4px;
}
.app-nav-dropdown__link {
  flex: 1;
  min-width: 0;
  min-height: var(--ctl-h);
  display: flex;
  align-items: center;
  padding: 0 8px;
  border-radius: 6px;
  color: var(--text);
  text-decoration: none;
  overflow-wrap: anywhere;
}
.app-nav-dropdown__link:hover {
  background: var(--accent-bg);
  color: var(--accent-text);
}
.app-nav-dropdown__link:focus-visible,
.app-nav-star:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.app-nav-dropdown__empty {
  padding: 4px 8px;
  color: var(--muted);
  font-size: 12px;
}
/* Étoile de favori : aria-pressed vrai quand l'entrée est favorable. */
.app-nav-star {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h);
  height: var(--ctl-h);
  border: none;
  border-radius: 6px;
  background: none;
  color: var(--muted);
  cursor: pointer;
}
.app-nav-star:hover {
  color: var(--text);
  background: var(--surface);
}
.app-nav-star[aria-pressed='true'] {
  color: var(--accent);
}
.app-nav-star-icon {
  width: 16px;
  height: 16px;
  flex: none;
}

@media (max-width: 767px) {
  .app-nav {
    width: 100%;
    height: var(--nav-h);
    flex-direction: row;
    justify-content: stretch;
    border-right: none;
    border-top: 1px solid var(--border);
  }
  .app-nav-list {
    flex: 1;
    flex-direction: row;
    padding: 0;
    gap: 0;
  }
  .app-nav-list--bottom {
    padding-bottom: 0;
    /* Groupe secondaire (cloche, « Paramètres ») : calé contre le bord droit de la
       barre, sans s'étirer ni d'espace après « Paramètres » (shell.sdd, « notifications
       avec les paramètres »). */
    margin-left: auto;
    flex: none;
  }
  .app-nav-list > li {
    flex: 1;
    display: flex;
  }
  /* Le groupe secondaire ne s'étire pas : ses entrées gardent leur largeur de contenu.
     (Même spécificité que la règle générale : placée après, elle l'emporte.) */
  .app-nav-list--bottom > li {
    flex: none;
  }
  .app-nav-link {
    flex: 1;
    min-height: var(--ctl-h);
    margin: 0;
    /* Barre d'onglets : la largeur imposée du rail cède le pas au partage équitable. */
    width: auto;
    padding: 4px 0;
    font-size: 11px;
    border-radius: 0;
  }
  .app-nav-list--bottom .app-nav-link {
    padding: 4px 6px;
  }
  .app-nav-label {
    position: static;
    width: auto;
    height: auto;
    clip: auto;
    overflow: visible;
  }
  /* Sous md, le menu s'ouvre au-dessus de la barre d'onglets, contraint pour tenir
     entièrement dans l'écran (shell.sdd, « menu à la hauteur de son bouton »). */
  .app-nav-dropdown {
    left: 0;
    top: auto;
    bottom: calc(100% + 4px);
    max-height: calc(100vh - var(--nav-h) - 12px);
    overflow-y: auto;
  }
}
</style>