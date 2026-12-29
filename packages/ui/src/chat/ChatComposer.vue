<script setup lang="ts">
/** Zone de saisie du chat (`chat.sdd`, Exposes `ChatComposer`, Handles « Saisie ») :
 *  `<form>` avec `<textarea>` qui grandit de 1 à 6 lignes puis défile, `Entrée`
 *  envoie, `Maj+Entrée` insère un retour à la ligne, `Entrée` pendant une
 *  composition IME n'envoie pas. Un texte vide ou blanc n'envoie rien ; après
 *  l'envoi la saisie est vidée, la hauteur remise et le focus gardé. Pendant un
 *  tour (`submitted`/`streaming`) la saisie reste utilisable mais n'envoie pas
 *  et le bouton d'envoi devient « Arrêter » (émet `stop`). Couleurs
 *  exclusivement par les jetons de `frontend/src/theme.css` (Must `chat.sdd`).
 *  Rien n'est journalisé. Images jointes (`images.sdd`) : coller (presse-papiers)
 *  ou déposer sur la zone de saisie joint les images — chacune a une vignette et
 *  un bouton « Retirer » au nom accessible ; un fichier refusé (type, taille,
 *  total) affiche un message de refus sans toucher au texte en cours ni aux
 *  images déjà jointes. Coller du texte reste inchangé. Le texte reste
 *  obligatoire : avec des images et sans texte, l'envoi est désactivé et une
 *  explication s'affiche. `submit` porte `(text, images)` ; après l'envoi,
 *  images et texte sont vidés. */
import { computed, ref } from 'vue';
import {
  readImage,
  MAX_IMAGES_TOTAL_BYTES,
  type ImageAttachment,
} from './images';
import type { AttachmentsRegistry } from './attachments';

/** Interligne de repli quand `getComputedStyle` ne renvoie pas de valeur
 *  numérique (tests jsdom) ; la borne de croissance vaut 6 × cet interligne. */
const LINE_HEIGHT_FALLBACK_PX = 20;
const MAX_LINES = 6;

const props = defineProps<{
  /** État du tour côté session : seuls `submitted`/`streaming` bloquent l'envoi. */
  status: 'ready' | 'submitted' | 'streaming' | 'error';
  /** Désactive la saisie et les boutons. */
  disabled?: boolean;
  /** Registre de pièces jointes de la session (`attachments.sdd`, tâche
   *  `pièces jointes`) : la liste des pièces en attente et leur retrait. Un
   *  envoi sans texte mais avec pièce est permis ; la composition du message
   *  (blocs + texte tapé) appartient à la session (`takeMessage`). */
  attachments?: AttachmentsRegistry;
}>();

const emit = defineEmits<{
  /** Envoi du texte, déjà `trim()`é et non blanc, avec les images jointes. */
  submit: [text: string, images: ImageAttachment[]];
  /** Demande d'arrêt du tour en cours. */
  stop: [];
}>();

const text = ref('');
const input = ref<HTMLTextAreaElement | null>(null);

/** Image en attente d'envoi, avec sa taille d'origine en octets (la borne du
 *  total `MAX_IMAGES_TOTAL_BYTES` porte sur les octets des fichiers, pas sur
 *  le base64 rendu). */
interface PendingImage {
  /** Pièce jointe lue par `readImage`. */
  attachment: ImageAttachment;
  /** Taille du fichier d'origine, en octets. */
  bytes: number;
}

/** Images jointes au prochain message, dans l'ordre de jointure. */
const images = ref<PendingImage[]>([]);
/** Messages de refus (`images.sdd`) : un par fichier refusé, dans l'ordre. */
const rejections = ref<string[]>([]);
/** Fichiers en cours de lecture (`images.sdd`) : tant qu'il en reste,
 *  l'envoi est désactivé. */
const reading = ref(0);
/** Octets des fichiers en cours de lecture : comptés dans le total dès la
 *  jonction — deux jonctions rapprochées ne le dépassent pas (`images.sdd`). */
const readingBytes = ref(0);

/** Somme des octets des images déjà jointes. */
const totalBytes = computed(() =>
  images.value.reduce((sum, pending) => sum + pending.bytes, 0),
);

