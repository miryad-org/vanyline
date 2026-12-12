<script setup lang="ts">
// MermaidWidget.sdd — widget `mermaid` : rend le diagramme de `config.source` en mode
// `strict` (pas de HTML ni de script dans les libellés). Mermaid est une dépendance locale
// chargée à la demande (import dynamique — morceau séparé au build). Une source invalide
// montre l'erreur de syntaxe lisible dans le cadre du widget, sans casser les autres. Le
// diagramme respecte le thème clair/sombre de l'application. La grammaire est fermée :
// `{ title?, source }` (miroir du `mermaid_schema` de miryad-core).

import { computed, onMounted, ref, watch } from 'vue';

/** Configuration validée : `{ source }` ou son refus, sans jamais citer la valeur. */
type ParsedMermaid = { ok: true; source: string } | { ok: false; message: string };

const props = defineProps<{
  /** Configuration déclarative `{ title?, source }` — `source` requis. */
  config?: unknown;
}>();

/** Grammaire fermée de `mermaid` (miroir de `mermaid_schema`) : `source` requis, chaîne,
 *  `title` optionnel, aucune autre clé. */
function parseMermaid(config: unknown): ParsedMermaid {
  if (config === null || typeof config !== 'object' || Array.isArray(config)) {
    return { ok: false, message: 'Configuration hors contrat : objet attendu.' };
  }
  const obj = config as Record<string, unknown>;
  for (const key of Object.keys(obj)) {
    if (key !== 'title' && key !== 'source') {
      return { ok: false, message: 'Configuration hors contrat : clé inconnue.' };
    }
  }
  if (obj.title !== undefined && typeof obj.title !== 'string') {
    return { ok: false, message: 'Configuration hors contrat : « title » doit être une chaîne.' };
  }
  if (typeof obj.source !== 'string') {
    return { ok: false, message: 'Configuration hors contrat : « source » (chaîne) manquant.' };
  }
  return { ok: true, source: obj.source };
}

const parsed = computed<ParsedMermaid>(() => parseMermaid(props.config));

/** SVG rendu (chaîne injectée par v-html — sanitized par Mermaid en mode strict). */
const svg = ref<string | null>(null);
/** Erreur de syntaxe lisible, si la source est invalide. */
const renderError = ref<string | null>(null);

/** Identifiant unique de rendu : Mermaid crée un élément temporaire avec cet id. */
let renderCounter = 0;

/** Rend le diagramme : import dynamique de Mermaid, initialisation `strict` + `secure`
 *  avant chaque rendu (la directive `%%{init}%%` d'une source ne surcharge pas
 *  `securityLevel`), puis injection du SVG sanitized. Une forme invalide n'importe même
 *  pas Mermaid. */
async function renderDiagram(): Promise<void> {
  const p = parsed.value;
  if (!p.ok) {
    svg.value = null;
    renderError.value = null;
    return;
  }
  const id = `vanyline-mermaid-${(renderCounter += 1)}`;
  try {
    const mermaid = await import('mermaid');
    const dark = document.documentElement.classList.contains('dark');
    mermaid.default.initialize({
      startOnLoad: false,
      securityLevel: 'strict',
      // `secure` : les clés listées ne sont pas surchargeables par une directive `%%{init}%%`.
      secure: ['securityLevel'],
      theme: dark ? 'dark' : 'default',
    });
    const { svg: renderedSvg } = await mermaid.default.render(id, p.source);
    svg.value = renderedSvg;
    renderError.value = null;
  } catch (err) {
    svg.value = null;
    renderError.value = err instanceof Error ? err.message : String(err);
  } finally {
    // Mermaid peut laisser un élément temporaire sur une erreur : on le retire.
    document.getElementById(id)?.remove();
  }
}

onMounted(() => {
  void renderDiagram();
});

watch(parsed, () => void renderDiagram(), { flush: 'post' });
</script>

<template>
  <div class="mermaid-widget" data-widget="mermaid">
    <div v-if="!parsed.ok" data-test="mermaid-error" class="mermaid-widget__error" role="alert">
      {{ parsed.message }}
    </div>
    <template v-else>
      <!-- v-html : la chaîne SVG sanitized par Mermaid (mode strict) — aucun HTML brut de
           la source n'atteint le DOM. -->
      <div data-test="mermaid" class="mermaid-widget__canvas" v-html="svg ?? ''"></div>
      <div v-if="renderError !== null" data-test="mermaid-error" class="mermaid-widget__error" role="alert">
        {{ renderError }}
      </div>
    </template>
  </div>
</template>

<style scoped>
.mermaid-widget {
  min-width: 0;
  height: 100%;
  overflow: auto;
}

.mermaid-widget__canvas {
  min-width: 0;
}

.mermaid-widget__canvas :deep(svg) {
  max-width: 100%;
  height: auto;
}

.mermaid-widget__error {
  padding: 12px;
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>