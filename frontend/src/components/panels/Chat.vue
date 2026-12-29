<script setup lang="ts">
import { inject } from 'vue';
import ContextChat from '../ContextChat.vue';
import { useIdeSession } from '../../composables/useIdeSession';
import { useSandboxChatData } from '../../composables/useSandboxChatData';
import type { AttachmentsRegistry } from '@vanyline/ui';

// La sandbox de l'IDE est fournie par `IdeShell.vue` via provide/inject (même
// pattern qu'Explorer.vue). Le panneau est le chat du contexte sandbox
// (`../ContextChat.sdd`), lié à la session active de l'IDE : l'entrée de menu
// « nouvelle session d'agent » crée la session et fait apparaître ce panneau.
const sandboxName = inject<string>('sandbox-name', '');
const { data, error } = useSandboxChatData(sandboxName);
const { activeConversationId } = useIdeSession();

// Registre des pièces jointes de l'IDE (ide.sdd, Scenario « envoyer la
// sélection à l'assistant ») : fourni par IdeShell, transmis à `ContextChat`
// (chaîne ContextChat → ChatWindow → ChatSession, où la saisie le montre).
// Absent hors IdeShell (tests) : le chat garde son registre propre.
const ideAttachments = inject<AttachmentsRegistry | null>('ide-attachments', null);
</script>

<template>
  <!-- Tant que les données ne sont pas là, le chat n'est pas monté ; l'erreur
       s'affiche s'il y en a une (`panels/Chat.sdd`). -->
  <ContextChat
    v-if="data"
    kind="sandbox"
    :data="data"
    :attachments="ideAttachments ?? undefined"
    v-model:session="activeConversationId"
  />
  <div v-else-if="error" class="chat-panel-error" role="alert">
    {{ error }}
  </div>
</template>

<style scoped>
.chat-panel-error {
  padding: 12px 16px;
  font-size: 13px;
}
</style>