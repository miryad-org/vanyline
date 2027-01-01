<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { createApiClient } from '../../api/client';
import {
  createNotificationsClient,
  type FeedEntryDetail,
  type NotificationItem,
} from '../../api/notificationsClient';
import { useNotifications } from '../../composables/notifications';

// Contrat : ./notifications.sdd (« NotificationsScreen »). Écran `/notifications` :
// en-tête « Notifications », bascule « Non lues / Toutes », bouton « Tout marquer lu »,
// liste groupée (libellé, nombre, date relative). Un clic ouvre le run (`resolveRun`
// puis `/p/:project/runs/:run_id`) et marque la notification lue ; un run introuvable
// (supprimé, purgé) dit « Run indisponible » sans erreur et marque quand même lue.
// Les notes de version (Must 0.2.0) : un élément `feeds.entry.created` porte le titre de
// l'entrée (`getFeedEntry(entry_id)`) ; au clic la ligne se déplie sur le résumé ou le
// contenu en TEXTE (balises retirées) avec un lien « Voir la page » (http/https, nouvel
// onglet, rel=noopener) et passe en lue ; entrée illisible : « Entrée indisponible »,
// marquée lue. État vide : « Aucune notification ». Texte brut partout (`Must not` :
// jamais de HTML) ; jetons de `theme.css` seulement, l'échec en `--err`, le succès en
// `--ok` (états) ; la boîte de réception défile en interne, la page ne défile jamais
// (`layout.sdd`) ; chaque ligne est un bouton natif (`Must` clavier).

/** Ligne d'un groupe affiché : en-tête de groupe (libellé, nombre, date relative) plus
 *  ses éléments. */
interface GroupView {
  key: string;
  label: string;
  unread: number;
  at: string;
  outcome: 'failed' | 'succeeded' | null;
  items: NotificationItem[];
}

const router = useRouter();
const client = createNotificationsClient(createApiClient());
/** Le compteur partagé : « Tout marquer lu » le remet à zéro via son interrogation. */
const { refresh } = useNotifications();

const showAll = ref(false);
/** Une charge utile rendue : sans elle, l'état vide n'est pas affirmé (échec de
 *  chargement silencieux — aucune erreur à l'écran, ton des surfaces de notifications). */
const loaded = ref(false);
const groups = ref<GroupView[]>([]);
/** Identifiant de la notification dont le run est introuvable (« Run indisponible »). */
const unavailableId = ref<number | null>(null);
/** Détails des entrées de flux chargés pour les notifications `feeds.entry.created`,
 *  indexés par `entry_id` (notes de version, `Must` 0.2.0). */
const feedEntries = ref<Record<number, FeedEntryDetail>>({});
/** `entry_id` dont le détail est illisible (404, réseau) — « Entrée indisponible ». */
const feedEntryFailed = ref<Record<number, boolean>>({});
/** Identifiant de la notification dont la ligne est dépliée (notes de version). */
const expandedItemId = ref<number | null>(null);
/** Identifiant de la notification dont l'entrée est illisible (« Entrée indisponible »). */
const entryUnavailableItemId = ref<number | null>(null);

const empty = computed(() => loaded.value && groups.value.length === 0);

function nonEmptyString(value: unknown): string | null {
  return typeof value === 'string' && value !== '' ? value : null;
}

/** Issue lisible d'une notification de fin de run (`outcome` de la charge utile :
 *  `succeeded` / `failed` — forme de `miryad-core/events`). */
function outcomeOf(payload: unknown): 'failed' | 'succeeded' | null {
  const record = (payload ?? {}) as Record<string, unknown>;
  const outcome = nonEmptyString(record.outcome);
  return outcome === 'failed' || outcome === 'succeeded' ? outcome : null;
}

/** Projet d'une notification (`Handles` : le projet vient de `payload.context.project`,
 *  miryad-core 0.7.0, issue 148), ou `null` quand la charge utile n'en porte pas une chaîne
 *  lisible — un run antérieur n'a pas de clé `context`, et `context` peut valoir `null`
 *  (`run_finished.rs` de la crate). */
