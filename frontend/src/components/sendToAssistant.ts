/** Joindre ce qu'on regarde au prochain message (`sendToAssistant.sdd`) :
 *  « Envoyer à l'assistant » depuis les widgets (`/dsd/app/assistant-context.md`,
 *  FR-2, FR-4) — santé du code, mémoire, entrée de flux, artefact. La sélection
 *  de l'éditeur est déjà faite (`./ide.sdd`). Le texte part tel quel, en texte :
 *  bornes et délimitation sont celles de `attachments`
 *  (`/packages/ui/src/chat/attachments.sdd`) — le composable ne borne, ne découpe
 *  et n'envoie rien. */

import { inject } from 'vue';
import type { Attachment, AttachmentsRegistry } from '@vanyline/ui';

/** Type du widget `chat` (`widgetRegistry.sdd`, `Exposes`) : le seul widget qui
 *  reçoit les pièces (`sendToAssistant.sdd`, Handles). Cité ici — hors du
 *  registre — pour que le moteur de tableaux détecte « le tableau contient un
 *  chat » SANS importer le widget (`DashboardRenderer.sdd`, Must not). */
export const CHAT_WIDGET_TYPE = 'chat';

/** Envoi d'une pièce au chat de l'écran (`sendToAssistant.sdd`, Exposes) :
 *  joint au registre `ide-attachments` injecté puis appelle `open-assistant`
 *  injecté. N'envoie jamais de message (`sendToAssistant.sdd`, Must not). */
export type SendToAssistant = (attachment: Attachment) => void;

/** `useSendToAssistant()` (`sendToAssistant.sdd`, Exposes) : la fonction
 *  `send(attachment)`, ou `null` sans registre `ide-attachments` — le bouton
 *  « Envoyer à l'assistant » n'est alors pas rendu. À appeler en setup (le
 *  composable injecte). Fournisseurs du registre : `IdeShell` (déjà fait),
 *  `DashboardRenderer` quand le tableau contient un widget `chat` et qu'aucun
 *  registre n'est déjà fourni ; `ChatWidget` passe le registre injecté à
 *  `ContextChat`. */
export function useSendToAssistant(): SendToAssistant | null {
  const registry = inject<AttachmentsRegistry | null>('ide-attachments', null);
  const openAssistant = inject<(() => void) | null>('open-assistant', null);
  if (registry === null) {
    return null;
  }
  return (attachment: Attachment): void => {
    // Le texte part tel quel : bornes et délimitation sont celles du registre
    // (`attachments.sdd`) ; aucune requête d'envoi n'est émise ici
    // (`sendToAssistant.sdd`, Must not « envoyer un message »).
    registry.attach(attachment);
    openAssistant?.();
  };
}