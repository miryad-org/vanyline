import { createApiClient, type ApiClient } from './client';

/** Contrat : `UsageWidget.sdd` `Owns` — les deux relais de l'app qui lisent Prometheus
 *  (`app/src/api/usage.sdd` §Exposes) : `GET /api/sandboxes/{name}/usage?range=…` et
 *  `GET /api/projects/{name}/usage`. Le navigateur ne compose AUCUNE requête PromQL
 *  (UsageWidget.sdd, Must not) : il demande une plage, l'app construit les sélecteurs.
 *  Le JSON rendu est celui de `app/src/api/usage.rs` : `{ enabled, cpu, memory }` pour
 *  une sandbox, `{ enabled, project, home }` pour un projet, `{"enabled": false}` quand
 *  Prometheus n'est pas configuré. */

/** Plage demandée à l'app — restreinte côté serveur à ces trois valeurs. */
export type UsageRange = '1h' | '24h' | '7d';

/** Espace d'un volume : octets utilisés (`null` : aucune série, jamais 0), capacité
 *  demandée (`null` : illisible ou absente), source, date de mesure et measurement
 *  partielle (`app/src/api/usage.sdd` §Returns). */
export interface UsageVolume {
  /** Octets utilisés, `null` quand aucune série n'existe. */
  used_bytes: number | null;
  /** Capacité du volume en octets, `null` quand elle est inconnue. */
  capacity_bytes: number | null;
  /** Source des valeurs : kubelet, sandbox, ou inconnue. */
  source: 'kubelet' | 'sandbox' | null;
  /** Date de mesure (rfc3339) quand la valeur vient d'un rebours, `null` sinon. */
  measured_at: string | null;
  /** Vrai quand une sandbox du projet n'a pas de série. */
  partial: boolean;
}

/** Série de points `[t (secondes epoch), valeur]`. */
export type UsagePoints = Array<[number, number]>;

/** Consommation d'une sandbox : désactivée, ou deux séries de points. */
export type SandboxUsage =
  | { enabled: false }
  | { enabled: true; cpu: UsagePoints; memory: UsagePoints };

/** Espace d'un projet : désactivé, ou les volumes du projet et du home. */
export type ProjectUsage =
  | { enabled: false }
  | { enabled: true; project: UsageVolume; home: UsageVolume };

/** Consommation d'une sandbox sur une plage
 *  (`GET /api/sandboxes/{name}/usage?range=…`). */
export async function getSandboxUsage(
  sandbox: string,
  range: UsageRange,
  client: ApiClient = createApiClient(),
): Promise<SandboxUsage> {
  return client.get<SandboxUsage>(
    `/api/sandboxes/${encodeURIComponent(sandbox)}/usage?range=${range}`,
  );
}

/** Espace du projet et de son home (`GET /api/projects/{name}/usage`). */
export async function getProjectUsage(
  project: string,
  client: ApiClient = createApiClient(),
): Promise<ProjectUsage> {
  return client.get<ProjectUsage>(`/api/projects/${encodeURIComponent(project)}/usage`);
}