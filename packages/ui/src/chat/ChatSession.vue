<script lang="ts">
import type { InjectionKey, Ref } from 'vue';

/** Clé d'injection de l'emplacement d'en-tête de l'hôte (`chat.sdd`,
 *  Scenario `indicateur de l'en-tête de l'assistant`) : l'hôte de l'écran
 *  (le `AssistantPanel` du shell, `shell.sdd`) fournit par `provide` un
 *  élément — ou une ref vers l'élément, résolu après son montage — situé
 *  juste après son titre ; `ChatSession` y téléporte son indicateur de
 *  statistiques de session. Sans fournisseur, l'indicateur tient en une
 *  ligne discrète au-dessus des messages (Scenario `un seul titre`). */
export const chatHeaderTarget: InjectionKey<HTMLElement | Ref<HTMLElement | null>> =
  Symbol('chatHeaderTarget');
</script>

<script setup lang="ts">
/** Session de chat (`chat.sdd`, Exposes `ChatSession`) : porte `useChat`
 *  (identifiant = conversation, transport injecté), reprend l'historique via
 *  le port `ChatBackend`, signale un changement de fichiers une fois par
 *  nouvelle partie `data-script` et compose `ChatMessageList` (liste, seul
 *  élément qui défile) et `ChatComposer` (saisie ancrée en bas). La colonne
 *  est une colonne flex à hauteur imposée par le parent : la hauteur ne vient
 *  jamais du contenu (Handles « Mise en page »). L'erreur d'un tour s'affiche
 *  dans une bande `role="alert"` avec « Réessayer » (`regenerate`) ; la bande
 *  s'efface au tour suivant (Handles « Erreur du tour »).
 *  Statistiques de session (Scenario `statistiques de session`) : les morceaux
 *  `data-context_usage` et `data-turn_stats` du flux sont absorbés par la
 *  session — rien n'est ajouté aux messages — et les statistiques connues
 *  sont remises dans l'événement `stats` et dans l'indicateur, téléporté dans
 *  l'emplacement d'en-tête fourni par l'hôte (`chatHeaderTarget`, Scenario
 *  `indicateur de l'en-tête de l'assistant`) ; sans emplacement, il tient en
 *  une ligne discrète alignée à droite au-dessus des messages (Scenario
 *  `un seul titre` — la session ne rend aucun titre « Assistant » ni en-tête à
 *  elle). L'indicateur est fait de deux étiquettes-boutons (« % » et « t/s »)
 *  sans info-bulle native : chacune ouvre une bulle Popover de reka-ui (détail
 *  de l'usage et du débit, Scenario `détail d'une étiquette de statistiques`),
 *  téléportée dans le DOM — utilisable même lorsque l'indicateur est lui-même
 *  téléporté. Les valeurs sont remises à zéro au changement de conversation. Elles
 *  ne sont pas persistées : elles apparaissent au premier tour vécu. Couleurs
 *  exclusivement par les jetons de `frontend/src/theme.css` (Must). Rien n'est
 *  journalisé. */
import { computed, inject, isRef, nextTick, onMounted, ref, watch } from 'vue';
import { useChat } from '@ai-sdk/vue';
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui';
import type { UIMessageChunk } from 'ai';
import type { ChatTransport, UIMessage, ChatBackend } from '../ports';
import type { ImageAttachment } from './images';
import { createAttachments, type AttachmentsRegistry } from './attachments';
import ChatMessageList from './ChatMessageList.vue';
import ChatComposer from './ChatComposer.vue';

/** Occupation de la fenêtre de contexte (`context_usage`). */
interface ContextUsage {
  /** Jetons utilisés dans la fenêtre. */
  used: number;
  /** Nombre maximal de jetons de la fenêtre. */
  max: number;
  /** L'usage est une estimation plutôt qu'un comptage exact. */
  estimated: boolean;
}

/** Dernières statistiques d'un tour (`turn_stats`) : chaque champ est
 *  défensif — `null` quand l'événement ne le porte pas. */
