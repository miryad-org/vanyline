<script setup lang="ts">
// Widget `chat` (ChatWidget.sdd) : la session de chat du contexte de l'écran, par
// `ContextChat` (chat lymaille). Le contexte vient de l'écran — sandbox : `kind`
// `sandbox` et données `{ owner, sandbox }` (GET /api/me via `useSandboxChatData`) ;
// projet : `kind` `project` et `{ project_name }` ; sinon accueil : `kind` `home`.
// `turn-finished` est relié au tableau via le canal `dashboardEventsKey` fourni par
// `DashboardRenderer` ; aucune valeur de `config` n'est interprétée comme du HTML
// ou du code (`CON-1`). Le défilement est interne au widget (`layout.sdd`).
import { computed, inject } from 'vue';
import type { AttachmentsRegistry } from '@vanyline/ui';
import ContextChat from '../../ContextChat.vue';
import type { ContextKind } from '../../../api/contextChatBackend';
import { useSandboxChatData } from '../../../composables/useSandboxChatData';
import { dashboardEventsKey } from '../WidgetFrame.vue';

const props = defineProps<{
  /** Config du widget (`{}` : le contexte vient de l'écran). */
  config?: unknown;
  /** Identifiant du widget (`WidgetFrame`). */
  id?: string;
  /** Identifiant du tableau (`DashboardView.id`). */
  dashboard?: number;
  /** Projet de l'écran (`MountContext.project`). */
  project?: string;
  /** Sandbox de l'écran (`MountContext.sandbox`). */
  sandbox?: string;
}>();

/** Données du chat de la sandbox (Owner + nom K8s) — rechargées quand le nom change ;
 *  inactives (aucune requête) hors contexte sandbox. */
const sandboxChat = useSandboxChatData(computed(() => props.sandbox ?? ''));

/** Kind de ContextChat d'après le contexte de l'écran. */
const kind = computed<ContextKind>(() => {
  if (props.sandbox) return 'sandbox';
  if (props.project) return 'project';
  return 'home';
});

/** Données de contexte de ContextChat : `{ owner, sandbox }` en sandbox (avant
 *  réponse de GET /api/me : objet vide — ContextChat reconstruit son backend au
 *  changement), `{ project_name }` en projet, vide à l'accueil. */
const data = computed<Record<string, unknown>>(() => {
  if (props.sandbox) return sandboxChat.data.value ?? {};
  if (props.project) return { project_name: props.project };
  return {};
});

/** Canal du tableau (fourni par `DashboardRenderer`) ; absent hors tableau — le
 *  relais est alors ignoré. */
const events = inject(dashboardEventsKey, null);

/** Registre des pièces jointes (sendToAssistant.sdd, Handles) : fourni par
 *  `DashboardRenderer` quand le tableau contient un widget `chat` (ou par la
 *  coquille — IdeShell), transmis à `ContextChat` dont la saisie montre les
 *  pièces en attente (`attachments.sdd`). Absent : le chat garde son registre
 *  propre. */
const ideAttachments = inject<AttachmentsRegistry | null>('ide-attachments', null);

/** Relais de la fin de tour au tableau (rafraîchissement des widgets concernés). */
function onTurnFinished(): void {
  events?.emitTurnFinished();
}
</script>

<template>
  <div class="chat-widget" data-widget="chat">
    <ContextChat
      :kind="kind"
      :data="data"
      :attachments="ideAttachments ?? undefined"
      @turn-finished="onTurnFinished"
    />
  </div>
</template>

<style scoped>
/* Colonne flex bornée (DashboardScreen.sdd « Hauteur du chat », layout.sdd « Parent
   d'un chat ») : jamais un bloc — le chat grandirait à la hauteur de son contenu, sa
   saisie sortirait de l'écran. Le défilement est interne au chat. */
.chat-widget {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
  height: 100%;
}
</style>