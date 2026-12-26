// Tâche 0.2.0 « date du dernier fetch » de ProjectsWidget.sdd et
// ScreenContextBar.sdd : âge relatif du dernier fetch d'un projet, affiché à côté de
// « Cloné ». Utilitaire partagé par les deux composants (spec .sdd non requise : pur
// formatage, sans état ni accès aux données).

/** Âge d'un dernier fetch : texte relatif affiché et date complète (info-bulle `title`). */
export interface FetchAge {
  /** Texte relatif, par exemple « à jour il y a 12 min ». */
  label: string;
  /** Date complète du fetch, pour l'info-bulle. */
  full: string;
}

/** Âge relatif de `status.lastFetch` (date RFC 3339) ; `null` quand la valeur est
 *  absente ou illisible — alors rien de plus n'est affiché. Les paliers suivent les
 *  autres dates relatives de l'app : minutes, puis heures, puis jours, puis la date
 *  du jour au-delà d'une semaine. */
export function fetchAge(iso: string | null | undefined): FetchAge | null {
  if (iso === null || iso === undefined) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  const diff = Math.max(0, Date.now() - date.getTime());
  const minutes = Math.floor(diff / 60_000);
  let label: string;
  if (minutes < 1) {
    label = "à jour à l'instant";
  } else if (minutes < 60) {
    label = `à jour il y a ${minutes} min`;
  } else {
    const hours = Math.floor(minutes / 60);
    if (hours < 24) {
      label = `à jour il y a ${hours} h`;
    } else {
      const days = Math.floor(hours / 24);
      label = days < 7 ? `à jour il y a ${days} j` : date.toLocaleDateString('fr-FR');
    }
  }
  return { label, full: date.toLocaleString('fr-FR') };
}