function projectOf(payload: unknown): string | null {
  const record = (payload ?? {}) as Record<string, unknown>;
  const context = record.context;
  if (typeof context !== 'object' || context === null) return null;
  return nonEmptyString((context as Record<string, unknown>).project);
}

/** Libellé d'une notification (`Handles` de notifications.sdd, OI-1 du DSD) : composé
 *  depuis `workflow`, `outcome` et le projet (« Le workflow X du projet Y a échoué /
 *  s'est terminé ») ; sans champ lisible, le résumé de la crate tel quel ; à défaut, le
 *  type — texte brut dans tous les cas. La charge utile de la crate (`run_finished.rs`)
 *  porte `run_key`, `workflow`, `outcome`, `trigger` et, depuis miryad-core 0.7.0 (issue
 *  148), `context` dont `context.project` ; un run antérieur n'a ni `context` ni
 *  `summary`, la composition et les replis tiennent la charge actuelle. */
function composeLabel(payload: unknown, kind: string): string {
  const record = (payload ?? {}) as Record<string, unknown>;
  const workflow = nonEmptyString(record.workflow);
  const project = projectOf(payload);
  const outcome = outcomeOf(payload);
  if (workflow !== null && outcome !== null) {
    const verb = outcome === 'failed' ? 'a échoué' : "s'est terminé";
    return project !== null
      ? `Le workflow ${workflow} du projet ${project} ${verb}`
      : `Le workflow ${workflow} ${verb}`;
  }
  const summary = nonEmptyString(record.summary);
  return summary ?? kind;
}

/** `run_key` d'une notification de fin de run, ou `null` si la charge utile n'en porte
 *  pas une chaîne lisible. */
function runKeyOf(payload: unknown): string | null {
  const record = (payload ?? {}) as Record<string, unknown>;
  return nonEmptyString(record.run_key);
}

/** Vrai pour une notification de nouvelle entrée de flux (`feeds.entry.created` — notes
 *  de version, `Must` 0.2.0 ; charge utile `{feed_id, entry_id}` de miryad-core
 *  `feeds/poll.rs`). */
function isFeedEntry(item: NotificationItem): boolean {
  return item.kind === 'feeds.entry.created';
}

/** `entry_id` d'une notification `feeds.entry.created`, ou `null` si la charge utile n'en
 *  porte pas un entier lisible. */
function entryIdOf(payload: unknown): number | null {
  const record = (payload ?? {}) as Record<string, unknown>;
  const entryId = record.entry_id;
  return typeof entryId === 'number' && Number.isSafeInteger(entryId) ? entryId : null;
}

/** Retire les balises d'un texte de flux : les notes se rendent en TEXTE (`Must not` :
 *  jamais de HTML interprété). */
function stripTags(text: string): string {
  return text.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim();
}

/** Lien « Voir la page » d'une entrée : `http` ou `https` seulement (`Must` 0.2.0) ;
 *  toute autre adresse (ou une adresse invalide) rend `null` — aucun lien rendu. */
function safeLink(link: string | null): string | null {
  if (link === null) return null;
  try {
    const url = new URL(link);
    return url.protocol === 'http:' || url.protocol === 'https:' ? link : null;
  } catch {
    return null;
  }
}

/** Libellé d'une ligne : le titre de l'entrée pour une notification `feeds.entry.created`
 *  (notes de version, `Must` 0.2.0), sinon la composition run (`composeLabel`). Une entrée
 *  pas encore chargée (ou illisible) retombe sur la composition générique. */
function labelOf(item: NotificationItem): string {
  if (isFeedEntry(item)) {
    const entryId = entryIdOf(item.payload);
    const entry = entryId !== null ? feedEntries.value[entryId] : undefined;
    const title = entry !== undefined ? nonEmptyString(entry.title) : null;
    if (title !== null) return title;
  }
  return composeLabel(item.payload, item.kind);
}

/** Contenu déplié d'une ligne `feeds.entry.created` (notes de version) : le résumé ou le
 *  contenu en TEXTE (balises retirées) plus le lien « Voir la page » (`http`/`https`
 *  seulement) ; `null` quand la ligne n'est pas dépliée ou que l'entrée est introuvable. */
