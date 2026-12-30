<script setup lang="ts">
// Contrat : FeedWidget.sdd — widget `feed` d'un tableau de projet (`dsd/app/feeds.md#FR-3`,
// `FR-5`, `P-6`) : les entrées récentes des sources de veille du projet, les non lues
// d'abord et en gras, « Marquer lu », et la gestion des sources (ajout, retrait) dans le
// même cadre. Exige un projet (`widgetRegistry.sdd`, `needs.project`) : le moteur refuse
// le montage sans lui ; monté hors contexte projet, le widget l'annonce et ne lit rien
// (même garde que ArtifactsWidget). Il lit UNIQUEMENT par les cinq fonctions de
// `feedsClient.ts` (Must) : aucune URL de flux n'est interrogée par le navigateur.
// Contenu tiers (`FR-5`) : titre et résumé rendus en TEXTE (interpolation, jamais
// `v-html`) ; seuls les liens `http:`/`https:` deviennent cliquables avec
// `rel="noopener noreferrer" target="_blank"` ; tout autre schéma (`javascript:`,
// `data:`) est du texte non cliquable.
// « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « flux ») : chaque entrée
// peut être jointe au chat de l'écran — une pièce `flux` (titre ; lien de l'entrée ;
// titre, source, date et résumé en texte) au registre `ide-attachments` injecté puis
// ouverture de l'assistant ; absent sans registre, rien n'est joint ni envoyé.

import { computed, onMounted, ref } from 'vue';
import { ApiError } from '../../../api/client';
import { addSource, listEntries, listSources, removeSource, setEntryState } from '../../../api/feedsClient';
import type { FeedEntry, FeedSource } from '../../../api/feedsClient';
import { useSendToAssistant } from '../../sendToAssistant';
import WidgetHeader from '../../common/WidgetHeader.vue';

