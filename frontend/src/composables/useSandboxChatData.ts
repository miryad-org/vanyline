import { ref, toValue, watch, type Ref } from 'vue';
import { ApiError, createApiClient } from '../api/client';

/** Données de chat d'une sandbox : l'Owner K8s de l'utilisateur et le nom K8s
 *  de la CR de la sandbox. Contrat : `components/panels/Chat.sdd`. Alias (et
 *  non interface) : assignable au `Record<string, unknown>` des données de
 *  contexte de `contextChatBackend`. */
export type SandboxChatData = {
  owner: string;
  sandbox: string;
};

/** Ligne de `GET /api/me` — seuls `k8s_owner_name` est lu ici. */
interface MeResponse {
  k8s_owner_name?: string | null;
}

/** Données réactives du chat d'une sandbox : `data` vaut `{ owner, sandbox }`
 *  une fois `GET /api/me` répondu, `null` avant ; `error` porte un message
 *  lisible si la requête échoue ou si l'utilisateur n'a pas d'Owner. Le nom de
 *  la sandbox peut être une valeur, une référence ou un getter (route) : un
 *  changement relance la requête. Pas de `fetch` direct — le client API du
 *  dossier `../api/`. */
export function useSandboxChatData(
  sandboxName: string | Ref<string> | (() => string),
): { data: Ref<SandboxChatData | null>; error: Ref<string | null> } {
  const data = ref<SandboxChatData | null>(null);
  const error = ref<string | null>(null);
  const api = createApiClient();

  async function load(): Promise<void> {
    const requested = toValue(sandboxName);
    data.value = null;
    error.value = null;
    if (requested === '') return;
    try {
      const me = await api.get<MeResponse>('/api/me');
      // Réponse périmée (le nom a changé entre-temps) : ignorée, la requête
      // en cours la remplacera.
      if (toValue(sandboxName) !== requested) return;
      const owner = me.k8s_owner_name;
      if (typeof owner !== 'string' || owner === '') {
        error.value =
          "L'utilisateur n'a pas d'Owner Kubernetes : le chat de la sandbox est indisponible.";
        return;
      }
      data.value = { owner, sandbox: requested };
    } catch (err) {
      error.value =
        err instanceof ApiError
          ? err.message
          : 'Impossible de récupérer votre compte : le chat de la sandbox est indisponible.';
    }
  }

  watch(() => toValue(sandboxName), () => void load(), { immediate: true });

  return { data, error };
}