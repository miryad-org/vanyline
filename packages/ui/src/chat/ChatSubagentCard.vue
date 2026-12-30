<script lang="ts">
import type { InjectionKey } from 'vue';
import type { UIMessage } from 'ai';

/** Clé d'injection du chargeur de sous-conversation (`chatRender.sdd`,
 *  Scenario `carte de sous-agent`, tâche 0.2.0) : l'hôte fournit par
 *  `provide` une fonction `(session) => Promise<UIMessage[]>` — l'UI ne
 *  connaît aucune URL. Sans fournisseur, la carte n'offre pas le bouton
 *  « Voir la conversation ». */
export const subSessionLoaderKey: InjectionKey<(session: string) => Promise<UIMessage[]>> =
  Symbol('subSessionLoader');
</script>

<script setup lang="ts">
import { computed, inject, ref } from 'vue';
import ChatMarkdown from './ChatMarkdown.vue';
import ChatNotice from './ChatNotice.vue';

/** Carte d'un sous-agent (`chatRender.sdd`, Exposes — Scenario
 *  `carte de sous-agent`, tâche 0.2.0) : une partie `data-subagent` du flux
 *  lymaille, rendue HORS du bloc d'activité. Elle montre le nom de l'agent,
 *  son état (« en cours », « terminé », « annulé », « échec »,
 *  « interrompu », « lancé en arrière-plan » — un état inconnu passe tel
 *  quel, jamais inventé) et, le run
 *  terminé, sa durée. Avec un chargeur de sous-conversation fourni par l'hôte
 *  (`subSessionLoaderKey` — l'UI ne connaît aucune URL), « Voir la
 *  conversation » l'ouvre en LECTURE seule (messages rendus comme le chat,
 *  aucune saisie), chargés une seule fois ; un chargement en échec affiche
 *  une notice — jamais l'erreur brute, qui peut fuir une URL. Sans chargeur,
 *  pas de bouton. Couleurs exclusivement par les jetons de
 *  `frontend/src/theme.css` (Must `chatRender.sdd`). Rien n'est journalisé :
 *  ni les messages de la sous-conversation, ni l'erreur. */
const props = defineProps<{
  /** Identifiant du run du sous-agent (tel que produit par `groupParts`). */
  run: string;
  /** Identifiant de la session du sous-agent : passe au chargeur fourni par
   *  l'hôte (`subSessionLoaderKey`). */
  session: string;
  /** Nom de l'agent sous-agent. */
  agent: string;
  /** État du run : `running`, puis `valid`, `failed`, `cancelled`,
   *  `interrupted` ou `detached` (le tour a fini sans que le run n'ait
   *  terminé). Un état inconnu est affiché tel quel. */
  state: string;
  /** Durée du run en millisecondes ; `null` tant qu'il est en cours ou que la
   *  durée est inconnue — rien n'est affiché dans ce cas. */
  durationMs: number | null;
}>();

/** Libellés des états connus (Scenario `carte de sous-agent`) : un état
 *  inconnu est rendu tel quel — la carte ne l'invente pas. */
const STATE_LABELS: Record<string, string> = {
  running: 'en cours',
  valid: 'terminé',
  cancelled: 'annulé',
  failed: 'échec',
  interrupted: 'interrompu',
  // Le tour a fini sans que le run n'ait terminé : la carte n'affirme pas
  // qu'il tourne encore (`lymailleTransport.sdd`, Scenario « un sous-agent
  // détaché quand le tour finit » ; libellé : `chatRender.sdd`).
  detached: 'lancé en arrière-plan',
};

const stateLabel = computed(() => STATE_LABELS[props.state] ?? props.state);

/** Durée d'un pas : « 120 ms » jusqu'à 1000 ms compris, « 12,0 s » au-delà —
 *  même format que le résumé de `summarizeActivity` (`chatParts.ts`). */
function formatDuration(ms: number): string {
  if (ms >= 1000) return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
  return `${ms} ms`;
}

/** La durée n'est affichée QUE quand le run est terminé et qu'elle est
 *  connue (Scenario `carte de sous-agent` : « et, terminé, sa durée »). */
