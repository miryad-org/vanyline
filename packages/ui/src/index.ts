export { default as ConfigShell } from './config/ConfigShell.vue';
export { default as ChatWindow } from './chat/ChatWindow.vue';
export { default as ChatSession, chatHeaderTarget } from './chat/ChatSession.vue';
// Clé d'injection du chargeur de sous-conversation de la carte de sous-agent
// (`chatRender.sdd`, Scenario « carte de sous-agent », tâche 0.2.0) : l'hôte
// fournit `(session) => Promise<UIMessage[]>` — l'UI ne connaît aucune URL.
export { subSessionLoaderKey } from './chat/ChatSubagentCard.vue';
export { closeSubagentCards, historyToAssistantParts, sessionEventsToUIStream } from './chat/sessionEventsToUIStream';
export type {
  HostEventNotice,
  SessionEventsToUIStreamOptions,
  SessionStreamItem,
} from './chat/sessionEventsToUIStream';
export { lymailleTransport } from './chat/lymailleTransport';
export type { LymailleChatPort, LymailleTransportOptions } from './chat/lymailleTransport';
// Pièces jointes du chat (`attachments.sdd`, tâche `pièces jointes`) : le
// registre par chat que l'hôte peut passer à `ChatSession`, et la pièce.
// `AttachmentsRegistry` : type du registre transmis par l'hôte (ide.sdd,
// Scenario « envoyer la sélection à l'assistant » — chaîne Chat → ContextChat
// → ChatWindow → ChatSession).
export { createAttachments } from './chat/attachments';
export type { Attachment, AttachmentsRegistry } from './chat/attachments';
export * from './ports';
// Couche données de la configuration (lot A) : les anciens ports/écrans sont retirés (lot C).
export { RESOURCE_REPO_KEY, provideResourceRepo, useResourceRepo } from './config/resourceRepo';
export type {
  ResourceName,
  ListQuery,
  ConfigPatch,
  ResourceRepo,
  AgentModel,
  ProfileModel,
  ProviderModel,
  McpServerModel,
  ToolsetModel,
  ContextTypeModel,
  CatalogContextModel,
  ContextModel,
  AppSetting,
} from './config/resourceRepo';
export { buildPatch, buildCreateBody, emptyValueOf } from './config/config-forms';
export type { EmptyKind, FieldSchema, FieldSchemaMap } from './config/config-forms';
export { RESOURCES, GROUPS, visibleGroups, pairOf } from './config/resources';
export type { ResourceEntry, ConfigGroup, ConfigGroupId } from './config/resources';
// Formulaires de configuration (lot B) : les anciens écrans sont retirés (lot C).
export { default as AgentForm } from './config/forms/AgentForm.vue';
export { default as ContextForm } from './config/forms/ContextForm.vue';
export { default as ContextTypeForm } from './config/forms/ContextTypeForm.vue';
export { default as McpServerForm } from './config/forms/McpServerForm.vue';
export { default as ProfileForm } from './config/forms/ProfileForm.vue';
export { default as ProviderForm } from './config/forms/ProviderForm.vue';
export { default as ToolsetForm } from './config/forms/ToolsetForm.vue';
