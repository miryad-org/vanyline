<script lang="ts">
/**
 * Registre du texte vivant partagé (ide.sdd, Scenario « l'aperçu suit la
 * frappe ») : tenu par `IdeShell.vue`, alimenté par `panels/Editor.vue` à
 * chaque changement de document, consommé par `panels/MarkdownPreview.vue`.
 * `texts` est un record réactif (chemin → texte publié) ; `publish` pose la
 * publication d'un chemin, `unpublish` la retire (éditeur fermé — l'aperçu
 * retombe alors sur le fichier lu dans la sandbox).
 */
export interface PreviewTextSource {
  /** Texte vivant par chemin (record réactif). */
  texts: Record<string, string>;
  /** Publie le texte courant d'un document ouvert dans un éditeur. */
  publish: (path: string, text: string) => void;
  /** Retire le texte d'un chemin (éditeur fermé). */
  unpublish: (path: string) => void;
}
</script>

<script setup lang="ts">
// Contrat : ../ide.sdd — Scenarios « ouvrir l'aperçu à côté », « l'aperçu
// suit la frappe », « l'aperçu n'exécute ni ne télécharge rien » et
// « aperçu — jamais de contenu périmé ».
//
// Aperçu Markdown d'un fichier ouvert dans l'IDE, rendu à côté de l'éditeur.
// Source du texte : le texte vivant publié par l'éditeur si un éditeur tient
// le chemin (avant même l'enregistrement automatique), sinon le fichier lu
// dans la sandbox (éditeur fermé). Anti-rebond de 200 ms au plus, défilement
// conservé. Rendu : markdown-it avec `html: false` — le HTML brut reste du
// texte, les images sont remplacées par leur texte alternatif, les liens
// externes s'ouvrent dans un nouvel onglet (`noopener noreferrer`), les liens
// relatifs ouvrent le fichier visé DANS l'IDE (jamais de navigation de la
// page). Couleurs : jetons de `theme.css` seulement.
import {
  computed,
  inject,
  nextTick,
  onBeforeUnmount,
  ref,
  useTemplateRef,
  watch,
  type Ref,
} from 'vue';
import MarkdownIt from 'markdown-it';
import type { SandboxFsClient } from '../../api/sandboxWs';

const props = defineProps<{
  /** Chemin du fichier prévisualisé (relatif à la racine du workspace). */
  path: string;
}>();

/** Client /ws/fs partagé (fourni par IdeShell) — lecture du fichier quand
 *  aucun éditeur ne le tient. `null` tant que le ticket/minage n'est pas
 *  résolu (même garde que `panels/Editor.vue` : la lecture attend). */
const fsClient = inject<Ref<SandboxFsClient | null>>(
  'sandbox-fs',
  ref(null) as Ref<SandboxFsClient | null>,
);

/** Registre du texte vivant (fourni par IdeShell). Absent hors IDE :
 *  l'aperçu lit alors toujours le fichier dans la sandbox. */
const previewText = inject<PreviewTextSource | null>('preview-text', null);

/** Lien relatif : ouvre le fichier visé DANS l'IDE (fourni par IdeShell —
 *  `open-file` ouvre l'onglet du fichier). Absent : le clic ne fait rien. */
const openFile = inject<(path: string) => void>('open-file', () => {});

/** Anti-rebond au plus de 200 ms entre la frappe et le rendu (Scenario
 *  « l'aperçu suit la frappe »). */
const PREVIEW_DEBOUNCE_MS = 200;

// --- Source du texte ---------------------------------------------------------

/** Texte vivant publié par l'éditeur du chemin, `null` si aucun éditeur ne le
 *  tient (l'aperçu retombe sur la lecture du fichier dans la sandbox). */
const liveText = computed(() => previewText?.texts[props.path] ?? null);

/** Génération de source : incrémentée à chaque changement de source (éditeur
 *  ouvert/fermé) et au démarrage de chaque lecture. Une réponse dont la
 *  génération est ancienne est périmée : elle n'écrit plus rien — une
 *  relecture lente ne fait pas revivre un contenu ou une erreur dépassés
 *  (Scenario « aperçu — jamais de contenu périmé »). */
let sourceGeneration = 0;

/** Contenu lu dans la sandbox (éditeur fermé) — `null` tant que la lecture
 *  n'a pas abouti ; effacé à chaque changement de source. */
const diskText = ref<string | null>(null);