/** Le texte reste obligatoire (`images.sdd`) : avec des images et sans texte,
 *  l'envoi est désactivé et la zone le dit. */
const needsTextHint = computed(
  () => images.value.length > 0 && text.value.trim() === '',
);

/** Pièces jointes en attente (registre de la session — `attachments.sdd`,
 *  tâche `pièces jointes`) : la liste affichée et le bouton « Retirer ». */
const pendingAttachments = computed(
  () => props.attachments?.pending.value ?? [],
);

/** Un envoi sans texte mais avec pièce est permis (tâche `pièces jointes`,
 *  `chat.sdd`) — mais pas quand des images sont jointes : avec des images, le
 *  texte reste obligatoire (`images.sdd`). */
const attachmentOnlyAllowed = computed(
  () => images.value.length === 0 && pendingAttachments.value.length > 0,
);

const turnInProgress = computed(
  () => props.status === 'submitted' || props.status === 'streaming',
);

function adjustHeight(): void {
  const element = input.value;
  if (element === null) return;
  element.style.height = 'auto';
  const lineHeight =
    Number.parseFloat(window.getComputedStyle(element).lineHeight) ||
    LINE_HEIGHT_FALLBACK_PX;
  const maxHeight = lineHeight * MAX_LINES;
  element.style.height = `${Math.min(element.scrollHeight, maxHeight)}px`;
}

function onInput(event: Event): void {
  text.value = (event.target as HTMLTextAreaElement).value;
  adjustHeight();
}

function onKeydown(event: KeyboardEvent): void {
  // Maj+Entrée laisse le saut de ligne ; une composition IME en cours garde
  // son Entrée (confirmation de composition, pas un envoi).
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  send();
}

/** Joint les fichiers donnés (`images.sdd`) : chaque fichier est lu par
 *  `readImage` ou refusé avec un message — le texte en cours et les images
 *  déjà jointes restent intacts dans les deux cas. Le total (23 Mio) est
 *  vérifié après la lecture : les octets des lectures en cours comptent,
 *  deux jonctions rapprochées ne le dépassent pas. Les messages de refus
 *  précédents disparaissent à chaque jonction — y compris quand cette
 *  jonction refuse tout. */
async function addFiles(files: File[]): Promise<void> {
  rejections.value = [];
  for (const file of files) {
    if (
      totalBytes.value + readingBytes.value + file.size >
      MAX_IMAGES_TOTAL_BYTES
    ) {
      rejections.value.push(
        `« ${file.name} » : le total des images jointes dépasserait 23 Mio.`,
      );
      continue;
    }
    reading.value += 1;
    readingBytes.value += file.size;
    try {
      const attachment = await readImage(file);
      images.value.push({ attachment, bytes: file.size });
    } catch (error) {
      rejections.value.push(
        error instanceof Error
          ? error.message
          : `« ${file.name} » : image refusée.`,
      );
    } finally {
      reading.value -= 1;
      readingBytes.value -= file.size;
    }
  }
}

/** Le presse-papiers porte du texte (`images.sdd`) : le type `text/plain` y
 *  est déclaré — le collage du texte doit alors rester celui du navigateur. */
function clipboardHasText(data: DataTransfer | null | undefined): boolean {
  if (data === null || data === undefined) return false;
  return Array.from(data.types ?? []).includes('text/plain');
}

/** Un fichier de type image (`images.sdd`) : collé avec du texte, seul un
 *  fichier image passe à la lecture ; un fichier d'un autre type est ignoré
 *  sans message. */
function isImageFile(file: File): boolean {
  return file.type.startsWith('image/');
}

/** Collage (`images.sdd`) : des fichiers dans le presse-papiers sont joints.
 *  Si le presse-papiers porte aussi du texte, le collage du texte n'est pas
 *  empêché (comportement du navigateur) : les images sont jointes en plus et
 *  un fichier d'un autre type est ignoré sans message. Un collage de texte
 *  seul (aucun fichier) reste inchangé — l'événement n'est pas consommé. */
function onPaste(event: Event): void {
  const data = (event as ClipboardEvent).clipboardData;
  const files = Array.from(data?.files ?? []);
  if (files.length === 0) return;
  const withText = clipboardHasText(data);
  if (!withText) event.preventDefault();
  void addFiles(withText ? files.filter(isImageFile) : files);
}

