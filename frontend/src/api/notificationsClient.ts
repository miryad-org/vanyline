// Contrat : ./notifications.sdd (« notificationsClient »). Client des notifications de
// fin de run : les formes sont celles de la crate miryad-core 0.6 (routes
// `/api/v1/notifications` — liste, `items`, `count`, `read-group`, `read-all`, `kinds`,
// `mutes`, `{id}/read`) et de l'app (`GET /api/runs/by-key/{run_key}`,
// `app/src/api/workflows.sdd`). Via `client.ts` : cookie de session, erreurs typées.
import type { ApiClient } from './client';

/** Compteurs de l'inbox (`count`) : `groups` est le `unread_groups` de la crate, renommé
 *  pour la signature du contrat frontend (`Exposes` de `notifications.sdd`). */
export interface NotificationCounts {
  unread: number;
  groups: number;
}

/** Groupe de notifications de même couple (`kind`, `scope`) — forme de la crate. */
export interface NotificationGroup {
  kind: string;
  scope: string;
  count: number;
  unread: number;
  latest_id: number;
  latest_at: string;
  latest_payload: unknown;
}

/** Élément de notification — forme de la crate. `payload` porte les références du fait
 *  (run, workflow, issue) ; sa lecture fine appartient à l'écran (`notifications.sdd`). */
export interface NotificationItem {
  id: number;
  kind: string;
  scope: string;
  payload: unknown;
  created_at: string;
  read_at: string | null;
}

/** Page de résultats — forme de la crate (`PagedResult`). */
export interface PagedResult<T> {
  items: T[];
  page: number;
  per_page: number;
  total_items: number;
  total_pages: number;
}

/** Type notifiable du catalogue (`kinds`) — forme de la crate. */
export interface NotificationKind {
  name: string;
  description: string;
}

/** Coupure d'un utilisateur (`mutes`) — forme de la crate ; `scope: null` = toutes les
 *  portées. */
export interface NotificationMute {
  id: number;
  kind: string;
  scope: string | null;
}

/** Référence d'un run portée par une notification de fin de run
 *  (`GET /api/runs/by-key/{run_key}`) — AUCUN autre champ. */
export interface RunRef {
  project: string;
  run_id: string;
}

/** Réponse des marquages en lot — exactement la clé `marked` de la crate. */
export interface Marked {
  marked: number;
}

/** Facette du client exposée par `createNotificationsClient` (contrat :
 *  `notifications.sdd`, `Exposes`). */
export interface NotificationsClient {
  getCounts(): Promise<NotificationCounts>;
  listGroups(opts?: { includeRead?: boolean }): Promise<PagedResult<NotificationGroup>>;
  listItems(
    opts: { group: { kind: string; scope: string }; includeRead?: boolean },
  ): Promise<PagedResult<NotificationItem>>;
  markRead(id: number): Promise<void>;
  markGroupRead(group: { kind: string; scope: string; latest_id: number }): Promise<Marked>;
  /** `upTo` = plus grande id de notification affichée (`Exposes` de
   *  `notifications.sdd`) : une notification d'id supérieur reste non lue. */
  markAllRead(upTo: number): Promise<Marked>;
  listKinds(): Promise<NotificationKind[]>;
  listMutes(): Promise<NotificationMute[]>;
  addMute(input: { kind: string; scope?: string }): Promise<NotificationMute>;
  removeMute(id: number): Promise<void>;
  resolveRun(runKey: string): Promise<RunRef>;
}

/** Racine des routes de la crate (montées par l'app sous `/api/v1/notifications`). */
const BASE = '/api/v1/notifications';

/** Client des notifications (contrat : `notifications.sdd`, `Exposes`). Aucune logique
 *  métier : les formes sont celles de la crate, le transport celui de `client.ts`. */
export function createNotificationsClient(client: ApiClient): NotificationsClient {
  return {
    async getCounts(): Promise<NotificationCounts> {
      const brute = await client.get<{ unread: number; unread_groups: number }>(`${BASE}/count`);
      return { unread: brute.unread, groups: brute.unread_groups };
    },

    listGroups(opts): Promise<PagedResult<NotificationGroup>> {
      // `include_read` absent vaut `false` côté crate : la query n'est posée que si vrai.
      const qs = opts?.includeRead === true ? '?include_read=true' : '';
      return client.get<PagedResult<NotificationGroup>>(`${BASE}${qs}`);
    },

    listItems(opts): Promise<PagedResult<NotificationItem>> {
      // `kind` et `scope` sont REQUIS côté crate (rejet `400` sinon).
      const params = new URLSearchParams({ kind: opts.group.kind, scope: opts.group.scope });
      if (opts.includeRead === true) params.set('include_read', 'true');
      return client.get<PagedResult<NotificationItem>>(`${BASE}/items?${params}`);
    },

    markRead(id: number): Promise<void> {
      // POST sans corps : pas de Content-Type (contrat `client.sdd`) ; 204 → undefined.
      return client.post<void>(`${BASE}/${id}/read`);
    },

    markGroupRead(group): Promise<Marked> {
      // `up_to` : la plus grande id du groupe — les lignes plus récentes restent non lues.
      return client.post<Marked>(`${BASE}/read-group`, {
        kind: group.kind,
        scope: group.scope,
        up_to: group.latest_id,
      });
    },

    markAllRead(upTo: number): Promise<Marked> {
      // `up_to` : la plus grande id affichée — les notifications plus récentes restent
      // non lues (« tout marquer lu ne touche que le vu », notifications.sdd).
      return client.post<Marked>(`${BASE}/read-all`, { up_to: upTo });
    },

    listKinds(): Promise<NotificationKind[]> {
      return client.get<NotificationKind[]>(`${BASE}/kinds`);
    },

    listMutes(): Promise<NotificationMute[]> {
      return client.get<NotificationMute[]>(`${BASE}/mutes`);
    },

    addMute(input: { kind: string; scope?: string }): Promise<NotificationMute> {
      // `scope` absent = toutes les portées : la clé n'est pas posée.
      const body =
        input.scope === undefined ? { kind: input.kind } : { kind: input.kind, scope: input.scope };
      return client.post<NotificationMute>(`${BASE}/mutes`, body);
    },

    removeMute(id: number): Promise<void> {
      return client.delete(`${BASE}/mutes/${id}`);
    },

    resolveRun(runKey: string): Promise<RunRef> {
      return client.get<RunRef>(`/api/runs/by-key/${encodeURIComponent(runKey)}`);
    },
  };
}