interface TurnStats {
  elapsedMs: number | null;
  inferenceMs: number | null;
  toolsMs: number | null;
  steps: number | null;
  promptTokens: number | null;
  completionTokens: number | null;
  reasoningTokens: number | null;
  ttftMs: number | null;
  tokensPerSecondMilli: number | null;
}

/** Payload de l'événement `stats` : l'occupation du contexte et les dernières
 *  statistiques de tour, chacune inconnue (`null`) tant qu'elle n'est pas
 *  parvenue. */
interface SessionStats {
  contextUsage: ContextUsage | null;
  turnStats: TurnStats | null;
}

const props = defineProps<{
  conversationId: string;
  /** Registre de pièces jointes du chat (`attachments.sdd`, tâche
   *  `pièces jointes`) : fourni par l'hôte, sinon la session en crée un avec
   *  `createAttachments` — un registre par chat. */
  attachments?: AttachmentsRegistry;
}>();
const emit = defineEmits<{ stats: [stats: SessionStats] }>();

/** Registre de pièces jointes : celui de l'hôte, sinon un registre neuf. */
const attachmentsRegistry = props.attachments ?? createAttachments();

const chatBackend = inject<ChatBackend>('vanyline.chatBackend');
const injectedTransport = inject<ChatTransport<UIMessage>>('vanyline.chatTransport');
const notifyFsChange = inject<() => void>('notify-fs-change', () => {});

/** Emplacement d'en-tête fourni par l'hôte (`chatHeaderTarget`, Scenario
 *  `indicateur de l'en-tête de l'assistant`) : l'élément fourni, ou la valeur
 *  d'une ref (l'hôte la résout après son montage) ; `null` sans emplacement —
 *  l'indicateur tient alors en place, en une ligne discrète au-dessus des
 *  messages (Scenario `un seul titre`). */
const injectedHeaderTarget = inject(chatHeaderTarget, null);
const headerTarget = computed<HTMLElement | null>(() => {
  const provided = injectedHeaderTarget;
  if (provided === null) return null;
  return isRef(provided) ? provided.value : provided;
});

/** Occupation du contexte connue, ou `null` : remise à zéro au changement de
 *  conversation (`chat.sdd`, Scenario `statistiques de session`). */
const contextUsage = ref<ContextUsage | null>(null);
/** Dernières statistiques de tour connues, ou `null`. */
const turnStats = ref<TurnStats | null>(null);

/** Étiquette dont la bulle de détail est ouverte ; `null` quand aucune —
 *  une seule bulle à la fois (Scenario `détail d'une étiquette de
 *  statistiques`). Remise à zéro au changement de conversation. */
const openTag = ref<'usage' | 'speed' | null>(null);

/** Applique le changement d'ouverture d'une étiquette : l'ouvrir la fait
 *  fermer l'autre ; la fermer ne change rien si l'autre a pris la main entre-
 *  temps. */
function onTagOpenChange(tag: 'usage' | 'speed', open: boolean): void {
  if (open) openTag.value = tag;
  else if (openTag.value === tag) openTag.value = null;
}

/** Champ numérique défensif : tout ce qui n'est pas un nombre fini donne
 *  `null` (statistique inconnue), jamais une exception. */
function finiteNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

/** Lit `value` comme un objet simple : tout le reste donne `{}` (déensif). */
function asRecord(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' ? (value as Record<string, unknown>) : {};
}

/** Remet les statistiques connues dans l'événement `stats`. */
function emitStats(): void {
  emit('stats', { contextUsage: contextUsage.value, turnStats: turnStats.value });
}

/** Absorbe un morceau de statistique du flux : vrai quand le morceau est un
 *  morceau de statistique (consommé, jamais transmis à `useChat` — rien n'est
 *  ajouté aux messages). Un morceau malformé est consommé sans changer
 *  l'état. */