/** Le glisser porte des fichiers (`images.sdd`) : pendant le survol seule la
 *  liste des TYPES est fiable (`Files`), au dépôt la liste des fichiers l'est
 *  aussi. */
function dragHasFiles(event: DragEvent): boolean {
  const data = event.dataTransfer;
  if (data === null) return false;
  if (data.files.length > 0) return true;
  return Array.from(data.types ?? []).includes('Files');
}

/** Survol d'un glisser (`images.sdd`) : le preventDefault n'a lieu que si le
 *  glisser porte des fichiers — déposer du texte sélectionné reste le
 *  comportement du navigateur. */
function onDragover(event: DragEvent): void {
  if (dragHasFiles(event)) event.preventDefault();
}

/** Dépôt sur la zone de saisie (`images.sdd`) : les fichiers déposés sont
 *  joints ; le dépôt n'est consommé que s'il porte des fichiers — déposer du
 *  texte sélectionné reste le comportement du navigateur (qui insère le
 *  texte dans la saisie). */
function onDrop(event: DragEvent): void {
  if (!dragHasFiles(event)) return;
  event.preventDefault();
  const files = Array.from(event.dataTransfer?.files ?? []);
  if (files.length > 0) void addFiles(files);
}

/** Retire une image jointe par son identifiant (bouton « Retirer »). */
function removeImage(id: string): void {
  images.value = images.value.filter(
    (pending) => pending.attachment.id !== id,
  );
}

function send(): void {
  const trimmed = text.value.trim();
  // Envoi désactivé tant qu'une image est en cours de lecture (`images.sdd`).
  if (turnInProgress.value || reading.value > 0) return;
  // Sans texte : rien, sauf une pièce jointe à côté d'aucune image
  // (`attachmentOnlyAllowed` — tâche `pièces jointes`, `chat.sdd`).
  if (trimmed === '' && !attachmentOnlyAllowed.value) return;
  emit(
    'submit',
    trimmed,
    images.value.map((pending) => pending.attachment),
  );
  text.value = '';
  images.value = [];
  // Les messages de refus disparaissent à l'envoi (`images.sdd`).
  rejections.value = [];
  if (input.value !== null) {
    input.value.style.height = '';
    input.value.focus();
  }
}
</script>

<template>
  <form
    class="chat-composer"
    @submit.prevent="send"
    @dragover="onDragover"
    @drop="onDrop"
  >
    <!-- Bandeau des pièces jointes et des refus (`images.sdd`,
         `attachments.sdd`) : pleine largeur au-dessus de la saisie. -->
    <div
      v-if="
        images.length > 0 ||
        rejections.length > 0 ||
        needsTextHint ||
        pendingAttachments.length > 0
      "
      class="chat-composer__extras"
    >
      <!-- Pièces jointes en attente (`attachments.sdd`, tâche
           `pièces jointes`) : chaque pièce avec son retrait au nom
           accessible. La composition et le vidage du registre appartiennent
           à la session (`takeMessage`). -->
      <div v-if="pendingAttachments.length > 0" class="chat-composer__pieces">
        <div
          v-for="piece in pendingAttachments"
          :key="piece.id"
          class="chat-composer__piece"
        >
          <span class="chat-composer__piece-label">
            {{ piece.kind }} : {{ piece.label }}
          </span>
          <button
            type="button"
            class="chat-composer__remove"
            :aria-label="`Retirer ${piece.label}`"
            @click="props.attachments?.remove(piece.id)"
          >
            Retirer
          </button>
        </div>
      </div>
      <div v-if="images.length > 0" class="chat-composer__thumbs">
        <div
          v-for="pending in images"
          :key="pending.attachment.id"
          class="chat-composer__thumb"
        >
          <img
            class="chat-composer__thumb-img"
            :src="`data:${pending.attachment.mediaType};base64,${pending.attachment.data}`"
            :alt="pending.attachment.name"
          />
          <button
            type="button"
            class="chat-composer__remove"
            :aria-label="`Retirer ${pending.attachment.name}`"
            @click="removeImage(pending.attachment.id)"
          >
            Retirer
          </button>
        </div>
      </div>
      <p
        v-for="(message, index) in rejections"
        :key="index"
        class="chat-composer__rejection"
      >
        {{ message }}
      </p>
      <p v-if="needsTextHint" class="chat-composer__hint">
        Ajoutez un texte pour envoyer l'image jointe.
      </p>
    </div>
    <textarea
      ref="input"
      class="chat-composer__input"
      rows="1"
      aria-label="Message"
      placeholder="Écrire un message…"
      :value="text"
      :disabled="props.disabled"
      @input="onInput"
      @keydown="onKeydown"
      @paste="onPaste"
    />
    <button
      v-if="turnInProgress"
      type="button"
      class="chat-composer__button"
      aria-label="Arrêter"
      :disabled="props.disabled"
      @click="emit('stop')"
    >
      <svg
        viewBox="0 0 16 16"
        width="14"
        height="14"
        aria-hidden="true"
        fill="currentColor"
      >
        <rect x="4" y="4" width="8" height="8" rx="1" />
      </svg>
    </button>
    <button
      v-else
      type="button"
      class="chat-composer__button"
      aria-label="Envoyer"
      :disabled="
        props.disabled ||
        reading > 0 ||
        (text.trim() === '' && !attachmentOnlyAllowed)
      "
      @click="send"
    >
      <svg
        viewBox="0 0 16 16"
        width="14"
        height="14"
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <path d="M8 13 V3" />
        <path d="M4 7 l4 -4 4 4" />
      </svg>
    </button>
  </form>
