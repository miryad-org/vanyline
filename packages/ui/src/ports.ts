import type { UIMessage } from 'ai';

/** Ports de chat de `@vanyline/ui` (contrat : `chat.sdd`). Les ports de configuration
 *  (`ConfigRepo` et le domaine `config-domain`) ont été retirés au lot C : la
 *  configuration passe par `resourceRepo.ts` (`ResourceRepo`). */

export interface ChatConversation {
  id: string;
  title: string | null;
  createdAt: string;
}

export interface ChatMessageRecord {
  id: string;
  role: 'user' | 'assistant';
  content: string;
  /** Parties d'un message d'assistant rejoué depuis l'historique
   *  (`data-script`, `data-notice`, `data-tool_call_summary`, texte) : la
   *  reprise s'affiche par ces parties, au même rendu que le direct
   *  (`chat.sdd`, Reprise). Les messages `user` n'en portent pas. */
  parts?: UIMessage['parts'];
}

export interface ChatBackend {
  /** Conversations du sélecteur, plus récentes d'abord. */
  listConversations(): Promise<ChatConversation[]>;
  /** Historique persisté d'une conversation, ordre chronologique. Vide pour une neuve. */
  loadMessages(conversationId: string): Promise<ChatMessageRecord[]>;
  /** Crée une conversation, renvoie son id. L'impl porte son propre contexte
   *  (web = contexte sandbox + résolution du 1ᵉʳ agent ; CLI (F4) = agent du YAML).
   *  Aucun paramètre côté port — la politique de contexte ne remonte jamais
   *  dans les composants. */
  createConversation(): Promise<string>;
}

export type { ChatTransport, UIMessage } from 'ai';