const duration = computed<string | null>(() => {
  if (props.state === 'running' || props.durationMs === null) return null;
  return formatDuration(props.durationMs);
});

/** Chargeur de sous-conversation fourni par l'hôte, ou `null` : sans lui, la
 *  carte n'offre pas de bouton (Scenario `carte de sous-agent`). */
const loader = inject(subSessionLoaderKey, null);

/** La conversation est-elle ouverte ? Chargée UNE seule fois (cache) :
 *  replier puis rouvrir ne rappelle pas le chargeur. */
const open = ref(false);
const loaded = ref<UIMessage[] | null>(null);
const loadError = ref(false);

async function toggle(): Promise<void> {
  open.value = !open.value;
  if (!open.value || loader === null || loaded.value !== null || loadError.value) return;
  try {
    loaded.value = await loader(props.session);
  } catch {
    // L'erreur brute peut fuir une URL interne : elle n'est JAMAIS affichée —
    // une notice au texte fixe, et rien n'est journalisé (Must).
    loadError.value = true;
  }
}

/** Texte d'un message de la sous-conversation : les parties `text` jointes
 *  par un saut de ligne. Défensif (même esprit que `chatParts.ts`) : toute
 *  partie qui n'est pas un texte est sautée — la carte ne rend aucun bruit
 *  et ne lève jamais d'exception. */
function messageText(msg: UIMessage): string {
  const parts: unknown[] = Array.isArray(msg.parts) ? msg.parts : [];
  const texts: string[] = [];
  for (const part of parts) {
    if (part === null || typeof part !== 'object') continue;
    const record = part as Record<string, unknown>;
    if (record.type !== 'text') continue;
    if (typeof record.text === 'string' && record.text !== '') texts.push(record.text);
  }
  return texts.join('\n');
}

/** Messages chargés, en texte — vides tant que rien n'est chargé. Rendus en
 *  LECTURE seule (Scenario `carte de sous-agent`) : aucune saisie. */
const loadedTexts = computed(() =>
  (loaded.value ?? []).map(messageText).filter((text) => text !== ''),
);
</script>

<template>
  <div class="chat-subagent-card">
    <div class="chat-subagent-card__head">
      <span class="chat-subagent-card__agent">{{ agent }}</span>
      <span class="chat-subagent-card__state">{{ stateLabel }}</span>
      <span v-if="duration !== null" class="chat-subagent-card__duration">{{ duration }}</span>
    </div>
    <!-- Bouton OFFERT seulement quand l'hôte a fourni un chargeur
         (`subSessionLoaderKey`) : sans chargeur, pas de bouton. -->
    <button
      v-if="loader !== null"
      type="button"
      class="chat-subagent-card__toggle"
      :aria-expanded="open"
      @click="toggle"
    >
      Voir la conversation
    </button>
    <div v-if="open && loader !== null" class="chat-subagent-card__conversation">
      <!-- Chargement en échec : notice au texte fixe, jamais l'erreur brute. -->
      <ChatNotice v-if="loadError" kind="err" text="Impossible de charger la sous-conversation" />
      <!-- Les messages sont rendus comme le chat, en lecture seule : aucun
           champ de saisie dans la carte. -->
      <ChatMarkdown v-for="(text, index) in loadedTexts" :key="index" :text="text" />
    </div>
  </div>
</template>

<style scoped>
.chat-subagent-card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 6px 8px;
}

.chat-subagent-card__head {
  display: flex;
  align-items: baseline;
  gap: 6px;
  font-size: 12px;
}

.chat-subagent-card__agent {
  font-weight: 600;
  color: var(--text);
}

.chat-subagent-card__state {
  color: var(--muted);
}

.chat-subagent-card__duration {
  margin-left: auto;
  color: var(--muted);
  font-size: 12px;
}

.chat-subagent-card__toggle {
  background: none;
  border: none;
  padding: 0;
  margin-top: 4px;
  color: var(--muted);
  font-size: 11px;
  font-family: inherit;
  cursor: pointer;
}

.chat-subagent-card__toggle:hover {
  color: var(--text);
}

.chat-subagent-card__conversation {
  margin-top: 6px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}
</style>