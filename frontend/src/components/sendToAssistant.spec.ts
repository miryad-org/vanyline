import { mount } from '@vue/test-utils';
import { createAttachments, type Attachment } from '@vanyline/ui';
import { describe, expect, it, vi } from 'vitest';
import { defineComponent, h } from 'vue';
import { useSendToAssistant } from './sendToAssistant';

// Scenarios de sendToAssistant.sdd — tâche 0.2.0 (le composable). Le bouton et
// les sources (mémoire, santé, flux, artefact) sont les tâches 0.2.1/0.2.2 ;
// ce fichier verrouille ici le contrat du composable que ces sources utiliseront :
// `useSendToAssistant()` joint au registre `ide-attachments` injecté puis appelle
// `open-assistant` injecté — et n'envoie rien (`sendToAssistant.sdd`, Exposes,
// Must not « envoyer un message »).

/** Composant sonde : enregistre ce que `useSendToAssistant()` rend, appelé en
 *  setup (le composable injecte — il doit être appelé pendant la montée). */
const captured = vi.hoisted(() => ({ send: [] as Array<unknown> }));
const Probe = defineComponent({
  setup() {
    captured.send.push(useSendToAssistant());
    return () => h('div', { 'data-test': 'probe' });
  },
});

function mountProbe() {
  mount(Probe);
  return captured.send.at(-1);
}

describe('sendToAssistant — Scenario « joindre une mémoire » (le composable)', () => {
  // Le Scenario complet (corps chargé au clic, pièce dans la saisie) arrive avec
  // le bouton mémoire (tâche 0.2.1) ; ici, le contrat du composable qu'il exercise :
  // la pièce est jointe au registre, l'assistant est ouvert, RIEN n'est envoyé.
  it('send joint la pièce au registre injecté puis ouvre l\'assistant ; rien n\'est envoyé', () => {
    const registry = createAttachments();
    const ordre: string[] = [];
    const attacher = registry.attach.bind(registry);
    const attachSpy = vi.spyOn(registry, 'attach').mockImplementation((piece) => {
      ordre.push('attach');
      return attacher(piece);
    });
    const takeSpy = vi.spyOn(registry, 'takeMessage');
    const open = vi.fn(() => {
      ordre.push('open');
    });

    mount(Probe, {
      global: { provide: { 'ide-attachments': registry, 'open-assistant': open } },
    });

    const send = captured.send.at(-1) as ((piece: Attachment) => void) | null | undefined;
    expect(send, 'avec registre, le composable rend send').not.toBeNull();
    send!({
      kind: 'mémoire',
      label: 'Titre de la mémoire',
      source: 'memoire-42',
      text: 'corps chargé au clic',
    });

    // Joint au registre, dans l'ordre : attach puis open (`sendToAssistant.sdd`, Exposes).
    expect(ordre).toEqual(['attach', 'open']);
    expect(open).toHaveBeenCalledTimes(1);
    // La pièce attend dans la saisie (le registre la garde en attente).
    expect(attachSpy).toHaveBeenCalledTimes(1);
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'mémoire',
      label: 'Titre de la mémoire',
      source: 'memoire-42',
      text: 'corps chargé au clic',
    });
    // Rien n'est envoyé : la composition (chemin de l'envoi) n'est jamais appelée
    // (`sendToAssistant.sdd`, Must not « envoyer un message »).
    expect(takeSpy).not.toHaveBeenCalled();
  });
});

describe('sendToAssistant — Exposes « null sans registre »', () => {
  it('sans registre « ide-attachments », useSendToAssistant() rend null (le bouton n\'est pas rendu)', () => {
    // Le composable est appelé en setup, sans fournisseur : null.
    expect(mountProbe()).toBeNull();
  });
});