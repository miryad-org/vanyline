<script setup lang="ts">
// Contrat : ./ImagePreview.sdd — Scenarios « image affichée », « SVG piégé »
// et « lecture en échec » ; ../ide.sdd, Scenarios « visualiser une image »
// et « aperçu depuis l'arborescence » ; contrat serveur de la lecture
// binaire : /sandbox/src/ws/fs.sdd.
//
// Aperçu d'une image du workspace (PNG/JPEG/GIF/WebP/AVIF/BMP/ICO/SVG) dans
// un onglet `preview:<chemin>` de l'IDE. Le fichier est lu dans la sandbox en
// base64 (client /ws/fs injecté) et rendu par un `<img>` dont la source est
// une URL `data:` au MIME déduit de l'extension — le contenu du fichier n'est
// JAMAIS analysé comme HTML : un SVG piégé (script, gestionnaire d'erreur)
// ne s'exécute pas. Couleurs : jetons de `theme.css` seulement ; fond en
// damier pour la transparence.
import { computed, inject, onBeforeUnmount, ref, watch, type Ref } from 'vue';
import type { SandboxFsClient } from '../../api/sandboxWs';
import { imageMimeForPath } from '../ideDocuments';

const props = defineProps<{
  /** Chemin du fichier image (relatif à la racine du workspace). */
  path: string;
}>();

/** Client /ws/fs partagé (fourni par IdeShell) — `null` tant que le
 *  ticket/minage n'est pas résolu (même garde que `panels/MarkdownPreview.vue`
 *  : la lecture attend sa résolution). */
const fsClient = inject<Ref<SandboxFsClient | null>>(
  'sandbox-fs',
  ref(null) as Ref<SandboxFsClient | null>,
);

// --- Lecture -------------------------------------------------------------------

/** Génération de lecture : incrémentée à chaque démarrage de lecture. Une
 *  réponse dont la génération est ancienne est périmée : elle n'écrit plus
 *  rien — une relecture lente ne fait pas revivre un contenu ou une erreur
 *  dépassés (Handles d'ImagePreview.sdd). */
let generation = 0;

/** Lecture aboutie : contenu base64 + taille en octets (contrat `fs.sdd`) ;
 *  `null` tant que la lecture n'a pas abouti, effacée à chaque changement de
 *  chemin et en cas d'échec — aucune image obsolète ne reste affichée. */
const data = ref<{ content: string; size: number } | null>(null);

/** Message d'échec de lecture (fichier absent, trop gros, sandbox trop
 *  ancienne qui ne connaît pas la lecture binaire) ; effacé dès qu'une
 *  lecture aboutit. */
const loadError = ref<string | null>(null);

/** Dimensions naturelles de l'image chargée (px) — lues à l'événement `load`
 *  de l'élément. Conservées tant que le chemin et la lecture ne changent
 *  pas (une relecture au contenu identique ne recharge pas l'image). */
const dimensions = ref<{ width: number; height: number } | null>(null);

let disposed = false;

/** Lit le fichier dans la sandbox en base64. Une réponse tardive après
 *  démontage n'écrit plus rien ; chaque lecture porte la génération courante
 *  — une réponse périmée (génération avancée depuis) n'écrit plus rien. */
async function load(): Promise<void> {
  if (disposed) return;
  const fs = fsClient.value;
  if (!fs) return;
  const current = ++generation;
  try {
    const result = await fs.readBase64(props.path);
    if (disposed || current !== generation) return;
    loadError.value = null;
    data.value = result;
  } catch (e) {
    if (disposed || current !== generation) return;
    // Échec : plus d'image (aucune image obsolète) et un message lisible
    // (Scenario « lecture en échec »).
    data.value = null;
    dimensions.value = null;
    loadError.value = `Impossible de lire l'image : ${
      e instanceof Error ? e.message : String(e)
    }`;
  }
}

// Le client /ws/fs se résout après le montage (ticket + handshake WS) : la
// lecture attend sa résolution et s'abonne aux `file-changed` (relecture
// quand la sandbox signale un changement SUR CE chemin — Handles).
let stopFsWatch: (() => void) | undefined;
let stopFileChanged: (() => void) | undefined;
stopFsWatch = watch(
  fsClient,
  (fs) => {
    if (!fs) return;
    stopFsWatch?.();
    stopFsWatch = undefined;
    stopFileChanged = fs.onEvent('file-changed', (frame: { path?: unknown }) => {
      if (disposed) return;
      if (frame.path === props.path) void load();
    });
    void load();
  },
  { immediate: true },
);