const props = defineProps<{
  /** `config` `{ limit? }` (défaut 20, ≤ 50 — FeedWidget.sdd `Exposes`). */
  config?: unknown;
  /** Projet de l'écran — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  project?: string;
}>();

/** Défaut et borne haute de `limit` (`FeedWidget.sdd`, `Exposes` : défaut 20, ≤ 50). */
const LIMIT_DEFAUT = 20;
const LIMIT_MAX = 50;

/** `limit` de la `config` : défaut 20, entière, bornée à [1, 50] — une valeur absente ou
 *  non numérique retombe sur le défaut (la borne haute du serveur est 100, `limit`
 *  n'est qu'un confort d'affichage). */
const limit = computed<number>(() => {
  const cfg = props.config;
  const raw = cfg !== null && typeof cfg === 'object' ? (cfg as { limit?: unknown }).limit : undefined;
  if (typeof raw !== 'number' || !Number.isFinite(raw)) return LIMIT_DEFAUT;
  return Math.min(LIMIT_MAX, Math.max(1, Math.trunc(raw)));
});

/** État de la liste des entrées : squelette, lue, flux éteints (503) ou erreur. */
type EntriesState =
  | { status: 'loading' }
  | { status: 'ready'; entries: FeedEntry[] }
  /** 503 `VNL-APP-FDS-014` : flux éteints (moteur absent) — message dédié, pas de
   *  « Réessayer » (Handles : pas de réessai en boucle). */
  | { status: 'unavailable' }
  | { status: 'error'; message: string };

const entriesState = ref<EntriesState>({ status: 'loading' });

/** Les sources du projet (pied « Sources (N) »). */
const sources = ref<FeedSource[]>([]);
const sourcesState = ref<'loading' | 'ready' | 'error'>('loading');
const sourcesMessage = ref<string | null>(null);
/** Erreur d'une action (marquer lu, retirer une source) — jamais un rejet non géré. */
const actionError = ref<string | null>(null);

/** Le message d'une erreur, verbatim du serveur quand il existe (`ApiError`). */
function messageOf(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Les non lues en tête (`FeedWidget.sdd`, `Exposes`) : tri STABLE — l'ordre de
 *  l'API (de la plus récente à la plus ancienne) est conservé dans chaque groupe. */
function unreadFirst(entries: FeedEntry[]): FeedEntry[] {
  return [...entries].sort((a, b) => Number(a.read) - Number(b.read));
}

async function loadEntries(): Promise<void> {
  if (props.project === undefined) return;
  entriesState.value = { status: 'loading' };
  try {
    const entries = await listEntries(props.project, { limit: limit.value });
    entriesState.value = { status: 'ready', entries: unreadFirst(entries) };
  } catch (err) {
    if (err instanceof ApiError && err.status === 503) {
      entriesState.value = { status: 'unavailable' };
    } else {
      entriesState.value = { status: 'error', message: messageOf(err) };
    }
  }
}

async function loadSources(): Promise<void> {
  if (props.project === undefined) return;
  sourcesState.value = 'loading';
  try {
    sources.value = await listSources(props.project);
    sourcesState.value = 'ready';
    sourcesMessage.value = null;
  } catch (err) {
    sourcesState.value = 'error';
    sourcesMessage.value = messageOf(err);
  }
}

/** Relit les DEUX listes (ajout ou retrait d'une source : Handles/Scenario). */
function reload(): Promise<void[]> {
  return Promise.all([loadSources(), loadEntries()]);
}

onMounted(() => {
  if (props.project !== undefined) void reload();
});

/** Lien cliquable : seuls `http:` et `https:` (`FR-5`, Must not : ouvrir un lien sans
 *  `noopener`) ; tout autre schéma (`javascript:`, `data:`) ou toute URL invalide rend
 *  `null` — le titre reste du texte non cliquable. */
function safeLink(link: string | null): string | null {
  if (link === null) return null;
  try {
    const url = new URL(link);
    return url.protocol === 'http:' || url.protocol === 'https:' ? link : null;
  } catch {
    return null;
  }
}

/** Date relative (« il y a 3 h ») ; au-delà d'une semaine, la date du jour. */
function relativeDate(iso: string | null): string {
  if (iso === null) return '—';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const diffMs = Date.now() - date.getTime();
  if (diffMs < 0) return date.toLocaleDateString('fr-FR');
  const minutes = Math.floor(diffMs / 60_000);
  if (minutes < 1) return "à l'instant";
  if (minutes < 60) return `il y a ${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `il y a ${hours} h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `il y a ${days} j`;
  return date.toLocaleDateString('fr-FR');
}

/** Largeur d'affichage d'une URL de source (tronquée à l'écran, complète dans `title`). */
const URL_AFFICHE_MAX = 32;

function urlTrunc(url: string): string {
  return url.length > URL_AFFICHE_MAX ? `${url.slice(0, URL_AFFICHE_MAX)}…` : url;
}

/** « Marquer lu » (`FeedWidget.sdd`, Scenario) : `setEntryState(project, id, true)` puis
 *  l'entrée perd son gras (état local, sans relecture). */
async function markRead(entry: FeedEntry): Promise<void> {
  if (props.project === undefined) return;
  actionError.value = null;
  try {
    await setEntryState(props.project, entry.id, true);
    entry.read = true;
  } catch (err) {
    actionError.value = messageOf(err);
  }
}

// --- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « flux ») -----------------

/** Composable (`sendToAssistant.sdd`, Exposes) : fonction `send(attachment)` jointe
 *  au registre `ide-attachments` injecté puis ouvrant l'assistant ; `null` sans
 *  registre — le bouton n'est alors pas rendu. */
const sendToAssistant = useSendToAssistant();

/** « Envoyer à l'assistant » : joint l'entrée — une pièce `flux` (titre ; lien de
 *  l'entrée ; titre, source, date et résumé EN TEXTE, sans markup : le texte part
 *  tel quel) au registre injecté puis ouvre l'assistant. N'envoie rien, ne marque
 *  pas l'entrée lue et n'émet aucune requête (`sendToAssistant.sdd`, Must not). */
function sendEntryToAssistant(entry: FeedEntry): void {
  if (sendToAssistant === null) return;
  const lignes: string[] = [];
  if (entry.title !== null && entry.title !== '') lignes.push(entry.title);
  lignes.push(`${entry.source_label} · ${entry.published_at ?? '—'}`);
  if (entry.summary !== null && entry.summary !== '') lignes.push(entry.summary);
  sendToAssistant({
    kind: 'flux',
    label: entry.title ?? '—',
    ...(entry.link !== null ? { source: entry.link } : {}),
    text: lignes.join('\n'),
  });
}

// --- Gestion des sources (pied « Sources (N) ») --------------------------------------

const formUrl = ref('');
const formLabel = ref('');
const formKind = ref<'issues' | 'releases' | 'autre'>('autre');
/** Refus d'ajout (adresse non publique, plafond, doublon) : le message de l'API s'affiche
 *  SOUS le formulaire, la liste est inchangée (Handles). */
const formError = ref<string | null>(null);

async function submitSource(): Promise<void> {
  if (props.project === undefined) return;
  formError.value = null;
  try {
    await addSource(props.project, {
      url: formUrl.value.trim(),
      label: formLabel.value.trim(),
      kind: formKind.value,
    });
    formUrl.value = '';
    formLabel.value = '';
    formKind.value = 'autre';
    await reload();
  } catch (err) {
    formError.value = messageOf(err);
  }
}

/** Retirer une source : `removeSource` puis relecture des deux listes. */
async function retireSource(source: FeedSource): Promise<void> {
  if (props.project === undefined) return;
  actionError.value = null;
  try {
    await removeSource(props.project, source.id);
    await reload();
  } catch (err) {
    actionError.value = messageOf(err);
  }
}

/** État vide (`Exposes`) : aucune source déclarée pour le projet. */
const sansSource = computed(() => sourcesState.value === 'ready' && sources.value.length === 0);

// --- Dépliage du contenu d'une entrée (Scenario « déplier le contenu d'une entrée ») ---

/** Entrées dépliées (identifiants) : le dépliage est un état local, par entrée. */
const expanded = ref<Set<number>>(new Set());

function toggleExpand(id: number): void {
  const next = new Set(expanded.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  expanded.value = next;
}

/** Une entrée offre le dépliage seulement si son `content` est non vide (`FR-5` :
 *  le résumé seul reste affiché tel quel, il n'est pas dépliable). */
function hasContent(e: FeedEntry): boolean {
  return e.content !== null && e.content !== '';
}

/** Éléments qui cassent une ligne à l'extraction du contenu : un bloc coupe la ligne
 *  AVANT comme APRÈS (le texte qui le précède reste sur sa propre ligne), et les
 *  cellules d'un tableau (TD/TH) ne se collent pas (`FeedWidget.sdd`, Scenario
 *  « déplier le contenu d'une entrée », dernier And). */
const BLOCK_TAGS = new Set([
  'P', 'DIV', 'LI', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'BR', 'UL', 'OL', 'TR',
  'TABLE', 'SECTION', 'ARTICLE', 'BLOCKQUOTE', 'PRE', 'HR', 'TD', 'TH',
]);

/** Contenu d'une entrée en LIGNES DE TEXTE : `DOMParser` (document inerte — aucun
 *  élément du flux n'entre dans la page, aucune requête déclenchée par le contenu),
 *  jamais `innerHTML` ni `v-html` (`FR-5`, Scenario « déplier le contenu d'une
 *  entrée »). `script`/`style` sont ignorés ; les blocs cassent la ligne. */
function contentLines(content: string): string[] {
  const doc = new DOMParser().parseFromString(content, 'text/html');
  const lines: string[] = [];
  let current = '';
  const flush = (): void => {
    const text = current.trim();
    if (text !== '') lines.push(text);
    current = '';
  };
  const walk = (node: Node): void => {
    for (const child of node.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) {
        current += child.textContent ?? '';
      } else if (child.nodeType === Node.ELEMENT_NODE) {
        const el = child as Element;
        if (el.tagName === 'SCRIPT' || el.tagName === 'STYLE') continue;
        if (el.tagName === 'BR') {
          flush();
          continue;
        }
        // Un bloc coupe AUSSI la ligne du texte qui le PRÉCÈDE : on vide avant et
        // après le bloc (Scenario « déplier le contenu d'une entrée », dernier And).
        const block = BLOCK_TAGS.has(el.tagName);
        if (block) flush();
        walk(el);
        if (block) flush();
      }
    }
  };
  walk(doc.body);
  flush();
  return lines;
}

/** Action d'ajout de l'en-tête (« + », Scenario « en-tête et vide du bloc ») : ouvre la
 *  section « Sources » qui contient le formulaire « Ajouter une source ». */
const sourcesDetails = ref<HTMLDetailsElement | null>(null);

function revealAddForm(): void {
  if (sourcesDetails.value !== null) sourcesDetails.value.open = true;
}
</script>

<template>
  <div class="feed-widget" data-widget="feed">
    <p v-if="project === undefined" class="fw-guard" role="alert">
      Le widget feed exige un projet.
    </p>
    <template v-else>
      <!-- En-tête du bloc (FeedWidget.sdd, Scenario « en-tête et vide du bloc ») : le
           titre « Sources » et l'action d'ajout « + » (qui ouvre le formulaire). -->
      <WidgetHeader title="Sources" add-label="Ajouter une source" @add="revealAddForm" />

      <!-- Liste des entrées : squelette, puis liste / état vide / erreur / flux éteints. -->
      <div v-if="entriesState.status === 'loading'" data-test="feed-loading" class="fw-skeleton" aria-hidden="true">
        <div class="fw-skeleton__line" />
        <div class="fw-skeleton__line short" />
        <div class="fw-skeleton__line" />
        <div class="fw-skeleton__line short" />
      </div>
      <div v-else-if="entriesState.status === 'unavailable'" data-test="feed-unavailable" class="fw-state">
        <p role="alert">La veille n'est pas disponible sur ce serveur</p>
      </div>
      <div v-else-if="entriesState.status === 'error'" data-test="feed-error" class="fw-state">
        <p role="alert">{{ entriesState.message }}</p>
        <button type="button" data-test="feed-retry" class="fw-btn" @click="loadEntries">Réessayer</button>
      </div>
      <template v-else>
        <template v-if="entriesState.entries.length > 0">
          <p v-if="actionError" data-test="entry-error" class="fw-error" role="alert">{{ actionError }}</p>
          <ul class="fw-list" data-test="feed-list">
            <li
              v-for="e in entriesState.entries"
              :key="e.id"
              data-test="feed-entry"
              class="fw-entry"
              :class="{ 'fw-entry--unread': !e.read }"
            >
              <p class="fw-entry__title" data-test="feed-title">
                <a
                  v-if="safeLink(e.link) !== null"
                  data-test="feed-link"
                  :href="safeLink(e.link)!"
                  target="_blank"
                  rel="noopener noreferrer"
                  >{{ e.title ?? '—' }}</a
                >
                <span v-else>{{ e.title ?? '—' }}</span>
              </p>
              <p class="fw-entry__meta" data-test="feed-meta">{{ e.source_label }} · {{ relativeDate(e.published_at) }}</p>
              <p v-if="e.summary !== null && e.summary !== ''" class="fw-entry__summary">{{ e.summary }}</p>
              <!-- Dépliage du contenu (`FR-5` inchangée : le contenu est rendu en TEXTE,
                   extrait par DOMParser — Scenario « déplier le contenu d'une entrée »).
                   Une entrée sans résumé ni contenu n'offre pas de dépliage. -->
              <template v-if="hasContent(e)">
                <button
                  type="button"
                  data-test="feed-expand"
                  class="fw-btn"
                  :aria-expanded="expanded.has(e.id)"
                  @click="toggleExpand(e.id)"
                >
                  {{ expanded.has(e.id) ? 'Masquer le contenu' : 'Voir le contenu' }}
                </button>
                <div v-if="expanded.has(e.id)" data-test="feed-content" class="fw-entry__content">
                  {{ contentLines(e.content ?? '').join('\n') }}
                </div>
              </template>
              <button v-if="!e.read" type="button" data-test="mark-read" class="fw-btn" @click="markRead(e)">
                Marquer lu
              </button>
              <!-- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « flux ») : joint
                   l'entrée au chat de l'écran ; absent sans registre `ide-attachments`
                   (tableau sans widget chat). -->
              <button
                v-if="sendToAssistant !== null"
                type="button"
                data-test="feed-send"
                class="fw-btn"
                @click="sendEntryToAssistant(e)"
              >
                Envoyer à l'assistant
              </button>
            </li>
          </ul>
        </template>
        <p v-else-if="sansSource" data-test="feed-empty" class="fw-state-text">Aucune source. Ajoutez le flux Atom des issues ou des releases du dépôt.</p>
        <p v-else data-test="feed-no-entries" class="fw-state-text">Aucune entrée.</p>
      </template>

      <!-- Pied : « Sources (N) » dépliable — liste avec « Retirer » et formulaire
           « Ajouter une source » (URL, libellé, type). Ouvert par le « + » de l'en-tête. -->
      <details ref="sourcesDetails" class="fw-sources" data-test="feed-sources">
        <summary class="fw-sources__toggle">Gérer les sources ({{ sources.length }})</summary>
        <p v-if="sourcesState === 'error'" data-test="feed-sources-error" class="fw-error" role="alert">
          {{ sourcesMessage }}
        </p>
        <ul v-else-if="sources.length > 0" class="fw-source-list">
          <li v-for="s in sources" :key="s.id" data-test="source-row" class="fw-source">
            <span class="fw-source__label">{{ s.label }}</span>
            <span class="fw-source__kind">{{ s.kind }}</span>
            <span class="fw-source__url" data-test="source-url" :title="s.url">{{ urlTrunc(s.url) }}</span>
            <button type="button" data-test="source-remove" class="fw-btn" @click="retireSource(s)">
              Retirer
            </button>
          </li>
        </ul>
        <div class="fw-form">
          <p class="fw-form__title">Ajouter une source</p>
          <input
            v-model="formUrl"
            data-test="source-url-input"
            class="fw-field"
            type="text"
            placeholder="https://…/feed.atom"
            aria-label="URL du flux"
          />
          <input
            v-model="formLabel"
            data-test="source-label"
            class="fw-field"
            type="text"
            placeholder="Libellé court"
            aria-label="Libellé de la source"
          />
          <select v-model="formKind" data-test="source-kind" class="fw-field" aria-label="Type de source">
            <option value="issues">issues</option>
            <option value="releases">releases</option>
            <option value="autre">autre</option>
          </select>
          <button type="button" data-test="source-add" class="fw-btn fw-btn--accent" @click="submitSource">
            Ajouter
          </button>
        </div>
        <p v-if="formError" data-test="feed-form-error" class="fw-error" role="alert">{{ formError }}</p>
      </details>
    </template>
  </div>
</template>

<style scoped>
/* Tokens du thème (theme.css) seulement ; aucune couleur en dur. Usage à 360 px :
   aucune largeur fixe, tout s'enroule ; la liste défile dans le cadre (WidgetFrame). */
.feed-widget {
  min-width: 0;
  overflow-x: hidden;
  color: var(--text);
  font-family: var(--font-sans);
}

.fw-guard,
.fw-state,
.fw-state-text {
  margin: 0;
  color: var(--muted);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.fw-state {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 12px;
}

.fw-state [role='alert'] {
  margin: 0;
  color: var(--err);
}

/* Squelette de chargement : lignes au repos du thème. */
.fw-skeleton {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.fw-skeleton__line {
  height: 14px;
  border-radius: 4px;
  background: var(--surface-2);
}

.fw-skeleton__line.short {
  width: 60%;
}

.fw-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.fw-entry {
  min-width: 0;
  padding: 10px 12px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  overflow-wrap: anywhere;
}

/* Les non lues en gras (Exposes). */
.fw-entry--unread .fw-entry__title {
  font-weight: 700;
}

.fw-entry__title {
  margin: 0;
  font-size: 13px;
}

.fw-entry__title a {
  color: var(--accent-text);
}

.fw-entry__meta {
  margin: 4px 0 0;
  color: var(--muted);
  font-size: 12px;
}

.fw-entry__summary {
  margin: 6px 0 0;
  color: var(--muted);
  font-size: 12px;
}

/* Contenu déplié : TEXTE sur des lignes distinctes (`white-space` pour que les
   sauts de ligne de l'extraction s'affichent ; aucun HTML du flux). */
.fw-entry__content {
  margin: 6px 0 0;
  color: var(--muted);
  font-size: 12px;
  white-space: pre-line;
  overflow-wrap: anywhere;
}

.fw-btn {
  display: inline-flex;
  align-items: center;
  min-height: 28px;
  margin-top: 8px;
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.fw-btn:hover {
  border-color: var(--accent);
}

.fw-btn--accent {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--bg);
}

.fw-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.fw-sources {
  margin-top: 12px;
  border-top: 1px solid var(--border);
  padding-top: 8px;
}

.fw-sources__toggle {
  color: var(--muted);
  font-size: 12px;
  cursor: pointer;
  user-select: none;
}

.fw-source-list {
  list-style: none;
  margin: 8px 0 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.fw-source {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 12px;
}

.fw-source__label {
  font-weight: 600;
  overflow-wrap: anywhere;
}

.fw-source__kind {
  padding: 1px 6px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--surface-2);
  color: var(--muted);
  font-size: 11px;
}

.fw-source__url {
  color: var(--muted);
  overflow-wrap: anywhere;
}

.fw-form {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 12px;
  min-width: 0;
}

.fw-form__title {
  margin: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--muted);
}

.fw-field {
  width: 100%;
  min-width: 0;
  min-height: 30px;
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--surface);
  color: inherit;
  font: inherit;
  font-size: 13px;
}

.fw-error {
  margin: 8px 0 0;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>