function feedDetailOf(item: NotificationItem): { text: string; link: string | null } | null {
  if (!isFeedEntry(item) || expandedItemId.value !== item.id) return null;
  const entryId = entryIdOf(item.payload);
  const entry = entryId !== null ? feedEntries.value[entryId] : undefined;
  if (entry === undefined) return null;
  const raw = nonEmptyString(entry.summary) ?? nonEmptyString(entry.content) ?? '';
  return { text: stripTags(raw), link: safeLink(entry.link) };
}

/** Charge le détail d'une entrée de flux (`GET /api/v1/feeds/entries/{id}`) ; un échec
 *  (404, réseau) marque l'entrée illisible — « Entrée indisponible » au clic, jamais
 *  d'erreur à l'écran. */
async function loadFeedEntry(entryId: number): Promise<void> {
  try {
    feedEntries.value[entryId] = await client.getFeedEntry(entryId);
  } catch {
    feedEntryFailed.value[entryId] = true;
  }
}

/** Date relative (`Exposes` : « date relative ») ; une date illisible rend la chaîne
 *  telle quelle — texte brut, jamais d'invention. */
function relativeDate(iso: string): string {
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) return iso;
  const delta = Date.now() - ms;
  if (delta < 60_000) return "à l'instant";
  const minutes = Math.floor(delta / 60_000);
  if (minutes < 60) return `il y a ${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `il y a ${hours} h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `il y a ${days} j`;
  return new Date(ms).toLocaleDateString('fr-FR');
}

/** Charge la liste groupée : les groupes (`listGroups`), puis les éléments de chacun
 *  (`listItems`). Un échec ne remonte aucune erreur : la liste précédente tient et
 *  l'état vide n'est pas affirmé. */
async function load(): Promise<void> {
  try {
    const page = await client.listGroups({ includeRead: showAll.value });
    const views = await Promise.all(
      page.items.map(async (group) => {
        const items = await client.listItems({
          group: { kind: group.kind, scope: group.scope },
          includeRead: showAll.value,
        });
        return {
          key: `${group.kind}|${group.scope}`,
          label: composeLabel(group.latest_payload, group.kind),
          unread: group.unread,
          at: group.latest_at,
          outcome: outcomeOf(group.latest_payload),
          items: items.items,
        };
      }),
    );
    groups.value = views;
    loaded.value = true;
    // Notes de version (Must 0.2.0) : le titre de chaque entrée `feeds.entry.created` est
    // lu au chargement de la liste (`GET /api/v1/feeds/entries/{id}`) ; un échec marque
    // l'entrée illisible (« Entrée indisponible » au clic), jamais d'erreur à l'écran.
    for (const view of views) {
      for (const item of view.items) {
        if (!isFeedEntry(item)) continue;
        const entryId = entryIdOf(item.payload);
        if (entryId === null) continue;
        if (feedEntries.value[entryId] !== undefined || feedEntryFailed.value[entryId] === true) continue;
        void loadFeedEntry(entryId);
      }
    }
  } catch {
    // Échec silencieux (ton des surfaces de notifications) : rien à l'écran.
  }
}

/** Bascule « Non lues / Toutes » : recharge la liste avec ou sans les lu (`includeRead`). */
async function setShowAll(value: boolean): Promise<void> {
  if (showAll.value === value) return;
  showAll.value = value;
  await load();
}

/** Marquage lu sans jamais bloquer le clic : un échec de marquage ne change rien à
 *  l'ouverture du run ni au message « Run indisponible ». */
async function markReadQuietly(id: number): Promise<void> {
  try {
    await client.markRead(id);
  } catch {
    // Silencieux : le contrat du clic (ouvrir, avertir) tient sans le marquage.
  }
}

/** Ouvre le run d'une notification (`Scenario: ouvrir un run`) : `resolveRun(run_key)`,
 *  navigation `/p/:project/runs/:run_id`, notification marquée lue. Un run introuvable
 *  (`Scenario: run indisponible`) — 404 comme toute résolution impossible — dit
 *  « Run indisponible » sans erreur, marque quand même lue et ne navigue pas. Une
 *  notification `feeds.entry.created` (notes de version, `Must` 0.2.0) se déplie au
 *  lieu de naviguer : voir `toggleFeedEntry`. */
