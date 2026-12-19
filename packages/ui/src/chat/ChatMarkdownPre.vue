<script lang="ts">
import { Comment, computed, defineComponent, h, inject, type ComputedRef, type VNode } from 'vue';
import ChatCodeBlock from './ChatCodeBlock.vue';

/** Concatène récursivement les enfants texte d'un arbre de vnodes : les chaînes
 *  brutes (conservées telles quelles dans les tableaux d'enfants par Vue) et les
 *  vnodes texte ; les nœuds de commentaire sont ignorés. Sert à extraire le code
 *  d'un bloc fencé rendu par comark sous la forme
 *  `['pre', {language}, ['code', {...}, 'texte']]` (`chatRender.sdd`, Exposes
 *  `ChatMarkdown`). */
export function vnodeText(vnodes: Array<VNode | string>): string {
  let text = '';
  for (const vnode of vnodes) {
    if (typeof vnode === 'string') {
      text += vnode;
      continue;
    }
    if (vnode.type === Comment) continue;
    const children = vnode.children;
    if (typeof children === 'string') text += children;
    else if (Array.isArray(children)) text += vnodeText(children as Array<VNode | string>);
  }
  return text;
}

/** Remplace le `<pre>` de comark par le cadre `ChatCodeBlock` : le code est
 *  extrait du slot (texte du nœud `<code>`), la langue vient de l'attribut
 *  `language` que comark passe au composant `pre` (peut être absent).
 *
 *  Fonction de rendu, pas `<script setup>` + `computed` (`chatRender.sdd`,
 *  Handles « Flux et réactivité ») : les slots de comark ne sont pas réactifs —
 *  un `computed` dessus n'est jamais recalculé et le bloc reste figé au premier
 *  texte du flux. Le slot et les attrs sont relus à CHAQUE rendu : un bloc dont
 *  le texte s'allonge montre le texte courant, et la langue suit les changements. */
export default defineComponent({
  name: 'ChatMarkdownPre',
  setup(_props, { attrs, slots }) {
    /** `streaming` du message (`chatRender.sdd`, Handles « Flux » et « Coût ») —
     *  fourni par `ChatMarkdown` via provide. */
    const streaming = inject<ComputedRef<boolean>>('chatMarkdownStreaming', computed(() => false));
    return () => {
      const code = vnodeText(slots.default?.() ?? []);
      const language = typeof attrs.language === 'string' ? attrs.language : undefined;
      return h(ChatCodeBlock, { code, language, streaming: streaming.value });
    };
  },
});
</script>