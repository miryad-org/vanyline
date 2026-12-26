<script setup lang="ts">
// UsageWidget.sdd — widget `usage` : la consommation d'une sandbox (CPU, mémoire) ou
// l'espace d'un projet et du home (`dsd/workspaces/observability.md#FR-15` à `FR-17`).
// Sur un écran de sandbox : deux courbes (CPU en cœurs, mémoire en octets) et le choix
// 1 h / 24 h / 7 j ; les courbes sont tracées par `TimeSeriesWidget`, réutilisé tel quel.
// Sur un écran de projet : une jauge pour le projet et une pour le home.
// Le navigateur ne compose AUCUNE requête PromQL (Must not) : il demande une plage à
// l'app (`usageClient.ts`), qui construit les sélecteurs depuis les CR.
// `enabled: false` (Prometheus non configuré) : « Métriques non configurées », sans
// erreur ni nouvelle requête. `used_bytes: null` : « indisponible », jamais 0.
// `measured_at` ancien de plus d'une heure : la date est affichée. `partial` : mention
// « mesure partielle ». Capacité absente : la valeur seule, sans jauge. Erreur (502) :
// le message tient dans le widget, le reste de l'écran est intact. Rafraîchissement
// toutes les 60 s tant que le widget est affiché et l'onglet visible.

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { createApiClient } from '../../../api/client';
import {
  getProjectUsage,
  getSandboxUsage,
  type ProjectUsage,
  type SandboxUsage,
  type UsagePoints,
  type UsageRange,
  type UsageVolume,
} from '../../../api/usageClient';
import WidgetHeader from '../../common/WidgetHeader.vue';
import TimeSeriesWidget from './TimeSeriesWidget.vue';

/** Les trois plages proposées, dans l'ordre de l'API (`app/src/api/usage.sdd`). */
const PLAGES: readonly UsageRange[] = ['1h', '24h', '7d'];

/** Libellés des plages. */
const LIBELLES: Record<UsageRange, string> = { '1h': '1 h', '24h': '24 h', '7d': '7 j' };

/** Période de rafraîchissement (ms) tant que le widget est affiché et visible. */
const RAFFRAICHISSEMENT_MS = 60_000;

/** Pas de sondes attendu par plage (s) : au-delà de 1,5 pas sans point, la ligne est
 *  interrompue d'un point `null` (TimeSeriesWidget accepte les `null` comme trous). */
const PAS_PAR_PLAGE: Record<UsageRange, number> = { '1h': 30, '24h': 300, '7d': 3600 };

/** Au-delà de cette age, une mesure est « ancienne » et sa date s'affiche. */
const SEUIL_ANCIENNE_MS = 3_600_000;

/** Unités binaires d'affichage de l'espace. */
const UNITES_OCTETS = ['o', 'Kio', 'Mio', 'Gio', 'Tio'] as const;

const props = defineProps<{
  /** `config` `{}` (UsageWidget.sdd, `Exposes`). */
  config?: unknown;
  /** Projet de l'écran — cible des jauges hors écran de sandbox. */
  project?: string;
  /** Nom K8s de la sandbox : sur un écran de sandbox, sa consommation prime. */
  sandbox?: string;
}>();

/** Mode du widget : la sandbox de l'écran prime sur son projet. */
type Mode = 'sandbox' | 'projet' | null;

const mode = computed<Mode>(() => {
  if (props.sandbox !== undefined) return 'sandbox';
  if (props.project !== undefined) return 'projet';
  return null;
});

const client = createApiClient();

/** État de la lecture courante : chargement, prêt, ou erreur (message dans le widget). */
interface EtatLecture {
  status: 'loading' | 'ready' | 'error';
  message: string;
}

const etat = ref<EtatLecture>({ status: 'loading', message: '' });
const sandboxUsage = ref<SandboxUsage | null>(null);
const projectUsage = ref<ProjectUsage | null>(null);
/** Plage demandée pour la consommation de la sandbox. */
const plage = ref<UsageRange>('1h');