/** Message d'échec de lecture (Scenario « l'aperçu suit la frappe » :
 *  lecture en échec → message `role="alert"`) ; effacé à chaque changement
 *  de source — une ancienne erreur ne survit pas à un nouveau texte vivant
 *  ni à une nouvelle lecture. */
const loadError = ref<string | null>(null);

/** Source affichée : le texte vivant de l'éditeur s'il existe, sinon le
 *  contenu lu dans la sandbox. */
const sourceText = computed(() => liveText.value ?? diskText.value ?? '');

/** Texte rendu — appliqué après l'anti-rebond (la source change à chaque
 *  frappe ; le rendu suit au plus de 200 ms). */
const text = ref('');

let debounceTimer: ReturnType<typeof setTimeout> | undefined;
watch(
  sourceText,
  (value) => {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      text.value = value;
    }, PREVIEW_DEBOUNCE_MS);
  },
  { immediate: true },
);

let disposed = false;

/** Lit le fichier dans la sandbox. Sans éditeur sur le chemin (le texte
 *  vivant fait foi — lire pendant l'édition afficherait un contenu périmé) ;
 *  une réponse tardive après démontage n'écrit plus rien. Chaque lecture
 *  porte la génération courante : une réponse dont la génération a avancé
 *  (nouvelle lecture, changement de source) est périmée et n'écrit plus
 *  rien (Scenario « aperçu — jamais de contenu périmé »). */
async function loadFromDisk(): Promise<void> {
  if (disposed || liveText.value !== null) return;
  const fs = fsClient.value;
  if (!fs) return;
  const generation = ++sourceGeneration;
  try {
    const resp = await fs.request<{ ok: boolean; content: string }>('read', {
      path: props.path,
      raw: true,
    });
    if (disposed || generation !== sourceGeneration) return;
    loadError.value = null;
    diskText.value = resp.content;
  } catch (e) {
    if (disposed || generation !== sourceGeneration) return;
    loadError.value = `Impossible de lire le fichier : ${e instanceof Error ? e.message : String(e)}`;
  }
}

// Le client /ws/fs se résout après le montage (ticket + handshake WS) : la
// lecture attend sa résolution — même garde que `panels/Editor.vue`.
let stopFsWatch: (() => void) | undefined;
stopFsWatch = watch(
  fsClient,
  (fs) => {
    if (!fs) return;
    stopFsWatch?.();
    stopFsWatch = undefined;
    void loadFromDisk();
  },
  { immediate: true },
);

// Changement de source (éditeur fermé, texte vivant revenu) : l'ancienne
// lecture et l'ancienne erreur sont effacées — l'aperçu montre un chargement
// puis le contenu ou l'alerte, jamais un reliquat (Scenario « aperçu — jamais
// de contenu périmé »). Éditeur fermé : relecture fraîche du fichier dans la
// sandbox.
watch(liveText, (value, previous) => {
  if (disposed) return;
  diskText.value = null;
  loadError.value = null;
  // Une lecture encore en vol est périmée dès que le texte vivant revient.
  sourceGeneration++;
  if (value === null && previous !== null) void loadFromDisk();
});

// --- Rendu markdown-it (Scenario « l'aperçu n'exécute ni ne télécharge rien »)

/** markdown-it avec HTML brut désactivé : le balisage du texte est échappé,
 *  jamais interprété. Les URL `javascript:`, `data:` et `vbscript:` sont
 *  refusées par markdown-it lui-même (rendues en texte brut). */
const markdown = new MarkdownIt({ html: false });

/** Un href porte un schéma (`https:`, `mailto:`, …) : lien externe — nouvel
 *  onglet. Sans schéma : lien relatif — ouvert DANS l'IDE au clic. */
function hasUrlScheme(href: string): boolean {
  return /^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(href);
}

markdown.renderer.rules.link_open = (tokens, idx, options, _env, self) => {
  const token = tokens[idx];
  if (token !== undefined) {
    const href = token.attrGet('href');
    // `//hote/x` (relatif au protocole) est externe : jamais ouvert dans
    // l'IDE ni résolu comme chemin du dépôt.
    if (typeof href === 'string' && (hasUrlScheme(href) || href.startsWith('//'))) {
      // Lien externe : nouvel onglet, sans accès à l'opérant.
      token.attrSet('target', '_blank');
      token.attrSet('rel', 'noopener noreferrer');
    } else {
      // Lien relatif : le clic est intercepté (`onBodyClick`) et ouvre le
      // fichier visé DANS l'IDE — jamais de navigation de la page. Un chemin
      // sortant du dépôt ou une ancre seule ne fait rien.
      token.attrSet('data-preview-link', '');
    }
  }
  return self.renderToken(tokens, idx, options);
};

