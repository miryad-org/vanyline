<script setup lang="ts">
// Contrat : ./ArtifactFrame.sdd. SEUL composant qui rend le HTML d'un artefact
// (contenu écrit par un LLM, JavaScript compris) : iframe à origine opaque,
// `sandbox="allow-scripts"` exactement, alimenté par `srcdoc` préfixé de la
// politique CSP — et, pour un `svg`, de la feuille de style fixe qui fait tenir
// le dessin dans la largeur sans marge. Aucune communication postMessage avec
// l'application ; le html n'est jamais inséré ailleurs que dans `srcdoc` (jamais
// v-html). Un second chargement de l'iframe (l'artefact a navigué) remplace
// l'iframe par un message ; elle n'est pas rechargée.

import { computed, ref } from 'vue';

const props = withDefaults(
  defineProps<{
    /** HTML de l'artefact, écrit par un LLM : rendu isolé via `srcdoc`. */
    html: string;
    /** Format de l'artefact (Exposes) : `svg` rend le dessin dans le MÊME cadre
     *  isolé, préfixé d'une feuille de style fixe (Handles de la spec). */
    format?: 'html' | 'svg';
    /** Intitulé annoncé par `title` sur l'`iframe`. */
    title: string;
    /** Zoom : transformation CSS de l'`iframe`, bornée à [0.25, 2]. */
    zoom?: number;
  }>(),
  { format: 'html', zoom: 1 },
);

/** Politique CSP placée AVANT tout contenu de l'artefact (Handles de la spec) :
 *  interdit tout accès réseau et toute ressource externe. */
const CSP =
  `<meta http-equiv="Content-Security-Policy" ` +
  `content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; ` +
  `img-src data:; font-src data:">`;

/** Feuille de style fixe du rendu `svg` (Handles de la spec) : sans marge, le
 *  dessin tient dans la largeur du cadre sans déborder. */
const SVG_STYLE = '<style>html,body{margin:0;padding:0}svg{display:block;max-width:100%;height:auto}</style>';

/** `srcdoc` : la politique, puis — pour un `svg` — la feuille de style fixe, puis le
 *  contenu de l'artefact (Must : la politique AVANT tout contenu). */
const srcdoc = computed(() =>
  props.format === 'svg' ? `${CSP}${SVG_STYLE}${props.html}` : `${CSP}${props.html}`,
);

/** Zoom borné à [0.25, 2] (Exposes de la spec). */
const zoomStyle = computed(() => `transform: scale(${Math.min(Math.max(props.zoom, 0.25), 2)});`);

const escaped = ref(false);
let loads = 0;

/** Le premier chargement est celui du `srcdoc` ; tout chargement suivant
 *  signifie que l'artefact a navigué : on remplace l'`iframe` (Scenario
 *  « tentative de sortie »), sans la recharger. */
function onLoad(): void {
  loads += 1;
  if (loads > 1) escaped.value = true;
}
</script>

<template>
  <iframe
    v-if="!escaped"
    :srcdoc="srcdoc"
    sandbox="allow-scripts"
    referrerpolicy="no-referrer"
    :title="title"
    :style="zoomStyle"
    @load="onLoad"
  />
  <p v-else class="artifact-frame-escape">
    Cet artefact a tenté de quitter sa page.
  </p>
</template>