function consumeStatsChunk(chunk: UIMessageChunk): boolean {
  if (chunk.type !== 'data-context_usage' && chunk.type !== 'data-turn_stats') return false;
  const data = asRecord((chunk as { data?: unknown }).data);
  if (chunk.type === 'data-context_usage') {
    const used = finiteNumber(data.used);
    const max = finiteNumber(data.max);
    if (used !== null && max !== null) {
      contextUsage.value = { used, max, estimated: data.estimated === true };
      emitStats();
    }
    return true;
  }
  const stats: TurnStats = {
    elapsedMs: finiteNumber(data.elapsed_ms),
    inferenceMs: finiteNumber(data.inference_ms),
    toolsMs: finiteNumber(data.tools_ms),
    steps: finiteNumber(data.steps),
    promptTokens: finiteNumber(data.prompt_tokens),
    completionTokens: finiteNumber(data.completion_tokens),
    reasoningTokens: finiteNumber(data.reasoning_tokens),
    ttftMs: finiteNumber(data.mean_ttft_ms),
    tokensPerSecondMilli: finiteNumber(data.tokens_per_second_milli),
  };
  // Un tour sans aucune statistique connue ne remplace pas les précédentes.
  if (Object.values(stats).every((value) => value === null)) return true;
  turnStats.value = stats;
  emitStats();
  return true;
}

/** Flux enveloppé : les morceaux de statistique sont absorbés (`stats`), les
 *  autres traversent tels quels — `useChat` ne voit jamais les statistiques. */
function stripStats(source: ReadableStream<UIMessageChunk>): ReadableStream<UIMessageChunk> {
  const reader = source.getReader();
  return new ReadableStream<UIMessageChunk>({
    async pull(controller) {
      for (;;) {
        let result: ReadableStreamReadResult<UIMessageChunk>;
        try {
          result = await reader.read();
        } catch (err) {
          controller.error(err);
          return;
        }
        if (result.done) {
          controller.close();
          return;
        }
        if (consumeStatsChunk(result.value)) continue;
        controller.enqueue(result.value);
        return;
      }
    },
    cancel(reason) {
      return reader.cancel(reason);
    },
  });
}

/** Transport injecté enveloppé : mêmes méthodes, flux de statistiques absorbé.
 *  `undefined` quand aucun transport n'est injecté (comportement inchangé). */
const transport: ChatTransport<UIMessage> | undefined =
  injectedTransport === undefined
    ? undefined
    : {
        sendMessages: (options) =>
          injectedTransport.sendMessages(options).then((stream) => stripStats(stream)),
        reconnectToStream: (options) =>
          injectedTransport
            .reconnectToStream(options)
            .then((stream) => (stream === null ? null : stripStats(stream))),
      };

const { messages, status, error, sendMessage, regenerate, stop } = useChat({
  id: props.conversationId,
  transport,
});

// Les valeurs d'une autre conversation sont remises à zéro au changement de
// conversation (`chat.sdd`, Scenario `statistiques de session`) : l'en-tête
// revient à son titre seul et l'événement `stats` porte des valeurs nulles.
watch(
  () => props.conversationId,
  () => {
    contextUsage.value = null;
    turnStats.value = null;
    openTag.value = null;
    emitStats();
  },
);

/** Nombre entier avec séparateur de milliers français (espace). */
function formatCount(value: number): string {
  return String(Math.round(value)).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
}

/** Durée en millisecondes : « 155 ms » jusqu'à 1000 ms compris, « 1,2 s » au-
 *  delà (même forme que les durées d'activité). */
function formatDuration(ms: number): string {
  if (ms >= 1000) return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
  return `${Math.round(ms)} ms`;
}

/** Débit en jetons par seconde : « 41,5 t/s » (millièmes, séparateur décimal
 *  français). */
function formatSpeed(tokensPerSecondMilli: number): string {
  return `${(tokensPerSecondMilli / 1000).toFixed(1).replace('.', ',')} t/s`;
}

/** Libellé de l'occupation du contexte : « 19 % », préfixé « ~ » quand l'usage
 *  est estimé ; `null` tant qu'elle n'est pas connue
 *  (Scenario `indicateur de l'en-tête de l'assistant`). */
const usageLabel = computed<string | null>(() => {
  const usage = contextUsage.value;
  if (usage === null || usage.max <= 0) return null;
  const percent = Math.round((usage.used / usage.max) * 100);
  return `${usage.estimated ? '~ ' : ''}${percent} %`;
});

