/**
 * Enregistre le service worker vanyline (`/sw.js`) au démarrage de l'app.
 *
 * Contrat : `frontend.sdd`, scenario « service worker sans cache » — l'enregistrement
 * n'a lieu que dans le build de production (`import.meta.env.PROD`) et là où
 * `serviceWorker` existe ; un échec d'enregistrement est journalisé et n'empêche
 * rien (pas de mode hors ligne : l'app se sert toujours du réseau).
 */
export function registerServiceWorker(): void {
  if (!import.meta.env.PROD) {
    return;
  }
  if (!('serviceWorker' in navigator)) {
    return;
  }
  navigator.serviceWorker.register('/sw.js').catch((error: unknown) => {
    // « Un échec d'enregistrement est journalisé et n'empêche rien » (frontend.sdd).
    // Le logger partagé du frontend n'existe pas encore ; `console.error` n'est pas
    // `console.log` (Must de frontend.sdd) et ne remplace aucune sortie applicative.
    console.error("Échec d'enregistrement du service worker", error);
  });
}