</template>

<style scoped>
/* Coquille (Handles « Saisie » de chat.sdd) : bord --border, rayon 8 px, fond
   --surface-2, focus-within → bordure --accent. Hauteur au repos ≤ 44 px :
   1 ligne de 20 px + 2 × 10 px de padding + 2 × 1 px de bordure = 42 px.
   `flex-wrap` laisse le bandeau des pièces jointes (`images.sdd`) prendre la
   pleine largeur au-dessus de la saisie sans changer la hauteur au repos. */
.chat-composer {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 8px;
  margin: 8px;
  padding: 0 8px 0 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface-2);
}

.chat-composer:focus-within {
  border-color: var(--accent);
}

/* Bandeau des vignettes, refus et explication (`images.sdd`) : pleine
   largeur, au-dessus de la saisie. Couleurs par les jetons uniquement. */
.chat-composer__extras {
  flex: 0 0 100%;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 8px 0 12px;
}

.chat-composer__thumbs {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

/* Pièces jointes en attente (`attachments.sdd`, tâche `pièces jointes`) :
   même présentation que les vignettes — puce bordée, retrait à droite.
   Couleurs par les jetons uniquement. */
.chat-composer__pieces {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.chat-composer__piece {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
  color: var(--text);
  font-size: 12px;
}

.chat-composer__piece-label {
  overflow-wrap: anywhere;
  min-width: 0;
}

.chat-composer__thumb {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
}

.chat-composer__thumb-img {
  width: 48px;
  height: 48px;
  object-fit: cover;
  border-radius: 4px;
}

.chat-composer__remove {
  padding: 2px 6px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--muted);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.chat-composer__remove:hover {
  color: var(--text);
}

.chat-composer__remove:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}

.chat-composer__rejection {
  margin: 0;
  color: var(--err);
  font-size: 12px;
}

.chat-composer__hint {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
}

.chat-composer__input {
  flex: 1;
  min-width: 0;
  box-sizing: border-box;
  padding: 10px 12px;
  border: none;
  background: transparent;
  color: var(--text);
  font: inherit;
  line-height: 20px;
  resize: none;
  overflow-y: auto;
}

.chat-composer__input:focus {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.chat-composer__input:disabled {
  color: var(--muted);
}

/* Bouton carré de var(--ctl-h) au plus (convention du dépôt : repli 32 px). */
.chat-composer__button {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h, 32px);
  height: var(--ctl-h, 32px);
  margin-bottom: 5px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: var(--accent-bg);
  color: var(--accent-text);
  cursor: pointer;
}

.chat-composer__button:disabled {
  opacity: 0.5;
  cursor: default;
}

.chat-composer__button:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}
</style>