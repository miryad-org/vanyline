import type { ApiClient } from './client';
import type { RunResponse } from '@vanyline/protocol';

/** Contrat : `widgetsClient.sdd` (partie client de `ScriptedWidget.sdd`, lot B pour le
 *  composant) — exécution d'un widget scripté côté serveur (`POST
 *  /api/v1/dashboards/widgets/run`, miryad-core `src/dashboards/routes.rs`). Le script vit
 *  dans la définition stockée de l'utilisateur : il n'est JAMAIS lu, envoyé ni connu d'ici.
 *  Annulation par `AbortSignal` : le serveur annule l'exécution à l'abandon du dernier
 *  demandeur, aucun résultat partiel n'apparaît. */

/** Requête d'exécution (`RunRequest` du serveur) : le script n'y figure jamais. */
export interface RunWidgetRequest {
  /** Identifiant de ligne du tableau (celui que la résolution rend en `id`). */
  dashboard: number;
  /** Identifiant du widget dans ce tableau. */
  widget: string;
  /** Relance malgré un résultat encore valide (« Actualiser »). */
  refresh?: boolean;
  /** Nom K8s de la sandbox affichée — exigé pour un tableau d'écran `sandbox`. */
  sandbox?: string;
}

/** Erreur d'exécution d'un widget : statut HTTP, code `MRD-…` du corps (ou `undefined`),
 *  message verbatim du serveur. Les échecs de script et les sorties hors contrat sont des
 *  `RunResponse` de statut 200, jamais des erreurs. */
export class WidgetRunError extends Error {
  status: number;
  code: string | undefined;

  constructor(status: number, code: string | undefined, message: string) {
    super(message);
    this.name = 'WidgetRunError';
    this.status = status;
    this.code = code;
  }
}

/** Code `VNL-…`/`MRD-…` porté par un corps d'erreur texte. */
const ERROR_CODE = /\b(?:MRD|VNL)(?:-[A-Z0-9]+)*-\d+\b/;

/** Code du domaine (`MRD-DASHBOARDS-NNN`) : il prime sur le code d'enveloppe REST
 *  (`MRD-REST-NNN`) que miryad-core ajoute devant (`MRD-REST-005: invalid input:
 *  MRD-DASHBOARDS-031: …`). */
const DOMAIN_CODE = /\bMRD-DASHBOARDS-\d+\b/;

/** Exécute un widget scripté pour l'appelant authentifié et rend la réponse du serveur
 *  (`ready` | `failed`). Les rejets de `fetch` (réseau, `AbortError`) se propagent tels
 *  quels ; un 404 `MRD-REST-001` (« tableau absent ou d'autrui ») ou un 422 portant un
 *  `MRD-DASHBOARDS-NNN` (contexte refusé `031`, contexte absent `025`) devient une
 *  `WidgetRunError`. */
export async function runWidget(
  client: ApiClient,
  request: RunWidgetRequest,
  signal?: AbortSignal,
): Promise<RunResponse> {
  // Corps strictement limité au contrat : aucun autre champ (le script compris) ne part.
  const body: RunWidgetRequest = { dashboard: request.dashboard, widget: request.widget };
  if (request.refresh === true) body.refresh = true;
  if (request.sandbox !== undefined) body.sandbox = request.sandbox;

  const response = await client.open('/api/v1/dashboards/widgets/run', { method: 'POST', body, signal });
  if (!response.ok) {
    const text = await response.text().catch(() => '');
    let message = text;
    let code: string | undefined;
    try {
      const parsed: unknown = JSON.parse(text);
      if (parsed !== null && typeof parsed === 'object') {
        const obj = parsed as Record<string, unknown>;
        if (typeof obj.error === 'string') message = obj.error;
        else if (typeof obj.message === 'string') message = obj.message;
      }
    } catch {
      // Corps non JSON (le cas des rejets de miryad-core) : message verbatim.
    }
    code = message.match(DOMAIN_CODE)?.[0] ?? message.match(ERROR_CODE)?.[0];
    throw new WidgetRunError(response.status, code, message);
  }
  return (await response.json()) as RunResponse;
}