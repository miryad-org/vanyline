// Service worker vanyline — sans cache (contrat : frontend.sdd, scenario
// « service worker sans cache »). Aucune réponse n'est servie depuis un
// stockage local : chaque requête va au réseau, donc une montée de version de
// l'app est vue au prochain chargement. Pas de mode hors ligne.
//
// Le gestionnaire `fetch` est présent mais passif : il n'intercepte aucune
// requête et ne substitue jamais de réponse — le réseau reste la seule source.

self.addEventListener('fetch', () => {
  // Passif : ne rien faire, la requête suit son cours vers le réseau.
});