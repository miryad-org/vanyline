import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import Field from './Field.vue';

describe('Field', () => {
  it('affiche le label et le contenu du slot', () => {
    const wrapper = mount(Field, {
      props: { label: 'Nom' },
      slots: { default: '<input class="field-input" />' },
    });
    expect(wrapper.find('.field-label').text()).toBe('Nom');
    expect(wrapper.find('input.field-input').exists()).toBe(true);
  });

  it('sans topAlign : pas de classe field--top', () => {
    const wrapper = mount(Field, { props: { label: 'Nom' } });
    expect(wrapper.classes()).not.toContain('field--top');
  });

  it('avec topAlign : classe field--top posée', () => {
    const wrapper = mount(Field, { props: { label: 'Nom', topAlign: true } });
    expect(wrapper.classes()).toContain('field--top');
  });

  // Tâche 0.1.1-alpha.2 (Field.sdd, Scenario « plusieurs éléments restent dans
  // la colonne du contenu ») : tout le contenu du slot tient dans UN conteneur
  // `.field-content` en seconde colonne — plusieurs éléments s'y empilent, aucun
  // ne retombe sous le libellé ; le champ n'a que deux enfants : le libellé et
  // ce conteneur.
  it('plusieurs éléments restent dans la colonne du contenu', () => {
    const wrapper = mount(Field, {
      props: { label: 'Skills' },
      slots: {
        default:
          '<div class="block-a">a</div><div class="block-b">b</div><button type="button" class="btn">+</button>',
      },
    });

    // Le champ n'a que deux enfants : le libellé et le conteneur `.field-content`.
    expect(wrapper.element.children).toHaveLength(2);
    const content = wrapper.get('.field-content');
    expect(content.element.parentElement).toBe(wrapper.element);
    expect(wrapper.get('.field-label').element.parentElement).toBe(wrapper.element);

    // Les trois éléments du slot sont enfants DU conteneur (ils s'y empilent,
    // aucun ne retombe sous le libellé ni n'est un enfant direct du champ).
    expect(content.element.children).toHaveLength(3);
    expect(content.find('.block-a').exists()).toBe(true);
    expect(content.find('.block-b').exists()).toBe(true);
    expect(content.find('button.btn').exists()).toBe(true);
    expect(content.element.children[0]).toBe(content.find('.block-a').element);
  });
});