/** Libellé de la vitesse : « 41,5 t/s » ; `null` tant qu'elle n'est pas
 *  connue. */
const speedLabel = computed<string | null>(() => {
  const stats = turnStats.value;
  if (stats === null || stats.tokensPerSecondMilli === null) return null;
  return formatSpeed(stats.tokensPerSecondMilli);
});

// Une étiquette qui disparaît emporte sa bulle : elle ne se rouvre pas au retour de la valeur.
watch([usageLabel, speedLabel], ([usage, speed]) => {
  if ((openTag.value === 'usage' && usage === null) || (openTag.value === 'speed' && speed === null)) {
    openTag.value = null;
  }
});

/** Ligne du détail d'une bulle : libellé et valeur. */
interface DetailRow {
  /** Libellé de la ligne (« Jetons utilisés »…). */
  label: string;
  /** Valeur déjà formatée. */
  value: string;
}

/** Détail de la bulle de l'étiquette « % » : jetons utilisés et maximum,
 *  mention « Estimé » quand l'usage est estimé — chaque ligne absente quand sa
 *  valeur est inconnue, les valeurs suivent le flux bulle ouverte
 *  (Scenario `détail d'une étiquette de statistiques`). */
const usageDetails = computed<DetailRow[]>(() => {
  const usage = contextUsage.value;
  if (usage === null || usage.max <= 0) return [];
  const rows: DetailRow[] = [
    { label: 'Jetons utilisés', value: formatCount(usage.used) },
    { label: 'Maximum', value: formatCount(usage.max) },
  ];
  if (usage.estimated) rows.push({ label: 'Estimé', value: 'oui' });
  return rows;
});

/** Détail de la bulle de l'étiquette « t/s » : débit, durées totale,
 *  d'inférence et d'outils, temps jusqu'au premier jeton, jetons d'entrée, de
 *  sortie et de raisonnement, nombre d'inférences — chaque ligne absente quand
 *  sa statistique est inconnue, les valeurs suivent le flux bulle ouverte
 *  (Scenario `détail d'une étiquette de statistiques`). */
const speedDetails = computed<DetailRow[]>(() => {
  const stats = turnStats.value;
  if (stats === null) return [];
  const rows: DetailRow[] = [];
  if (stats.tokensPerSecondMilli !== null) {
    rows.push({ label: 'Débit', value: formatSpeed(stats.tokensPerSecondMilli) });
  }
  if (stats.elapsedMs !== null) {
    rows.push({ label: 'Durée', value: formatDuration(stats.elapsedMs) });
  }
  if (stats.inferenceMs !== null) {
    rows.push({ label: 'Inférence', value: formatDuration(stats.inferenceMs) });
  }
  if (stats.toolsMs !== null) {
    rows.push({ label: 'Outils', value: formatDuration(stats.toolsMs) });
  }
  if (stats.ttftMs !== null) {
    rows.push({ label: 'Premier jeton', value: formatDuration(stats.ttftMs) });
  }
  if (stats.promptTokens !== null) {
    rows.push({ label: "Jetons d'entrée", value: formatCount(stats.promptTokens) });
  }
  if (stats.completionTokens !== null) {
    rows.push({ label: 'Jetons de sortie', value: formatCount(stats.completionTokens) });
  }
  if (stats.reasoningTokens !== null) {
    rows.push({ label: 'Jetons de raisonnement', value: formatCount(stats.reasoningTokens) });
  }
  if (stats.steps !== null) rows.push({ label: 'Inférences', value: String(stats.steps) });
  return rows;
});

/** Parts du temps modèle et des outils dans la bulle « t/s »
 *  (Scenario `barre modèle / outils`). Les deux durées doivent être connues
 *  et positives ou nulles ; une somme nulle ne produit pas de barre. */
interface TimeSplit {
  /** Durée d'inférence en millisecondes. */
  inference: number;
  /** Durée des outils en millisecondes. */
  tools: number;
  /** Part du temps modèle dans la somme. */
  inferenceShare: number;
  /** Part du temps outils dans la somme. */
  toolsShare: number;
}