/** Prometheus non configuré : le widget annonce, sans erreur ni nouvelle requête. */
const desactive = computed(
  () =>
    (mode.value === 'sandbox' && sandboxUsage.value !== null && !sandboxUsage.value.enabled) ||
    (mode.value === 'projet' && projectUsage.value !== null && !projectUsage.value.enabled),
);

function messageOf(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Secondes epoch de l'API → millisecondes, pour l'axe de temps d'ECharts. Un écart de
 *  plus de 1,5 pas entre deux points consécutifs reçoit un point `null` au milieu du
 *  trou : la ligne s'interrompt au lieu de relier deux mesures distantes. */
function enMillisecondes(
  points: UsagePoints | undefined,
  pasSecondes: number,
): Array<[number, number | null]> {
  const resultat: Array<[number, number | null]> = [];
  let precedent: number | undefined;
  for (const [t, valeur] of points ?? []) {
    if (precedent !== undefined && t - precedent > 1.5 * pasSecondes) {
      resultat.push([Math.floor((precedent + t) / 2) * 1000, null]);
    }
    resultat.push([t * 1000, valeur]);
    precedent = t;
  }
  return resultat;
}

const configCpu = computed(() => ({
  unit: 'cœurs',
  series: [{ name: 'CPU', points: enMillisecondes(sandboxCourante.value.cpu, PAS_PAR_PLAGE[plage.value]) }],
}));

const configMemoire = computed(() => ({
  unit: 'octets',
  series: [
    { name: 'Mémoire', points: enMillisecondes(sandboxCourante.value.memory, PAS_PAR_PLAGE[plage.value]) },
  ],
}));

/** Séries de la sandbox affichée (vides tant que rien n'est lu). */
const sandboxCourante = computed<{ cpu?: UsagePoints; memory?: UsagePoints }>(() => {
  const u = sandboxUsage.value;
  return u !== null && u.enabled ? u : {};
});

/** Une série sans point ne se trace pas : « aucune donnée » la remplace. */
function aDesPoints(points: UsagePoints | undefined): boolean {
  return points !== undefined && points.length > 0;
}

// --- Minuterie : 60 s, tant que l'onglet est visible -------------------------------

let minuterie: ReturnType<typeof setInterval> | undefined;
/** Faux dès le démontage : une requête en cours qui aboutit ensuite ne relance rien. */
let actif = true;
/** Génération de la requête courante : une réponse périmée (plage changée entre-temps)
 *  est ignorée au lieu d'écraser la donnée fraîche. */
let requeteCourante = 0;

function arreter(): void {
  if (minuterie !== undefined) {
    clearInterval(minuterie);
    minuterie = undefined;
  }
}

function planifier(): void {
  arreter();
  // Pas de nouvelle requête une fois démonté, ni quand les métriques ne sont pas
  // configurées, ni quand l'onglet est masqué.
  if (!actif || desactive.value || document.visibilityState === 'hidden') return;
  minuterie = setInterval(() => void charger(), RAFFRAICHISSEMENT_MS);
}

function surVisibilite(): void {
  if (document.visibilityState === 'hidden') arreter();
  // Pas de relecture quand les métriques ne sont pas configurées.
  else if (!desactive.value) void charger();
}

async function charger(): Promise<void> {
  if (mode.value === null || !actif) return;
  const generation = ++requeteCourante;
  try {
    if (mode.value === 'sandbox') {
      const usage = await getSandboxUsage(props.sandbox ?? '', plage.value, client);
      if (!actif || generation !== requeteCourante) return;
      sandboxUsage.value = usage;
    } else {
      const usage = await getProjectUsage(props.project ?? '', client);
      if (!actif || generation !== requeteCourante) return;
      projectUsage.value = usage;
    }
    etat.value = { status: 'ready', message: '' };
  } catch (err) {
    if (!actif || generation !== requeteCourante) return;
    etat.value = { status: 'error', message: messageOf(err) };
  } finally {
    if (actif && generation === requeteCourante) planifier();
  }
}

watch(plage, () => void charger());

onMounted(() => {
  if (mode.value === null) return;
  document.addEventListener('visibilitychange', surVisibilite);
  void charger();
});

onBeforeUnmount(() => {
  actif = false;
  document.removeEventListener('visibilitychange', surVisibilite);
  arreter();
});

// --- Affichage ---------------------------------------------------------------------

/** Espace formaté : « 5 Gio », « 512 Mio »… */
function formater(octets: number): string {
  let valeur = octets;
  let index = 0;
  while (valeur >= 1024 && index < UNITES_OCTETS.length - 1) {
    valeur /= 1024;
    index += 1;
  }
  return `${valeur.toLocaleString('fr-FR', { maximumFractionDigits: 1 })} ${UNITES_OCTETS[index]}`;
}

/** Part occupée, en pourcentage entier borné à [0, 100] ; `null` sans capacité. */
function pourcentage(volume: UsageVolume | null): number | null {
  if (volume === null || volume.used_bytes === null || volume.capacity_bytes === null) return null;
  if (volume.capacity_bytes <= 0) return null;
  return Math.min(100, Math.round((volume.used_bytes / volume.capacity_bytes) * 100));
}

/** Une mesure est ancienne quand sa date dépasse une heure — sa date s'affiche. */
function ancienne(iso: string | null | undefined): boolean {
  if (iso === undefined || iso === null) return false;
  const instant = Date.parse(iso);
  if (Number.isNaN(instant)) return false;
  return Date.now() - instant > SEUIL_ANCIENNE_MS;
}

function dateDe(iso: string): string {
  return new Date(iso).toLocaleDateString('fr-FR');
}
</script>

<template>
  <div class="usage-widget" data-widget="usage">
    <p v-if="mode === null" data-test="usage-guard" class="uw-guard" role="alert">
      Le widget usage exige un projet ou une sandbox.
    </p>
    <template v-else>
      <WidgetHeader :title="mode === 'sandbox' ? 'Consommation' : 'Espace'" />

      <p v-if="etat.status === 'loading'" data-test="usage-loading" class="uw-state">
        Chargement…
      </p>
      <p v-else-if="etat.status === 'error'" data-test="usage-error" class="uw-error" role="alert">
        {{ etat.message }}
      </p>
      <p v-else-if="desactive" data-test="usage-disabled" class="uw-state">
        Métriques non configurées
      </p>

      <!-- Écran de sandbox : deux courbes et le choix de la plage. -->
      <template v-else-if="mode === 'sandbox'">
        <div class="uw-plages" role="group" aria-label="Plage">
          <button
            v-for="unRange in PLAGES"
            :key="unRange"
            type="button"
            class="uw-btn"
            data-test="usage-range"
            :data-range="unRange"
            :aria-pressed="plage === unRange"
            @click="plage = unRange"
          >
            {{ LIBELLES[unRange] }}
          </button>
        </div>
        <div data-test="usage-courbe" data-series="cpu" class="uw-courbe">
          <p v-if="!aDesPoints(sandboxCourante.cpu)" data-test="usage-sans-donnee" class="uw-state">
            aucune donnée
          </p>
          <TimeSeriesWidget v-else :config="configCpu" />
        </div>
        <div data-test="usage-courbe" data-series="memory" class="uw-courbe">
          <p v-if="!aDesPoints(sandboxCourante.memory)" data-test="usage-sans-donnee" class="uw-state">
            aucune donnée
          </p>
          <TimeSeriesWidget v-else :config="configMemoire" />
        </div>
      </template>

      <!-- Écran de projet : une jauge pour le projet, une pour le home. -->
      <template v-else>
        <div data-test="usage-volume" data-volume="project" class="uw-volume">
          <h3 class="uw-volume__title">Projet</h3>
          <p
            v-if="projectUsage === null || !projectUsage.enabled || projectUsage.project.used_bytes === null"
            data-test="usage-unavailable"
            class="uw-state"
          >
            indisponible
          </p>
          <template v-else>
            <p data-test="usage-value" class="uw-value">
              {{ formater(projectUsage.project.used_bytes) }}
              <span v-if="projectUsage.project.capacity_bytes !== null">
                / {{ formater(projectUsage.project.capacity_bytes) }}
              </span>
            </p>
            <div
              v-if="pourcentage(projectUsage.project) !== null"
              data-test="usage-gauge"
              data-volume="project"
              class="uw-gauge"
              role="img"
              :aria-label="`Espace projet : ${pourcentage(projectUsage.project)} %`"
              :data-percent="pourcentage(projectUsage.project)"
            >
              <div class="uw-gauge__bar" :style="{ width: `${pourcentage(projectUsage.project)}%` }"></div>
            </div>
          </template>
          <p
            v-if="projectUsage !== null && projectUsage.enabled && projectUsage.project.partial"
            data-test="usage-partial"
            class="uw-state"
          >
            mesure partielle
          </p>
          <p
            v-if="projectUsage !== null && projectUsage.enabled && ancienne(projectUsage.project.measured_at)"
            data-test="usage-measured"
            class="uw-state"
          >
            mesuré le {{ dateDe(projectUsage.project.measured_at as string) }}
          </p>
        </div>

        <div data-test="usage-volume" data-volume="home" class="uw-volume">
          <h3 class="uw-volume__title">Home</h3>
          <p
            v-if="projectUsage === null || !projectUsage.enabled || projectUsage.home.used_bytes === null"
            data-test="usage-unavailable"
            class="uw-state"
          >
            indisponible
          </p>
          <template v-else>
            <p data-test="usage-value" class="uw-value">
              {{ formater(projectUsage.home.used_bytes) }}
              <span v-if="projectUsage.home.capacity_bytes !== null">
                / {{ formater(projectUsage.home.capacity_bytes) }}
              </span>
            </p>
            <div
              v-if="pourcentage(projectUsage.home) !== null"
              data-test="usage-gauge"
              data-volume="home"
              class="uw-gauge"
              role="img"
              :aria-label="`Espace home : ${pourcentage(projectUsage.home)} %`"
              :data-percent="pourcentage(projectUsage.home)"
            >
              <div class="uw-gauge__bar" :style="{ width: `${pourcentage(projectUsage.home)}%` }"></div>
            </div>
          </template>
          <p
            v-if="projectUsage !== null && projectUsage.enabled && projectUsage.home.partial"
            data-test="usage-partial"
            class="uw-state"
          >
            mesure partielle
          </p>
          <p
            v-if="projectUsage !== null && projectUsage.enabled && ancienne(projectUsage.home.measured_at)"
            data-test="usage-measured"
            class="uw-state"
          >
            mesuré le {{ dateDe(projectUsage.home.measured_at as string) }}
          </p>
        </div>
      </template>
    </template>
  </div>
</template>

<style scoped>
/* Jetons de theme.css seulement ; aucune largeur fixe, tout s'enroule à 360 px. */
.usage-widget {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  overflow-x: hidden;
  color: var(--text);
  font-family: var(--font-sans);
}

.uw-guard,
.uw-state {
  margin: 0;
  color: var(--muted);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.uw-error {
  margin: 0;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.uw-plages {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.uw-btn {
  display: inline-flex;
  align-items: center;
  min-height: 28px;
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.uw-btn[aria-pressed='true'] {
  border-color: var(--accent);
  background: var(--accent-bg);
}

.uw-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.uw-courbe {
  min-width: 0;
}

.uw-volume {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 8px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
}

.uw-volume__title {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.uw-value {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.uw-gauge {
  min-width: 0;
  height: 8px;
  border-radius: 4px;
  background: var(--surface-2);
  overflow: hidden;
}

.uw-gauge__bar {
  height: 100%;
  border-radius: 4px;
  background: var(--accent);
}
</style>