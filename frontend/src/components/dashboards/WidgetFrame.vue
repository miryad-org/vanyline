<script lang="ts">
import type { InjectionKey, Ref } from 'vue';
import type { MountContext } from './widgetRegistry';

/** Injecté par le cadre dans son widget : l'identifiant du widget, sa `config` et le
 *  contexte de l'écran (`DashboardRenderer.sdd`, `Exposes` : « Fournit à chaque widget son
 *  `config`, son identifiant et le contexte »). */
export const widgetFrameKey: InjectionKey<{
  id: string;
  config: unknown;
  context: Ref<MountContext>;
}> = Symbol('widget-frame');

/** Canal d'événements du tableau, fourni par `DashboardRenderer` : le relais de
 *  `turn-finished` de `ChatWidget` (`ChatWidget.sdd` : « relaie `turn-finished` au
 *  tableau »). Les écouteurs vivent dans l'écran (`DashboardScreen`) ; le moteur ne
 *  connaît aucun widget. */
export interface DashboardEvents {
  /** Écoute la fin d'un tour de chat ; rend la fonction qui retire l'écouteur. */
  onTurnFinished(listener: () => void): () => void;
  /** Notifie les écouteurs : un widget a terminé un tour. */
  emitTurnFinished(): void;
}

export const dashboardEventsKey: InjectionKey<DashboardEvents> = Symbol('dashboard-events');
</script>

<script setup lang="ts">
import { computed, defineAsyncComponent, onErrorCaptured, provide, ref, type Component } from 'vue';
import type { Widget } from '@vanyline/protocol';
// `MountContext` est importé par le bloc <script> ci-dessus ; ses liaisons (y compris les
// types) sont visibles ici — un second import déclencherait TS2300 « Duplicate identifier ».
import type { WidgetComponent } from './widgetRegistry';

/** Cadre d'un widget (`DashboardRenderer.sdd`, `Exposes`) : en-tête (titre éventuel du
 *  `config`), zone de contenu qui défile, et frontière d'erreur — une exception d'un widget
 *  montre un emplacement d'erreur lisible dans CE cadre sans empêcher les autres. Aucune
 *  valeur de `config` n'est interprétée comme du HTML ou du code (`CON-1`). */
const props = defineProps<{
  widget: Widget;
  /** Composant du registre, ou chargeur dynamique (composants lourds). */
  component?: WidgetComponent | null;
  context?: MountContext;
  /** Identifiant de la ligne du tableau (`DashboardView.id`, `null` pour un défaut). */
  dashboardId?: number | null;
  /** Message d'emplacement d'erreur décidé par le moteur (type inconnu, contexte manquant). */
  error?: string;
}>();

const context = computed<MountContext>(() => props.context ?? {});
provide(widgetFrameKey, { id: props.widget.id, config: props.widget.config, context });

/** `kind` transmis aux widgets graphiques : `bar` ou `pie`, d'après le type du widget
 *  (`ChartWidget.sdd` : un seul composant rend les deux formes). */
const widgetKind = computed<string | undefined>(() =>
  props.widget.type === 'bar' || props.widget.type === 'pie' ? props.widget.type : undefined,
);

/** Frontière d'erreur : l'exception est confinée à ce cadre (`return false` : pas de
 *  propagation au reste du tableau). */
const failure = ref<string | null>(null);
onErrorCaptured((err: unknown) => {
  failure.value = err instanceof Error ? err.message : String(err);
  return false;
});

const resolved = computed<Component | null>(() => {
  const candidate = props.component;
  if (candidate === null || candidate === undefined) return null;
  // Un chargeur est une fonction : les composants lourds (bar/pie/mermaid) se chargent à
  // la demande, jamais au démarrage.
  if (typeof candidate === 'function') {
    return defineAsyncComponent(candidate as () => Promise<{ default: Component }>);
  }
  return candidate as Component;
});

/** Titre éventuel du `config` — chaîne uniquement, jamais interprétée. */
const title = computed<string | null>(() => {
  const cfg = props.widget.config;
  if (cfg !== null && typeof cfg === 'object' && typeof (cfg as { title?: unknown }).title === 'string') {
    return (cfg as { title: string }).title;
  }
  return null;
});
</script>

<template>
  <section class="widget-frame" :data-widget-id="widget.id">
    <header v-if="title !== null" class="widget-frame__head">{{ title }}</header>
    <div
      v-if="error !== undefined && error !== null"
      class="widget-frame__error"
      role="alert"
    >
      {{ error }}
    </div>
    <div v-else-if="failure !== null" class="widget-frame__error" role="alert">
      Erreur dans le widget
    </div>
    <div v-else data-test="widget-content" class="widget-frame__content" style="overflow: auto; min-width: 0">
      <!-- Câblage : chaque widget reçoit ce que sa spec lui donne — sa `config`, son
           identifiant, l'identifiant du tableau, le contexte de l'écran (project,
           sandbox) et le `kind` pour les types graphiques. -->
      <component
        :is="resolved"
        :config="widget.config"
        :id="widget.id"
        :dashboard="dashboardId ?? undefined"
        :project="context.project"
        :sandbox="context.sandbox"
        :kind="widgetKind"
      />
    </div>
  </section>
</template>

<style scoped>
.widget-frame {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 12px;
  overflow: hidden;
}

.widget-frame__head {
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
  font-size: 13px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.widget-frame__content {
  flex: 1;
  min-height: 0;
  padding: 12px;
}

.widget-frame__error {
  padding: 12px;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>