const timeSplit = computed<TimeSplit | null>(() => {
  const stats = turnStats.value;
  if (
    stats === null ||
    stats.inferenceMs === null ||
    stats.toolsMs === null ||
    stats.inferenceMs < 0 ||
    stats.toolsMs < 0
  ) {
    return null;
  }
  const total = stats.inferenceMs + stats.toolsMs;
  if (total <= 0) return null;
  return {
    inference: stats.inferenceMs,
    tools: stats.toolsMs,
    inferenceShare: stats.inferenceMs / total,
    toolsShare: stats.toolsMs / total,
  };
});

/** Liste de messages — `scrollToBottom()` est exposé par `ChatMessageList`
 *  (appelé après la reprise de l'historique). */
const listRef = ref<InstanceType<typeof ChatMessageList> | null>(null);

/** Identifiants des parties `data-script` déjà signalées : un script peut
 *  avoir écrit dans la sandbox, l'explorateur de l'IDE se rafraîchit une fois
 *  par nouvelle partie (`chat.sdd`, Handles « Signaler un changement de
 *  fichiers »). */
const seenScriptIds = new Set<string>();
watch(
  messages,
  (msgs) => {
    for (const m of msgs) {
      for (const p of m.parts as Array<Record<string, unknown>>) {
        if (p.type !== 'data-script') continue;
        const id = p.id;
        if (typeof id !== 'string' || seenScriptIds.has(id)) continue;
        seenScriptIds.add(id);
        notifyFsChange();
      }
    }
  },
  { deep: true },
);

onMounted(async () => {
  try {
    const records = await chatBackend!.loadMessages(props.conversationId);
    // Reprise d'une session (`chat.sdd`, Handles « Reprise ») : un
    // enregistrement qui porte des parties s'affiche par ces parties (même
    // rendu que le direct) ; sinon le texte de `content` seul.
    messages.value = records.map((r) => ({
      id: r.id,
      role: r.role,
      parts:
        Array.isArray(r.parts) && r.parts.length > 0
          ? r.parts
          : [{ type: 'text' as const, text: r.content }],
    })) as UIMessage[];
    // À l'ouverture d'une session reprise, la liste est au bas. `stick` reste
    // vrai : le `ResizeObserver` de la liste suit ensuite le markdown rendu en
    // différé jusqu'à stabilisation (`chat.sdd`, Handles « Suivi du bas »).
    await nextTick();
    listRef.value?.scrollToBottom();
  } catch {
    // Historique optionnel — une conversation neuve n'a simplement aucun message.
  }
});

/** Envoi de la saisie (`ChatComposer` émet un texte déjà `trim()`é et les
 *  images jointes — `images.sdd`) : les pièces jointes voyagent dans le
 *  texte (`attachments.sdd`, tâche `pièces jointes`) — `takeMessage` compose
 *  les blocs avec le texte tapé et vide le registre en attente. Chaque image
 *  part en partie `file` avec une URL `data:` construite depuis le base64 nu
 *  que porte `readImage`. Sans image, le message part tel quel (pas de champ
 *  `files`). */
function onSubmit(text: string, images: ImageAttachment[]): void {
  const composed = attachmentsRegistry.takeMessage(text);
  if (images.length === 0) {
    void sendMessage({ text: composed });
    return;
  }
  void sendMessage({
    text: composed,
    files: images.map((image) => ({
      type: 'file' as const,
      mediaType: image.mediaType,
      url: `data:${image.mediaType};base64,${image.data}`,
      filename: image.name,
    })),
  });
}

/** Arrêt du tour en cours (bouton « Arrêter » de `ChatComposer`). */
function onStop(): void {
  void stop();
}

/** « Réessayer » : relance le dernier tour en échec. */
function onRetry(): void {
  void regenerate();
}
</script>