// Changement de chemin (onglet) : contenu, erreur et dimensions effacés,
// relecture fraîche — la lecture en vol est périmée (génération).
watch(
  () => props.path,
  () => {
    if (disposed) return;
    data.value = null;
    loadError.value = null;
    dimensions.value = null;
    void load();
  },
);

/** Dimensions naturelles lues à l'événement `load` de l'image. */
function onImageLoad(event: Event): void {
  const img = event.target;
  if (!(img instanceof HTMLImageElement)) return;
  dimensions.value = { width: img.naturalWidth, height: img.naturalHeight };
}

onBeforeUnmount(() => {
  disposed = true;
  stopFsWatch?.();
  stopFileChanged?.();
});

// --- Rendu ----------------------------------------------------------------------

/** Source `data:` de l'image : MIME déduit de l'extension (table unique avec
 *  `isImageOrSvgPath`, cf. `ideDocuments.ts`), contenu en base64. `null` tant
 *  que la lecture n'a pas abouti. */
const src = computed<string | null>(() => {
  if (data.value === null) return null;
  const mime = imageMimeForPath(props.path);
  if (mime === null) return null;
  return `data:${mime};base64,${data.value.content}`;
});

/** Nom de base : dernier segment après `/` — texte alternatif de l'image
 *  (Scenario « image affichée »). */
const alt = computed(() => {
  const slash = props.path.lastIndexOf('/');
  return slash === -1 ? props.path : props.path.slice(slash + 1);
});
</script>

<template>
  <div class="image-preview" data-test="image-preview">
    <!-- Lecture en échec (fichier absent, trop gros, sandbox trop ancienne) :
         message lisible, aucune image (Scenario « lecture en échec »). -->
    <p
      v-if="loadError !== null"
      class="image-preview__error"
      data-test="image-preview-error"
      role="alert"
    >
      {{ loadError }}
    </p>
    <template v-else-if="src !== null">
      <!-- Le contenu du fichier n'existe que dans cette source : jamais
           injecté dans le DOM autrement (un SVG n'exécute alors ni script ni
           requête — Scenario « SVG piégé », Must not). Le fond en damier rend
           visible la transparence (Handles). -->
      <div class="image-preview__stage" data-test="image-preview-stage">
        <img
          class="image-preview__img"
          data-test="image-preview-img"
          :src="src"
          :alt="alt"
          @load="onImageLoad"
        />
      </div>
      <!-- Dimensions en pixels (image chargée) et taille en octets (réponse
           de lecture) sous l'image (Handles). -->
      <p class="image-preview__meta" data-test="image-preview-meta">
        <span v-if="dimensions !== null"
          >{{ dimensions.width }} × {{ dimensions.height }} px ·
        </span>
        {{ data?.size }} octets
      </p>
    </template>
    <p
      v-else
      class="image-preview__loading"
      data-test="image-preview-loading"
      role="status"
    >
      Chargement…
    </p>
  </div>
</template>

<style scoped>
/* Aperçu d'images au thème (ide.sdd : couleurs par les jetons de theme.css
   seulement — garde `ide.guard.spec.ts`). */
.image-preview {
  height: 100%;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.image-preview__stage {
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 10px;
  overflow: auto;
  /* Damier de transparence (deux zones de jeton) : une image à canal alpha
     reste lisible sur le fond de l'onglet. */
  background: repeating-conic-gradient(var(--surface-2) 0% 25%, transparent 0% 50%) 0 0 / 16px 16px;
}
/* L'image tient dans l'onglet sans déformation (Handles). */
.image-preview__img {
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
}
.image-preview__meta {
  padding: 6px 14px;
  border-top: 1px solid var(--border);
  color: var(--muted);
  font-size: 12px;
}
.image-preview__loading {
  padding: 12px;
  color: var(--muted);
  font-size: 13px;
}
.image-preview__error {
  padding: 12px;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>