/** Aucune image n'est chargée : chaque `<img>` produit par markdown-it est
 *  remplacé par son texte alternatif — rien n'est jamais téléchargé. */
function replaceImages(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  for (const img of doc.querySelectorAll('img')) {
    img.replaceWith(doc.createTextNode(img.getAttribute('alt') ?? ''));
  }
  return doc.body.innerHTML;
}

/** HTML rendu du texte debouncé (images remplacées par leur texte alternatif,
 *  liens `target`/`rel` ou marqués pour l'ouverture dans l'IDE). */
const rendered = computed<string>(() => {
  if (text.value === '') return '';
  return replaceImages(markdown.render(text.value));
});

// --- Liens relatifs : ouverture DANS l'IDE ------------------------------------

/** Décode un href encodé par markdown-it (`été.md` → `%C3%A9t%C3%A9.md`,
 *  espace → `%20`) : un `%` mal formé ne fait rien lever — la valeur brute
 *  est alors conservée. Le décodage précède la résolution des `..` : une
 *  sortie du dépôt encodée (`%2e%2e/…`) ne peut pas la contourner. */
function safeDecode(href: string): string {
  try {
    return decodeURIComponent(href);
  } catch {
    return href;
  }
}

/** Résout la cible d'un lien relatif depuis le chemin prévisualisé : href
 *  décodé, segments `.`/`..` aplatis, fragment et requête retirés (seule la
 *  partie fichier est ouverte). `null` si le chemin sort du dépôt (un `..`
 *  remonte au-delà de la racine), s'il est absolu, ou s'il ne reste qu'une
 *  ancre — le clic ne fait alors rien (Scenarios « l'aperçu n'exécute ni ne
 *  télécharge rien » et « aperçu — liens encodés et liens piégés »). */
function resolveRelativeTarget(href: string): string | null {
  // Fragment et requête coupés AVANT le décodage : `a%23b.md` est un nom de fichier.
  const file = safeDecode((href.split('#')[0] ?? '').split('?')[0] ?? '');
  const trimmed = file.trim();
  if (trimmed === '' || trimmed.startsWith('/')) return null;
  const base = props.path.includes('/')
    ? props.path.slice(0, props.path.lastIndexOf('/') + 1)
    : '';
  const segments: string[] = [];
  for (const segment of `${base}${trimmed}`.split('/')) {
    if (segment === '' || segment === '.') continue;
    if (segment === '..') {
      if (segments.length === 0) return null; // Sort du dépôt.
      segments.pop();
      continue;
    }
    segments.push(segment);
  }
  return segments.length === 0 ? null : segments.join('/');
}

/** Déportation des clics de l'aperçu : un lien relatif ouvre le fichier visé
 *  DANS l'IDE (jamais de navigation de la page) ; un lien externe garde le
 *  comportement natif du navigateur (nouvel onglet, `rel` posé au rendu). */
function onBodyClick(event: MouseEvent): void {
  const target = event.target;
  if (!(target instanceof Element)) return;
  const anchor = target.closest<HTMLAnchorElement>('a[data-preview-link]');
  if (anchor === null) return;
  // Intercepté dans tous les cas — ancre seule, chemin hors dépôt ou fichier
  // valide : la page ne navigue jamais.
  event.preventDefault();
  const file = resolveRelativeTarget(anchor.getAttribute('href') ?? '');
  if (file === null) return;
  openFile(file);
}

/** Déportation du clic du milieu (`auxclick`) : un lien non externe ne doit
 *  jamais ouvrir d'onglet du navigateur — il ouvre le fichier dans l'IDE,
 *  comme le clic ordinaire. */
function onBodyAuxClick(event: MouseEvent): void {
  const target = event.target;
  if (!(target instanceof Element)) return;
  const anchor = target.closest<HTMLAnchorElement>('a[data-preview-link]');
  if (anchor === null) return;
  event.preventDefault();
  // Le clic droit passe aussi par `auxclick` : seul le milieu ouvre.
  if (event.button !== 1) return;
  const file = resolveRelativeTarget(anchor.getAttribute('href') ?? '');
  if (file !== null) openFile(file);
}