async function open(item: NotificationItem): Promise<void> {
  unavailableId.value = null;
  if (isFeedEntry(item)) {
    await toggleFeedEntry(item);
    return;
  }
  const runKey = runKeyOf(item.payload);
  if (runKey !== null) {
    try {
      const runRef = await client.resolveRun(runKey);
      await markReadQuietly(item.id);
      await router.push(
        `/p/${encodeURIComponent(runRef.project)}/runs/${encodeURIComponent(runRef.run_id)}`,
      );
      return;
    } catch {
      // Run introuvable (supprimé, purgé) ou résolution impossible : repli ci-dessous.
    }
  }
  unavailableId.value = item.id;
  await markReadQuietly(item.id);
}

/** Clic sur une notification `feeds.entry.created` (notes de version, `Must` 0.2.0) : la
 *  ligne se déplie (puis se replie) sur le résumé ou le contenu en TEXTE avec le lien
 *  « Voir la page », et passe en lue. Entrée illisible (`Scenario: entrée disparue`) :
 *  « Entrée indisponible », marquée lue, aucune navigation. */
async function toggleFeedEntry(item: NotificationItem): Promise<void> {
  entryUnavailableItemId.value = null;
  const entryId = entryIdOf(item.payload);
  if (entryId === null) {
    entryUnavailableItemId.value = item.id;
    await markReadQuietly(item.id);
    return;
  }
  // Préchargement en vol ou absent : on attend la lecture avant de décider.
  if (feedEntries.value[entryId] === undefined && feedEntryFailed.value[entryId] !== true) {
    await loadFeedEntry(entryId);
  }
  if (feedEntries.value[entryId] === undefined) {
    entryUnavailableItemId.value = item.id;
    expandedItemId.value = null;
    await markReadQuietly(item.id);
    return;
  }
  expandedItemId.value = expandedItemId.value === item.id ? null : item.id;
  await markReadQuietly(item.id);
}

/** « Tout marquer lu » (`Scenario: tout marquer lu` puis `… ne touche que le vu`) : la
 *  borne est la plus grande id des notifications chargées/affichées — une notification
 *  d'id supérieur (arrivée après l'affichage) reste non lue ; liste vide, rien à toucher
 *  (borne 0). Puis le compteur partagé repasse à zéro (interrogation du store) et la
 *  liste se recharge. */
async function markAll(): Promise<void> {
  const upTo = groups.value.reduce(
    (max, group) => group.items.reduce((inner, item) => Math.max(inner, item.id), max),
    0,
  );
  try {
    await client.markAllRead(upTo);
  } catch {
    return; // Échec silencieux : la liste tient.
  }
  await refresh();
  await load();
}

onMounted(() => {
  void load();
});
</script>

