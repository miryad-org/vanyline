import { createApiClient } from './client';
import type { ApiClient } from './client';

/** Contrat : `FeedWidget.sdd` `Exposes` — les cinq fonctions du client feeds d'un projet
 *  (`app/src/api/feeds.sdd`) : sources (liste, ajout, retrait) et entrées (liste, état lu).
 *  Le navigateur n'interroge JAMAIS une URL de flux directement : tout passe par l'app,
 *  qui résout l'Owner du projet et filtre les entrées aux sources DU projet
 *  (`FeedWidget.sdd`, `Must not` : aucune entrée d'un autre projet). */

/** Une source de veille du projet (`GET /api/projects/{p}/feeds` — `app/src/api/feeds.sdd`). */
export interface FeedSource {
  id: number;
  url: string;
  label: string;
  kind: string;
  created_at: string;
}

/** Corps d'ajout d'une source (`POST /api/projects/{p}/feeds` — corps inconnus refusés
 *  côté serveur, `deny_unknown_fields`). */
export interface NewFeedSource {
  url: string;
  label: string;
  kind: string;
}

/** Une entrée d'une source du projet (`GET /api/projects/{p}/feeds/entries`) : titre et
 *  résumé rendus TELS QUELS (texte — le widget les affiche en texte, jamais en HTML,
 *  `dsd/app/feeds.md#FR-5`) ; `content` est le corps du billet, extrait en TEXTE par
 *  dépliage (`FeedWidget.sdd`, Scenario « déplier le contenu d'une entrée »). */
export interface FeedEntry {
  id: number;
  source_id: number;
  source_label: string;
  title: string | null;
  link: string | null;
  published_at: string | null;
  summary: string | null;
  content: string | null;
  read: boolean;
}

/** Paramètres de la liste des entrées (`GET /api/projects/{p}/feeds/entries` — `unread`
 *  défaut faux, `limit` défaut 30 côté serveur, ≤ 100). */
export interface EntriesQuery {
  unread?: boolean;
  limit?: number;
}

/** Les sources du projet (`GET /api/projects/{p}/feeds`). 404
 *  (`VNL-APP-FDS-011`) projet introuvable ou d'autrui. */
export async function listSources(
  project: string,
  client: ApiClient = createApiClient(),
): Promise<FeedSource[]> {
  return client.get<FeedSource[]>(`/api/projects/${encodeURIComponent(project)}/feeds`);
}

/** Déclare une source du projet (`POST /api/projects/{p}/feeds`, 201 — abonnement de
 *  l'Owner au flux). 422 (`VNL-APP-FDS-012`) adresse refusée par la garde réseau ou
 *  plafond atteint ; 409 (`VNL-APP-FDS-013`) doublon ; 503 (`VNL-APP-FDS-014`) flux
 *  éteints. Le message du refus est la cause lisible du serveur. */
export async function addSource(
  project: string,
  body: NewFeedSource,
  client: ApiClient = createApiClient(),
): Promise<FeedSource> {
  return client.post<FeedSource>(`/api/projects/${encodeURIComponent(project)}/feeds`, body);
}

/** Retire une source du projet (`DELETE /api/projects/{p}/feeds/{id}`, 204). 422 si le
 *  désabonnement de la crate est refusé. */
export async function removeSource(
  project: string,
  id: number,
  client: ApiClient = createApiClient(),
): Promise<void> {
  await client.delete(`/api/projects/${encodeURIComponent(project)}/feeds/${id}`);
}

/** Les entrées des sources du projet (`GET /api/projects/{p}/feeds/entries`), de la plus
 *  récente à la plus ancienne. 503 (`VNL-APP-FDS-014`) flux éteints (moteur absent). */
export async function listEntries(
  project: string,
  query: EntriesQuery = {},
  client: ApiClient = createApiClient(),
): Promise<FeedEntry[]> {
  const params = new URLSearchParams();
  if (query.unread !== undefined) params.set('unread', query.unread ? 'true' : 'false');
  if (query.limit !== undefined) params.set('limit', String(query.limit));
  const qs = params.toString();
  return client.get<FeedEntry[]>(
    `/api/projects/${encodeURIComponent(project)}/feeds/entries${qs === '' ? '' : `?${qs}`}`,
  );
}

/** Pose l'état lu d'une entrée (`PUT /api/projects/{p}/feeds/entries/{entry}/state`,
 *  204). 404 (`VNL-APP-FDS-011`) entrée hors du projet. */
export async function setEntryState(
  project: string,
  entryId: number,
  read: boolean,
  client: ApiClient = createApiClient(),
): Promise<void> {
  await client.put<void>(
    `/api/projects/${encodeURIComponent(project)}/feeds/entries/${entryId}/state`,
    { read },
  );
}