<template>
  <div class="chat-session">
    <!-- Indicateur de statistiques (`chat.sdd`, Scenario `indicateur de
         l'en-tête de l'assistant`) : téléporté dans l'emplacement d'en-tête
         fourni par l'hôte (`chatHeaderTarget`, à côté de son titre) ; sans
         emplacement, une ligne discrète alignée à droite au-dessus des
         messages (Scenario `un seul titre`). La session ne rend AUCUN titre
         « Assistant » ni en-tête à elle ; sans statistique, rien n'est rendu.
         Deux étiquettes-bouton (Scenario `détail d'une étiquette de
         statistiques`) : chacune ouvre sous elle une bulle (Popover de
         reka-ui, téléportée dans le DOM par `PopoverPortal` — utilisable
         même lorsque l'indicateur est lui-même téléporté) qui reste ouverte,
         texte sélectionnable, jusqu'à un nouveau clic sur l'étiquette, un
         clic ailleurs ou Échap ; une seule bulle à la fois (`openTag`).
         Aucune info-bulle native (`title`). -->
    <Teleport :to="headerTarget" :disabled="headerTarget === null">
      <span
        v-if="usageLabel !== null || speedLabel !== null"
        class="chat-stats"
        :class="{ 'chat-stats--line': headerTarget === null }"
      >
        <PopoverRoot
          v-if="usageLabel !== null"
          :open="openTag === 'usage'"
          @update:open="(open: boolean) => onTagOpenChange('usage', open)"
        >
          <PopoverTrigger
            class="chat-stats__tag chat-stats__usage"
            :aria-label="`Contexte : ${usageLabel}`"
            >{{ usageLabel }}</PopoverTrigger
          >
          <PopoverPortal>
            <PopoverContent class="chat-stats-popover" side="bottom" align="end">
              <p v-for="row in usageDetails" :key="row.label" class="chat-stats-popover__row">
                {{ row.label }} : {{ row.value }}
              </p>
            </PopoverContent>
          </PopoverPortal>
        </PopoverRoot>
        <PopoverRoot
          v-if="speedLabel !== null"
          :open="openTag === 'speed'"
          @update:open="(open: boolean) => onTagOpenChange('speed', open)"
        >
          <PopoverTrigger
            class="chat-stats__tag chat-stats__speed"
            :aria-label="`Débit : ${speedLabel}`"
            >{{ speedLabel }}</PopoverTrigger
          >
          <PopoverPortal>
            <PopoverContent class="chat-stats-popover" side="bottom" align="end">
              <p v-for="row in speedDetails" :key="row.label" class="chat-stats-popover__row">
                {{ row.label }} : {{ row.value }}
              </p>
              <div v-if="timeSplit !== null" class="chat-stats-popover__time">
                <div class="chat-stats-popover__time-bar" aria-hidden="true">
                  <span
                    class="chat-stats-popover__time-model"
                    :style="{
                      flexGrow: String(timeSplit.inferenceShare),
                      minWidth: timeSplit.inference > 0 ? '2px' : '0',
                      background: 'var(--err)',
                    }"
                  ></span>
                  <span
                    class="chat-stats-popover__time-tools"
                    :style="{
                      flexGrow: String(timeSplit.toolsShare),
                      minWidth: timeSplit.tools > 0 ? '2px' : '0',
                      background: 'var(--ok)',
                    }"
                  ></span>
                </div>
                <div class="chat-stats-popover__time-legend">
                  <span>Modèle : {{ formatDuration(timeSplit.inference) }}</span>
                  <span>Outils : {{ formatDuration(timeSplit.tools) }}</span>
                </div>
              </div>
            </PopoverContent>
          </PopoverPortal>
        </PopoverRoot>
      </span>
    </Teleport>

    <!-- Copie : `useChat` mute le même tableau à chaque fragment, une référence
         neuve fait redessiner la liste (`chat.sdd`, Handles « Flux »). -->
    <ChatMessageList
      ref="listRef"
      :messages="[...messages]"
      :status="status"
      class="chat-session__list"
    />

    <div v-if="error" class="chat-error" role="alert">
      <span class="chat-error__text">{{ error.message }}</span>
      <button type="button" class="chat-error__retry" @click="onRetry">
        Réessayer
      </button>
    </div>

    <ChatComposer
      :status="status"
      :attachments="attachmentsRegistry"
      @submit="onSubmit"
      @stop="onStop"
    />
  </div>
</template>