<template>
  <section class="notifications-screen" aria-label="Notifications">
    <header class="notifications-head">
      <h1 class="notifications-title">Notifications</h1>
      <div class="notifications-toggle" role="group" aria-label="Filtre des notifications">
        <button
          type="button"
          class="notif-toggle notif-toggle-unread"
          :aria-pressed="!showAll"
          @click="setShowAll(false)"
        >
          Non lues
        </button>
        <button
          type="button"
          class="notif-toggle notif-toggle-all"
          :aria-pressed="showAll"
          @click="setShowAll(true)"
        >
          Toutes
        </button>
      </div>
      <button type="button" class="notif-mark-all" @click="markAll">Tout marquer lu</button>
    </header>

    <div class="notifications-list">
      <p v-if="empty" class="notifications-empty">Aucune notification</p>
      <div v-for="group in groups" :key="group.key" class="notif-group">
        <div class="notif-group__head">
          <span
            v-if="group.outcome !== null"
            class="notif-dot"
            :class="group.outcome === 'failed' ? 'notif-dot--err' : 'notif-dot--ok'"
            aria-hidden="true"
          />
          <span class="notif-group__label">{{ group.label }}</span>
          <span class="notif-group__count">{{ group.unread }}</span>
          <span class="notif-group__date">{{ relativeDate(group.at) }}</span>
        </div>
        <div v-for="item in group.items" :key="item.id" class="notif-entry">
          <button type="button" class="notif-item" @click="open(item)">
            <span
              v-if="outcomeOf(item.payload) !== null"
              class="notif-dot"
              :class="outcomeOf(item.payload) === 'failed' ? 'notif-dot--err' : 'notif-dot--ok'"
              aria-hidden="true"
            />
            <span class="notif-item__label">{{ labelOf(item) }}</span>
            <span class="notif-item__date">{{ relativeDate(item.created_at) }}</span>
            <span v-if="unavailableId === item.id" class="notif-item__unavailable">
              Run indisponible
            </span>
            <span v-if="entryUnavailableItemId === item.id" class="notif-item__unavailable">
              Entrée indisponible
            </span>
          </button>
          <!-- Notes de version (Must 0.2.0) : dépliage en TEXTE brut — les balises du
               flux sont retirées (`stripTags`), jamais de HTML interprété ; le lien
               « Voir la page » ne rend que http/https, nouvel onglet, rel=noopener. -->
          <div v-if="feedDetailOf(item) !== null" class="notif-entry-detail">
            <p class="notif-entry-detail__text">{{ feedDetailOf(item)?.text }}</p>
            <a
              v-if="feedDetailOf(item)?.link !== null"
              class="notif-entry-detail__link"
              :href="feedDetailOf(item)?.link ?? ''"
              target="_blank"
              rel="noopener"
            >
              Voir la page
            </a>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
/* Jetons de theme.css seulement (`notifications.sdd`, `Must`) : aucune couleur en dur ;
   `--err` (échec) et `--ok` (succès) sont des états, pas de la décoration. Défilement
   (`layout.sdd`) : la coquille de l'écran ne défile jamais, la boîte de réception défile
   en interne ; à 360 px, les libellés cassent (aucun défilement horizontal). */
.notifications-screen {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg);
  color: var(--text);
}
.notifications-head {
  flex: none;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 8px 16px;
  border-bottom: 1px solid var(--border);
}
.notifications-title {
  flex: none;
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}
.notifications-toggle {
  display: inline-flex;
  gap: 4px;
}
.notif-toggle,
.notif-mark-all {
  min-height: var(--ctl-h);
  padding: 0 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}
.notif-toggle[aria-pressed='true'] {
  background: var(--accent-bg);
  color: var(--accent-text);
  border-color: var(--accent);
}
.notif-mark-all {
  margin-left: auto;
}
.notifications-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
}
.notifications-empty {
  margin: 0;
  padding: 16px;
  color: var(--muted);
}
.notif-group__head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 8px 16px;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
}
.notif-group__label {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
  font-size: 13px;
  font-weight: 600;
}
.notif-group__count,
.notif-group__date {
  flex: none;
  color: var(--muted);
  font-size: 12px;
}
.notif-item {
  display: flex;
  align-items: baseline;
  gap: 8px;
  width: 100%;
  min-width: 0;
  padding: 8px 16px;
  border: 0;
  border-bottom: 1px solid var(--border);
  background: none;
  color: var(--text);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}
.notif-item:hover {
  background: var(--surface);
}
.notif-item__label {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}
.notif-item__date {
  flex: none;
  color: var(--muted);
  font-size: 12px;
}
.notif-item__unavailable {
  flex: none;
  color: var(--muted);
  font-size: 12px;
}
/* Notes de version (Must 0.2.0) : dépliage en texte brut ; jetons de theme.css
   seulement, aucun défilement horizontal à 360 px (les mots cassent). */
.notif-entry-detail {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 8px 16px 12px 32px;
  border-bottom: 1px solid var(--border);
  background: var(--surface);
}
.notif-entry-detail__text {
  margin: 0;
  min-width: 0;
  overflow-wrap: anywhere;
  font-size: 13px;
}
.notif-entry-detail__link {
  align-self: flex-start;
  color: var(--accent);
  font-size: 13px;
}
.notif-dot {
  flex: none;
  align-self: center;
  width: 8px;
  height: 8px;
  border-radius: 999px;
}
.notif-dot--err {
  background: var(--err);
}
.notif-dot--ok {
  background: var(--ok);
}
</style>