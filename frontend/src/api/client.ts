/** Erreur normalisée depuis le corps JSON `{"error": "..."}` renvoyé par toutes les routes app. */
export class ApiError extends Error {
  status: number;
  code: string | undefined;

  constructor(
    status: number,
    code: string | undefined,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
}

export interface OpenOptions {
  /** Verbe HTTP ; `GET` par défaut. */
  method?: string;
  /** Corps sérialisé en JSON (`Content-Type: application/json` posé si défini). */
  body?: unknown;
  /** Annulation de la requête. */
  signal?: AbortSignal;
}

export interface ApiClient {
  get<T>(path: string): Promise<T>;
  post<T>(path: string, body?: unknown): Promise<T>;
  put<T>(path: string, body?: unknown): Promise<T>;
  delete(path: string): Promise<void>;
  /** Requête brute rendant la `Response` telle quelle — y compris non-ok — pour la
   *  lecture en flux (SSE) et les corps d'erreur non JSON. Contrat :
   *  `lymailleClient.sdd` (lecture d'une réponse en flux). Les rejets de `fetch`
   *  (réseau, `AbortError`) se propagent tels quels ; un 401 déclenche le
   *  rafraîchissement de session et le rejeu une fois (`client.sdd`) ; encore 401
   *  après rejeu, ou refresh refusé : la route est gardée et on renvoie vers le
   *  login. */
  open(path: string, init?: OpenOptions): Promise<Response>;
}

/** Crée un client HTTP vers l'app. `baseUrl` vide (défaut) → chemins relatifs `/api/…`,
 *  valides en prod (same-origin, `app` sert le frontend) et en dev (proxy Vite). */
export function createApiClient(baseUrl?: string): ApiClient {
  return {
    async get<T>(path: string): Promise<T> {
      return request<T>('GET', path, undefined, baseUrl);
    },

    async post<T>(path: string, body?: unknown): Promise<T> {
      return request<T>('POST', path, body, baseUrl);
    },

    async put<T>(path: string, body?: unknown): Promise<T> {
      return request<T>('PUT', path, body, baseUrl);
    },

    async delete(path: string): Promise<void> {
      return requestVoid('DELETE', path, undefined, baseUrl);
    },

    async open(path: string, init?: OpenOptions): Promise<Response> {
      const headers: Record<string, string> = {};
      const requestInit: RequestInit = {
        method: init?.method ?? 'GET',
        credentials: 'include',
        headers,
      };
      if (init?.body !== undefined) {
        headers['Content-Type'] = 'application/json';
        requestInit.body = JSON.stringify(init.body);
      }
      if (init?.signal !== undefined) {
        requestInit.signal = init.signal;
      }
      const url = baseUrl ? `${baseUrl}${path}` : path;
      let response = await globalThis.fetch(url, requestInit);
      response = await refreshAndReplay(url, requestInit, response);
      if (response.status === 401) {
        redirectToLogin();
      }
      return response;
    },
  };
}

/** Rafraîchissement de session en vol (`client.sdd`, scenario « un 401 rafraîchit
 *  la session ») : `null` quand aucun `POST /auth/refresh` n'est en vol, sinon la
 *  promesse partagée par tous les appels concurrents en 401. */
let refreshPromise: Promise<boolean> | null = null;

/** Demande un rafraîchissement de session (`POST /auth/refresh`, cookie de session,
 *  sans corps ni `Content-Type`). Un seul vol à la fois : les 401 concurrents
 *  attendent la même promesse. Rend `true` si la session est renouvelée (2xx),
 *  `false` si le refresh est refusé (statut non ok ou erreur réseau). */
function refreshSession(): Promise<boolean> {
  const existing = refreshPromise;
  if (existing !== null) {
    return existing;
  }
  const pending = doRefreshSession().finally(() => {
    refreshPromise = null;
  });
  refreshPromise = pending;
  return pending;
}

async function doRefreshSession(): Promise<boolean> {
  try {
    const response = await globalThis.fetch('/auth/refresh', {
      method: 'POST',
      credentials: 'include',
      headers: {},
    });
    return response.ok;
  } catch {
    return false;
  }
}

/** Sur 401 : demande un rafraîchissement de session et rejoue la requête une seule
 *  fois si le refresh aboutit (`client.sdd`, scenario « un 401 rafraîchit la
 *  session »). Rend la réponse finale — 401 compris : le rejeu qui rend encore 401
 *  comme le refresh refusé relèvent de l'appelant (route gardée, départ vers le
 *  login). Le rejeu n'est jamais re-refreshé. Hors 401, la réponse est rendue
 *  telle quelle — la requête initiale reste attendue directement par l'appelant
 *  (chemin de rejet `fetch` inchangé, tick à tick). */
async function refreshAndReplay(
  url: string,
  init: RequestInit,
  response: Response,
): Promise<Response> {
  if (response.status !== 401) {
    return response;
  }
  const refreshed = await refreshSession();
  if (!refreshed) {
    return response;
  }
  return globalThis.fetch(url, init);
}

async function request<T>(
  method: string,
  path: string,
  body: unknown | undefined,
  baseUrl: string | undefined,
): Promise<T> {
  const hasBody = method === 'POST' || method === 'PUT';
  const headers: Record<string, string> = {};

  if (hasBody && body !== undefined) {
    headers['Content-Type'] = 'application/json';
  }

  const init: RequestInit = {
    method,
    credentials: 'include',
    headers,
  };

  if (hasBody && body !== undefined) {
    init.body = JSON.stringify(body);
  }

  const url = baseUrl ? `${baseUrl}${path}` : path;
  let response: Response;

  try {
    response = await globalThis.fetch(url, init);
    response = await refreshAndReplay(url, init, response);
  } catch {
    const msg = `Network error: ${path}`;
    throw new ApiError(0, undefined, msg);
  }

  if (response.status === 401) {
    redirectToLogin();
  }

  if (!response.ok) {
    const contentType = response.headers.get('content-type') ?? '';
    let error: string;
    let code: string | undefined;

    if (contentType.includes('application/json')) {
      try {
        const json = await response.json();
        error = errorFromJson(json, response.status);
        code = extractCode(error);
      } catch {
        const msg = `HTTP ${response.status}`;
        throw new ApiError(response.status, undefined, msg);
      }
    } else {
      const msg = `HTTP ${response.status}`;
      throw new ApiError(response.status, undefined, msg);
    }
    throw new ApiError(response.status, code, error);
  }

  // Succès à corps vide : 204, ou `content-length: 0` (ex. 202 d'`axum` sans corps) → `undefined`.
  // Un corps non vide mais malformé reste une erreur (JSON invalide ≠ absence de corps).
  if (response.status === 204 || response.headers?.get('content-length') === '0') {
    return undefined as T;
  }
  return (await response.json()) as T;
}

async function requestVoid(
  method: string,
  path: string,
  body: unknown | undefined,
  baseUrl: string | undefined,
): Promise<void> {
  const hasBody = method === 'POST' || method === 'PUT';
  const headers: Record<string, string> = {};

  if (hasBody && body !== undefined) {
    headers['Content-Type'] = 'application/json';
  }

  const init: RequestInit = {
    method,
    credentials: 'include',
    headers,
  };

  if (hasBody && body !== undefined) {
    init.body = JSON.stringify(body);
  }

  const url = baseUrl ? `${baseUrl}${path}` : path;

  try {
    let response = await globalThis.fetch(url, init);
    response = await refreshAndReplay(url, init, response);
    if (response.status === 401) {
      redirectToLogin();
    }
    if (!response.ok) {
      const contentType = response.headers.get('content-type') ?? '';
      let error: string;
      let code: string | undefined;

      if (contentType.includes('application/json')) {
        try {
          const json = await response.json();
          error = errorFromJson(json, response.status);
          code = extractCode(error);
        } catch {
          const msg = `HTTP ${response.status}`;
          throw new ApiError(response.status, undefined, msg);
        }
        throw new ApiError(response.status, code, error);
      }
      const msg = `HTTP ${response.status}`;
      throw new ApiError(response.status, undefined, msg);
    }
    // 204 NO_CONTENT et autres réponses sans corps : ok, void
  } catch (err) {
    if (err instanceof ApiError) {
      throw err;
    }
    const msg = `Network error: ${path}`;
    throw new ApiError(0, undefined, msg);
  }
}

/** Session non renouvelée (`client.sdd`, scenario « un 401 rafraîchit la session » :
 *  le 401 a d'abord tenté `POST /auth/refresh`, refusé ou rejeu encore 401) : on
 *  renvoie vers le flow OIDC (`app` redirige lui-même vers Authentik). Avant de
 *  partir, la route courante est gardée dans `sessionStorage` pour être rétablie au
 *  démarrage après la reconnexion (`client.sdd`, scenario « la reconnexion
 *  ramène où l'on était »). */
function redirectToLogin(): void {
  saveRouteBeforeLogin();
  globalThis.location.href = '/auth/login';
}

/** Clés `sessionStorage` de la route gardée avant login (`client.sdd`, scenario
 *  « la reconnexion ramène où l'on était »). La valeur de route porte le préfixe
 *  `#/` : une valeur absente ou sans ce préfixe est ignorée au démarrage. */
const RETURN_ROUTE_KEY = 'vanyline:return-route';
const RETURN_ROUTE_AT_KEY = 'vanyline:return-route-at';

/** Clé `sessionStorage` de l'instant du rétablissement d'une route après
 *  reconnexion (`client.sdd`, scenario « une route qui rend toujours 401 ne
 *  boucle pas »). */
const RETURN_ROUTE_RESTORED_AT_KEY = 'vanyline:return-route-restored-at';

/** Fenêtre pendant laquelle un 401 sur une page dont la route vient d'être
 *  rétablie ne garde pas la route (`client.sdd`, scenario « une route qui rend
 *  toujours 401 ne boucle pas ») : 1 minute. Passé ce délai, la route est de
 *  nouveau gardée avant le login. */
const RETURN_ROUTE_RESTORED_MAX_AGE_MS = 60 * 1000;

/** Garde la route courante (forme `#/…`, chemin + requête) avec son instant,
 *  pour un rétablissement une fois au démarrage après reconnexion. Un stockage
 *  refusé (navigation privée, quota) n'est pas une erreur : on part quand même
 *  vers le login, sans route gardée (`client.sdd`). Si la route a été rétablie
 *  il y a moins d'une minute (scenario « une route qui rend toujours 401 ne
 *  boucle pas »), elle n'est PAS gardée : au retour après reconnexion, on reste
 *  sur l'accueil plutôt que de reboucler sur la même route. */
function saveRouteBeforeLogin(): void {
  if (restoredRecently()) {
    return;
  }
  try {
    const route = `#${globalThis.location.pathname}${globalThis.location.search}`;
    globalThis.sessionStorage.setItem(RETURN_ROUTE_KEY, route);
    globalThis.sessionStorage.setItem(RETURN_ROUTE_AT_KEY, String(Date.now()));
  } catch {
    // Stockage refusé : scenario « la reconnexion ramène où l'on était » —
    // « un stockage refusé n'est pas une erreur », le départ vers login prime.
  }
}

/** Vrai si une route a été rétablie après reconnexion il y a moins d'une minute
 *  (`client.sdd`, scenario « une route qui rend toujours 401 ne boucle pas »).
 *  Un instant absent, invalide ou illisible (stockage refusé) n'est pas un
 *  rétablissement récent. */
function restoredRecently(): boolean {
  let at: string | null;
  try {
    at = globalThis.sessionStorage.getItem(RETURN_ROUTE_RESTORED_AT_KEY);
  } catch {
    // Stockage refusé : pas de rétablissement récent détectable, on garde la
    // route normalement (« un stockage refusé n'est pas une erreur »).
    return false;
  }
  if (at === null) {
    return false;
  }
  const restoredAt = Number(at);
  if (!Number.isFinite(restoredAt)) {
    return false;
  }
  return Date.now() - restoredAt < RETURN_ROUTE_RESTORED_MAX_AGE_MS;
}

/** Garde l'instant du rétablissement d'une route après reconnexion
 *  (`client.sdd`, scenario « une route qui rend toujours 401 ne boucle pas »).
 *  Un stockage refusé n'est pas une erreur : la route est rétablie quand même,
 *  sans instant gardé. */
function saveRestoredAt(): void {
  try {
    globalThis.sessionStorage.setItem(RETURN_ROUTE_RESTORED_AT_KEY, String(Date.now()));
  } catch {
    // Stockage refusé : scenario « une route qui rend toujours 401 ne boucle
    // pas » — « un stockage refusé n'est pas une erreur ».
  }
}

/** Ancienne durée maximale d'une route gardée (10 minutes, `client.sdd`,
 *  scenario « la reconnexion ramène où l'on était »). */
const RETURN_ROUTE_MAX_AGE_MS = 10 * 60 * 1000;

/** Rétablit au démarrage la route gardée avant le login
 *  (`client.sdd`, scenario « la reconnexion ramène où l'on était ») : après une
 *  reconnexion, l'app recharge à l'accueil ; si une route valide y attend,
 *  `navigate` reçoit son chemin (préfixe `#` retiré) et la valeur est effacée
 *  — le rétablissement n'a lieu qu'une fois. Sont ignorées (sans navigation) :
 *  une valeur absente, une valeur de plus de 10 minutes, une valeur qui ne
 *  commence pas par `#/`, un démarrage ailleurs qu'à l'accueil. Un stockage
 *  refusé n'est jamais une erreur. */
export function restoreSavedRoute(navigate: (path: string) => void): void {
  let route: string | null;
  let at: string | null;
  try {
    route = globalThis.sessionStorage.getItem(RETURN_ROUTE_KEY);
    at = globalThis.sessionStorage.getItem(RETURN_ROUTE_AT_KEY);
  } catch {
    // Stockage refusé : rien à rétablir, rien à signaler.
    return;
  }
  if (route === null) {
    return;
  }
  // Démarrage ailleurs qu'à l'accueil : la route gardée est ignorée (l'entrée
  // reste en place : une reconnexion récente peut encore retrouver l'accueil).
  if (globalThis.location.pathname !== '/') {
    return;
  }
  try {
    globalThis.sessionStorage.removeItem(RETURN_ROUTE_KEY);
    globalThis.sessionStorage.removeItem(RETURN_ROUTE_AT_KEY);
  } catch {
    return;
  }
  const savedAt = at === null ? Number.NaN : Number(at);
  if (!Number.isFinite(savedAt) || Date.now() - savedAt > RETURN_ROUTE_MAX_AGE_MS) {
    return;
  }
  if (!route.startsWith('#/')) {
    return;
  }
  // Instant du rétablissement gardé (`client.sdd`, scenario « une route qui
  // rend toujours 401 ne boucle pas ») : un 401 de cette page dans la minute
  // qui suit ne gardera pas la route avant le login.
  saveRestoredAt();
  navigate(route.slice(1));
}

/** Extrait `VNL-XXX-\d+` d'une chaîne de message, sinon `undefined`. */
function extractCode(error: string): string | undefined {
  const match = error.match(/VNL-[\w-]+-\d+/);
  return match?.[0];
}

/** Message d'erreur d'un corps JSON d'erreur : le champ `error` s'il est une
 *  chaîne non vide, sinon `HTTP <statut>` — le message d'une `ApiError` n'est
 *  jamais vide (`client.sdd`, Must « Erreur sans texte » : un message vide ou
 *  absent donne `HTTP <statut>`). */
function errorFromJson(json: unknown, status: number): string {
  if (json !== null && typeof json === 'object') {
    const message = (json as Record<string, unknown>).error;
    if (typeof message === 'string' && message !== '') {
      return message;
    }
  }
  return `HTTP ${status}`;
}