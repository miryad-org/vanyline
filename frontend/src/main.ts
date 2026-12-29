import { createApp } from 'vue';
import { useDark } from '@vueuse/core';
import ui from '@nuxt/ui/vue-plugin';
import './style.css';
import './assets/css/main.css';
import App from './App.vue';
import { router } from './router';
import { codeHighlighter } from './components/codeHighlighter';
import { diagramRenderer } from './components/diagramRenderer';
import { registerServiceWorker } from './registerServiceWorker';
import { restoreSavedRoute } from './api/client';

const app = createApp(App);
// Le port de coloration est fourni à la RACINE (`ToolsetForm.sdd`, Must) : tous les
// écrans (réglages, chat) reçoivent le même colorant que l'éditeur de l'IDE, pas
// seulement le chat (le `provide` de `ContextChat.vue` reste en place).
app.provide('vanyline.codeHighlighter', codeHighlighter);
// Le port de rendu des diagrammes mermaid du chat (`chatRender.sdd`, Exposes
// « Diagrammes ») est fourni là où le port de coloration l'est : mêmes blocs
// « mermaid » rendus partout (rendu partagé avec `MermaidWidget`).
app.provide('vanyline.diagramRenderer', diagramRenderer);
app.use(router).use(ui).mount('#app');

// Reconnexion (`api/client.sdd`, scenario « la reconnexion ramène où l'on était ») :
// après le flow OIDC, l'app recharge à l'accueil ; la route gardée avant le login
// y attend — on la rétablit une fois (puis la valeur est effacée). Le
// remplacement de la navigation initiale vers l'accueil annule l'affichage
// fugitif de celui-ci ; un rejet (garde, annulation) nous laisse où l'app est.
restoreSavedRoute((path) => {
  router.replace(path).catch(() => {
    // Navigation refusée : la route gardée a déjà été effacée, on reste à l'accueil.
  });
});

// `@nuxt/ui/vue-plugin` pose son propre plugin de dark mode (`useDark()` de
// `@vueuse/core`, cf. sa source), qui suit par défaut la préférence système/
// `localStorage` — indépendant du thème sombre fixe du reste du shell (les
// jetons de `theme.css`, Element Plus). Si le système n'est pas en dark mode, les
// tokens de couleur Nuxt UI rendent en clair sur notre fond sombre → mauvais
// contraste. L'app n'a jamais eu de mode clair : on force le dark mode plutôt
// que de suivre une préférence système sans rapport avec notre thème.
useDark().value = true;

// Service worker (frontend.sdd, scenario « service worker sans cache ») :
// enregistrement au démarrage — build de production seulement et là où
// `serviceWorker` existe, garde portée par `registerServiceWorker`.
registerServiceWorker();