<style scoped>
/* Colonne à hauteur imposée par le parent (Handles « Mise en page ») : la
   liste est seule à défiler, la saisie reste ancrée en bas. Couleurs
   exclusivement par les jetons de theme.css. */
.chat-session {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

.chat-session__list {
  flex: 1;
  min-height: 0;
}

/* Indicateur de statistiques (`chat.sdd`, Scenarios `indicateur de l'en-tête
   de l'assistant` et `un seul titre`) : une ligne discrète. Téléporté dans
   l'emplacement d'en-tête de l'hôte, il tient à côté de son titre ; sans
   emplacement, la variante `--line` en fait une ligne pleine largeur alignée
   à droite, au-dessus des messages. Couleurs exclusivement par les jetons de
   theme.css (Must). */
.chat-stats {
  display: inline-flex;
  gap: 8px;
  font-size: 11.5px;
  color: var(--muted);
  border-radius: 4px;
}

/* Étiquette-bouton de l'indicateur (Scenario `détail d'une étiquette de
   statistiques`) : nom accessible natif, activation au clavier par Entrée /
   Espace ; le focus visible est celui des jetons (Must `chat.sdd`). */
.chat-stats__tag {
  padding: 1px 8px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface-2);
  color: var(--muted);
  font: inherit;
  font-size: 11.5px;
  cursor: pointer;
}

.chat-stats__tag:hover {
  color: var(--text);
}

.chat-stats__tag:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}

/* Variante « sans emplacement » : une ligne seule, alignée à droite, au-dessus
   des messages. */
.chat-stats--line {
  display: flex;
  justify-content: flex-end;
  padding: 2px 12px;
}

/* Bande d'erreur du tour (Handles « Erreur du tour ») : message lisible,
   bouton « Réessayer », au-dessus de la saisie. */
.chat-error {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  font-size: 12px;
  color: var(--err);
  border-top: 1px solid var(--err);
  background: var(--surface);
}

.chat-error__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.chat-error__retry {
  flex: none;
  padding: 2px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  cursor: pointer;
}

.chat-error__retry:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}
</style>

<style>
/* Non scoped (même raison que DialogShell) : `PopoverPortal` téléporte la
   bulle hors de l'arborescence du composant — le CSS scoped de Vue ne
   l'atteindrait pas. La bulle doit rester utilisable quand l'indicateur est
   lui-même téléporté dans l'en-tête de l'hôte (Scenario `indicateur de
   l'en-tête de l'assistant`). Le sélecteur global `[role='dialog']` de
   DialogShell atteint aussi cette bulle : `.chat-stats-popover[role='dialog']`
   (spécificité supérieure) annule tout ce qui déformerait le positionnement
   de floating-ui (transform, centrage, dimensionnement) et pose le style de
   la bulle — couleurs exclusivement par les jetons de theme.css (Must). */
.chat-stats-popover[role='dialog'] {
  /* `relative`, jamais `fixed` : reka positionne le PARENT, qui mesure ce contenu. */
  position: relative;
  top: auto;
  left: auto;
  width: auto;
  height: auto;
  transform: none;
  z-index: 1000;
  max-width: none;
  max-height: none;
  overflow: visible;
  padding: 6px 10px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  color: var(--text);
  font-size: 12px;
  user-select: text;
}

.chat-stats-popover__row {
  margin: 0;
  padding: 1px 0;
  white-space: nowrap;
}

/* Barre modèle / outils (Scenario `barre modèle / outils`) : deux parts
   horizontales dont les facteurs de croissance sont leurs parts de la somme
   des durées. Le minimum de 2 px est posé en ligne seulement pour une part
   non nulle ; une part nulle garde une largeur nulle. */
.chat-stats-popover__time {
  margin-top: 4px;
}

.chat-stats-popover__time-bar {
  display: flex;
  width: 100%;
  height: 4px;
  overflow: hidden;
  border-radius: 2px;
}

.chat-stats-popover__time-model,
.chat-stats-popover__time-tools {
  flex-basis: 0;
  flex-shrink: 1;
}

.chat-stats-popover__time-legend {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 2px 8px;
  margin-top: 2px;
  color: var(--muted);
  font-size: 11px;
}
</style>