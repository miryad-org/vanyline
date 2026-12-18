import { ref, type Ref } from 'vue';

/** Un favori de la navigation : un projet, ou une sandbox d'un projet. Pour un
 *  projet, `name` = `project`. Le navigateur ne retient que ces noms — jamais
 *  de contenu. */
export interface Favorite {
  kind: 'project' | 'sandbox';
  project: string;
  name: string;
}

const STORAGE_KEY = 'vanyline.nav.favorites';
/** Au plus 8 favoris mémorisés ; la plus ancienne sort quand on ajoute la 9ᵉ. */
const MAX_FAVORITES = 8;

/** Vrai si `entry` a la forme d'un `Favorite` (champs de bonne nature et `kind`
 *  connu) ; tout le reste lu depuis le stockage est écarté. */
function isFavoriteShape(entry: unknown): entry is Favorite {
  return (
    entry !== null &&
    typeof entry === 'object' &&
    ((entry as Favorite).kind === 'project' || (entry as Favorite).kind === 'sandbox') &&
    typeof (entry as Favorite).project === 'string' &&
    typeof (entry as Favorite).name === 'string'
  );
}

/** Relit la liste mémorisée. Un stockage absent, refusé (exception à l'accès)
 *  ou illisible (JSON invalide, forme inattendue) vaut une liste vide — jamais
 *  une erreur. */
function readFavorites(): Favorite[] {
  let raw: string | null;
  try {
    raw = localStorage.getItem(STORAGE_KEY);
  } catch {
    return [];
  }
  if (raw === null) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(isFavoriteShape);
  } catch {
    return [];
  }
}

/** Mémorise la liste. Un stockage refusé à l'écriture n'est jamais une erreur :
 *  la liste reste en mémoire pour la session. */
function writeFavorites(favorites: Favorite[]): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(favorites));
  } catch {
    // Stockage refusé : la liste ne sera pas relue au prochain chargement.
  }
}

function sameFavorite(a: Favorite, b: Favorite): boolean {
  return a.kind === b.kind && a.project === b.project && a.name === b.name;
}

/** Favoris de navigation mémorisés dans le navigateur (clé
 *  `vanyline.nav.favorites`) : liste réactive, au plus 8 entrées (la plus
 *  ancienne sort quand on ajoute la 9ᵉ), sans doublon (identité =
 *  kind + project + name). `toggle` ajoute le favori absent ou retire le
 *  présent. Contrat : `frontend/src/components/shell/shell.sdd`. */
export function useFavorites(): {
  favorites: Ref<Favorite[]>;
  isFavorite: (favorite: Favorite) => boolean;
  toggle: (favorite: Favorite) => void;
} {
  const favorites = ref<Favorite[]>(readFavorites());

  function isFavorite(favorite: Favorite): boolean {
    return favorites.value.some((f) => sameFavorite(f, favorite));
  }

  function toggle(favorite: Favorite): void {
    favorites.value = isFavorite(favorite)
      ? favorites.value.filter((f) => !sameFavorite(f, favorite))
      : [...favorites.value, favorite].slice(-MAX_FAVORITES);
    writeFavorites(favorites.value);
  }

  return { favorites, isFavorite, toggle };
}