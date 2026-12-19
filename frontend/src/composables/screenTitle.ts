// Contrat : ./shell.sdd (« screenTitle »). Un titre partagé (un seul état de
// module : une seule application, un seul titre) que l'écran dont le titre n'est pas
// dans la route (tableau complémentaire, titre éditable par « Renommer ») pose à son
// montage et à chaque renommage, et retire à son démontage ; `AppBreadcrumb` le lit
// pour le dernier segment de la route `dashboard` (« Accueil » seul tant qu'il est
// vide).
import { ref, type Ref } from 'vue';

/** État partagé du titre d'écran (au niveau du module : un seul dans l'application). */
const title = ref('');

/** Le titre partagé de l'écran et ses gestes : `setTitle` le pose (chargement,
 *  renommage validé), `clear` le retire (démontage de l'écran). */
export function useScreenTitle(): {
  title: Readonly<Ref<string>>;
  setTitle(t: string): void;
  clear(): void;
} {
  return {
    title,
    setTitle(t: string): void {
      title.value = t;
    },
    clear(): void {
      title.value = '';
    },
  };
}