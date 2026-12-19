// Contrat : ./shell.sdd (Scenarios actions_dans_la_barre, actions_dans_la_coquille_reelle).
// ContextActions est un slot SANS habillage : il rend son contenu dans l'emplacement
// `#ctx-actions` de la barre de contexte de l'application (Teleport) quand cet
// emplacement existe, SINON en place (écran monté seul, tests, mobile sans barre).
// La cible est résolue APRÈS le montage (`onMounted`), jamais au `setup` : un écran
// monté dans le même rendu que la barre doit voir la cible ; avant le montage, rien
// n'est rendu.
import { enableAutoUnmount, mount } from '@vue/test-utils';
import { nextTick } from 'vue';
import { afterEach, describe, expect, it } from 'vitest';
import ContextActions from './ContextActions.vue';

enableAutoUnmount(afterEach);

afterEach(() => {
  document.getElementById('ctx-actions')?.remove();
});

describe('ContextActions — actions_dans_la_barre', () => {
  it('monté seul (aucun emplacement #ctx-actions), rien avant le montage puis le slot en place', async () => {
    const wrapper = mount(ContextActions, {
      slots: { default: '<button type="button">Action</button>' },
    });

    // Avant le montage (post-flush pas encore écoulé) : rien n'est rendu.
    expect(wrapper.find('button').exists(), 'avant montage, rien n\'est rendu').toBe(false);

    await nextTick();

    // Aucun emplacement dans le document : le bouton reste dans l'arbre du composant.
    expect(document.getElementById('ctx-actions')).toBeNull();
    expect(wrapper.find('button').text()).toBe('Action');
    expect(document.querySelector('button')).toBeNull();
  });

  it("un élément #ctx-actions existant au montage reçoit le contenu du slot (Teleport), plus en place", async () => {
    const target = document.createElement('div');
    target.id = 'ctx-actions';
    document.body.append(target);

    const wrapper = mount(ContextActions, {
      slots: { default: '<button type="button">Action</button>' },
    });
    // La cible est résolue à la fin du montage : le rendu téléporté suit un tick.
    await nextTick();

    // Le bouton est dans l'emplacement de la barre, plus dans l'arbre du composant.
    expect(document.querySelector('#ctx-actions button')?.textContent).toBe('Action');
    expect(wrapper.find('button').exists()).toBe(false);
  });
});