// --- Défilement conservé (Scenario « l'aperçu suit la frappe ») ---------------

/** Conteneur défilant du rendu — jamais recréé (le contenu à l'intérieur est
 *  seul à changer quand le texte suit la frappe). */
const scrollerEl = useTemplateRef<HTMLElement>('scrollerEl');

// La position est lue avant la mise à jour du contenu et réappliquée après :
// l'aperçu ne perd pas sa place pendant la frappe.
watch(rendered, () => {
  const el = scrollerEl.value;
  if (el === null) return;
  const before = el.scrollTop;
  void nextTick().then(() => {
    if (scrollerEl.value === el) el.scrollTop = before;
  });
});

onBeforeUnmount(() => {
  disposed = true;
  clearTimeout(debounceTimer);
  stopFsWatch?.();
});
</script>

<template>
  <div class="markdown-preview" data-test="markdown-preview">
    <!-- Lecture en échec sans texte vivant (éditeur fermé) : message lisible
         (Scenario « l'aperçu suit la frappe »). -->
    <div
      v-if="loadError !== null && sourceText === ''"
      class="markdown-preview__error"
      data-test="markdown-preview-error"
      role="alert"
    >
      {{ loadError }}
    </div>
    <p
      v-else-if="liveText === null && diskText === null && loadError === null"
      class="markdown-preview__loading"
      data-test="markdown-preview-loading"
      role="status"
    >
      Chargement…
    </p>
    <!-- Le HTML vient de markdown-it (`html: false` : balisage brut échappé,
         URL dangereuses refusées), avec images remplacées par leur texte
         alternatif — aucun HTML brut du texte ne peut atteindre ce nœud. Le
         clic est déporté (`onBodyClick`) : lien relatif → fichier ouvert dans
         l'IDE, jamais de navigation de la page. -->
    <div
      v-else
      ref="scrollerEl"
      class="markdown-preview__body"
      data-test="markdown-preview-body"
      @click="onBodyClick"
      @auxclick="onBodyAuxClick"
    >
      <div class="markdown-preview__content" v-html="rendered"></div>
    </div>
  </div>
</template>

<style scoped>
/* Aperçu Markdown au thème (ide.sdd : couleurs par les jetons de theme.css
   seulement). */
.markdown-preview {
  height: 100%;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.markdown-preview__body {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 10px 14px;
  font-size: 13px;
  line-height: 1.55;
  color: var(--text);
  overflow-wrap: anywhere;
}
.markdown-preview__content :deep(h1),
.markdown-preview__content :deep(h2),
.markdown-preview__content :deep(h3),
.markdown-preview__content :deep(h4) {
  margin: 12px 0 6px;
  color: var(--text);
}
.markdown-preview__content :deep(h1) {
  font-size: 20px;
}
.markdown-preview__content :deep(h2) {
  font-size: 17px;
}
.markdown-preview__content :deep(h3) {
  font-size: 15px;
}
.markdown-preview__content :deep(p) {
  margin: 6px 0;
}
.markdown-preview__content :deep(a) {
  color: var(--accent);
}
.markdown-preview__content :deep(code) {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--surface-2);
  color: var(--text);
  font-family: ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace;
  font-size: 12px;
}
.markdown-preview__content :deep(pre) {
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  overflow: auto;
}
.markdown-preview__content :deep(pre code) {
  padding: 0;
  background: none;
}
.markdown-preview__content :deep(blockquote) {
  margin: 6px 0;
  padding-left: 10px;
  border-left: 2px solid var(--border);
  color: var(--muted);
}
.markdown-preview__content :deep(table) {
  border-collapse: collapse;
}
.markdown-preview__content :deep(th),
.markdown-preview__content :deep(td) {
  padding: 3px 8px;
  border: 1px solid var(--border);
}
.markdown-preview__content :deep(hr) {
  border: none;
  border-top: 1px solid var(--border);
}
.markdown-preview__content :deep(ul),
.markdown-preview__content :deep(ol) {
  margin: 6px 0;
  padding-left: 22px;
}
/* Le reset CSS de l'application retire les marqueurs : les rétablir. */
.markdown-preview__content :deep(ul) {
  list-style: disc;
}
.markdown-preview__content :deep(ol) {
  list-style: decimal;
}
.markdown-preview__loading {
  padding: 12px;
  color: var(--muted);
  font-size: 13px;
}

.markdown-preview__error {
  padding: 12px;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>