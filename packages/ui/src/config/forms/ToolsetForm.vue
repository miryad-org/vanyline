<script setup lang="ts">
import { computed, inject, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { EditorView } from 'codemirror';
import { StreamLanguage } from '@codemirror/language';
import type { StreamParser, StringStream } from '@codemirror/language';
import type { Extension } from '@codemirror/state';
import { useResourceRepo } from '../resourceRepo';
import type { ResourceName } from '../resourceRepo';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';

/** Contrat : `ToolsetForm.sdd` — formulaire de la ressource `lymaille_toolsets /
 *  lymaille_catalog_toolsets`. Source ACTIVE et BROUILLON distincts (`lymaille#DEC-18`) : le
 *  formulaire écrit le brouillon ; « Activer » appelle `POST /api/v1/lymaille/toolsets/{name}/
 *  activate`, « Abandonner le brouillon » `DELETE …/draft`. La source Rhai est affichée dans un
 *  éditeur de code et n'est JAMAIS exécutée ni évaluée côté interface. */

const props = withDefaults(
  defineProps<{
    row?: Record<string, unknown> | null;
    /** Espace d'une création (`ToolsetForm.sdd` `Handles`) : `catalog` vise la ressource de
     *  catalogue et impose un identifiant `G_…`, `private` (défaut) le refuse. En
     *  modification, l'espace est celui de la ligne. */
    space?: 'private' | 'catalog';
  }>(),
  { space: 'private' },
);
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Port de coloration fourni par l'hôte (`chatRender.sdd`, même port que
 *  `ChatCodeBlock`) : la source du toolset est colorée comme le reste de l'interface
 *  (`ToolsetForm.sdd`, Must « Libellé et coloration de la source »). Port absent : le
 *  mode `StreamLanguage` Rhai de repli du formulaire, sans erreur. */
interface CodeHighlighterPort {
  language(fence: string): Extension | null;
  theme: Extension;
}

const highlighter = inject<CodeHighlighterPort | null>('vanyline.codeHighlighter', null);

/** Mode Rhai (StreamLanguage) — coloration seule, jamais d'exécution : mots-clés, commentaires,
 *  chaînes `"` et backtick, nombres, identifiants. */
interface RhaiState {
  inBlockComment: boolean;
  inRawString: boolean;
}

const RHAI_KEYWORDS = new Set([
  'let', 'fn', 'if', 'else', 'while', 'loop', 'for', 'in', 'return', 'true', 'false',
]);

const rhaiMode: StreamParser<RhaiState> = {
  startState(): RhaiState {
    return { inBlockComment: false, inRawString: false };
  },
  token(stream: StringStream, state: RhaiState): string | null {
    if (state.inBlockComment) {
      if (stream.skipTo('*/')) {
        stream.next();
        stream.next();
        state.inBlockComment = false;
      } else {
        stream.skipToEnd();
      }
      return 'comment';
    }
    if (state.inRawString) {
      if (stream.skipTo('`')) {
        stream.next();
        state.inRawString = false;
      } else {
        stream.skipToEnd();
      }
      return 'string';
    }
    if (stream.eatSpace()) return null;
    if (stream.match('//')) {
      stream.skipToEnd();
      return 'comment';
    }
    if (stream.match('/*')) {
      state.inBlockComment = true;
      if (stream.skipTo('*/')) {
        stream.next();
        stream.next();
        state.inBlockComment = false;
      } else {
        stream.skipToEnd();
      }
      return 'comment';
    }
    if (stream.match('"')) {
      while (!stream.eol()) {
        const ch = stream.next();
        if (ch === '\\') stream.next();
        else if (ch === '"') break;
      }
      return 'string';
    }
    if (stream.match('`')) {
      if (stream.skipTo('`')) {
        stream.next();
        state.inRawString = false;
      } else {
        stream.skipToEnd();
        state.inRawString = true;
      }
      return 'string';
    }
    if (stream.eat(/[0-9]/)) {
      stream.eatWhile(/[0-9a-fA-FxX._]/);
      return 'number';
    }
    if (stream.eat(/[A-Za-z_]/)) {
      stream.eatWhile(/[A-Za-z0-9_]/);
      return RHAI_KEYWORDS.has(stream.current()) ? 'keyword' : 'variableName';
    }
    if (stream.eat(/[()[\]{},;.]/)) return 'punctuation';
    stream.next();
    return 'operator';
  },
};

function refusalMessage(e: unknown): string {
  const err = e as { status?: number; code?: string; message?: string } | null;
  if (err?.status === 403) return `Droits insuffisants — ${err.message ?? 'refusé par le serveur'}`;
  const code = err?.code ? `${err.code} : ` : '';
  return `${code}${err?.message ?? String(e)}`;
}

function formatJson(value: unknown): string {
  if (value === undefined || value === null) return '';
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return '';
  }
}

function parseJsonObject(text: string, field: string): { ok: true; value?: Record<string, unknown> } | { ok: false } {
  const trimmed = text.trim();
  if (trimmed === '') return { ok: true, value: undefined };
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      error.value = `${field} : un objet JSON est attendu.`;
      return { ok: false };
    }
    return { ok: true, value: parsed as Record<string, unknown> };
  } catch {
    error.value = `${field} : JSON invalide.`;
    return { ok: false };
  }
}

function splitList(text: string): string[] {
  return text
    .split(/[,\s]+/)
    .map((part) => part.trim())
    .filter((part) => part !== '');
}

/** La version éditée : le brouillon s'il existe, sinon la version active. */
const version0 = (props.row?.draft ?? props.row?.active ?? {}) as Record<string, unknown>;
const skills0 = (version0.skills ?? {}) as Record<string, Record<string, unknown>>;

const name = ref(String(version0.name ?? props.row?.toolset_id ?? ''));
const description = ref(String(version0.description ?? ''));
const version = ref(String(version0.version ?? props.row?.version ?? ''));
/** Source Rhai : affichée, jamais exécutée. Exposé pour les tests (l'éditeur est piloté par ce
 *  modèle). */
const sourceText = ref(String(version0.source ?? ''));
const paramsText = ref(formatJson(version0.params));
const rolesText = ref(formatJson(version0.roles));
const requirementsText = ref(formatJson(version0.requirements));
const dependenciesText = ref(
  Array.isArray(version0.dependencies) ? (version0.dependencies as string[]).join(', ') : '',
);

/** Une entrée de skill éditée dans le formulaire (les skills n'ont pas d'écran propre). Les clés
 *  non éditées (`license`, `compatibility`, `metadata`, `annexes`) sont préservées. */
interface SkillDraft {
  key: number;
  name: string;
  description: string;
  body: string;
  original?: Record<string, unknown>;
}

let nextSkillKey = 0;

const skills = ref<SkillDraft[]>(
  Object.entries(skills0).map(([key, skill]) => ({
    key: nextSkillKey++,
    name: String(skill.name ?? key),
    description: String(skill.description ?? ''),
    body: String(skill.body ?? ''),
    original: skill,
  })),
);

const error = ref<string | null>(null);
/** Retour d'activation : la réussite est affichée avec la version (`ToolsetForm.sdd`). */
const activationResult = ref<{ name: string; version: string; previous_version: string | null } | null>(null);
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

/** Snapshot des champs éditables : sert à détecter une modification non enregistrée
 *  (`ToolsetForm.sdd` `Handles` — « Activer » reste inactif tant qu'une modification
 *  n'est pas enregistrée, n'importe quel champ, source CodeMirror comprise). */
function formSnapshot(): string {
  return JSON.stringify({
    name: name.value,
    description: description.value,
    version: version.value,
    source: sourceText.value,
    params: paramsText.value,
    roles: rolesText.value,
    requirements: requirementsText.value,
    dependencies: dependenciesText.value,
    skills: skills.value.map((skill) => [skill.name, skill.description, skill.body]),
  });
}

/** État enregistré côté serveur : la ligne d'origine, puis la dernière
 *  enregistrement réussi. Toute divergence avec ce snapshot est une saisie non
 *  enregistrée. */
const savedSnapshot = ref(formSnapshot());

/** Modification non enregistrée : tout écart avec le dernier état enregistré. */
const dirty = computed(() => formSnapshot() !== savedSnapshot.value);

/** Ligne enregistrée : activation et abandon du brouillon touchent le toolset du serveur ;
 *  le nom est figé en modification (`ToolsetForm.sdd` `Handles`). */
const registered = computed(() => initialRow.value !== null);

/** Nom du toolset pour les actions du serveur (brouillon puis activation). */
function toolsetName(): string {
  const row = initialRow.value;
  if (row !== null && typeof row.toolset_id === 'string') return row.toolset_id;
  return name.value;
}

// --- Éditeur de code (CodeMirror 6) : affiche la source, ne l'exécute jamais. ---

const editorHost = ref<HTMLElement | null>(null);
let view: EditorView | null = null;

onMounted(() => {
  if (editorHost.value === null) return;
  // Coloration : le port hôte s'il existe (langue `rhai` + thème), sinon le mode
  // `StreamLanguage` Rhai de repli du formulaire (`ToolsetForm.sdd`, Must).
  const extensions: Extension[] = [];
  if (highlighter !== null) {
    const language = highlighter.language('rhai');
    if (language !== null) extensions.push(language);
    extensions.push(highlighter.theme);
  } else {
    extensions.push(StreamLanguage.define(rhaiMode));
  }
  extensions.push(
    EditorView.updateListener.of((update) => {
      if (update.docChanged) sourceText.value = update.state.doc.toString();
    }),
  );
  view = new EditorView({
    doc: sourceText.value,
    extensions,
    parent: editorHost.value,
  });
});

onBeforeUnmount(() => {
  view?.destroy();
  view = null;
});

// Toute modification externe du modèle (tests, rechargement) est reportée dans l'éditeur.
watch(sourceText, (next) => {
  if (view !== null && view.state.doc.toString() !== next) {
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: next } });
  }
});

function addSkill(): void {
  skills.value = [...skills.value, { key: nextSkillKey++, name: '', description: '', body: '' }];
}

function removeSkill(key: number): void {
  skills.value = skills.value.filter((skill) => skill.key !== key);
}

/** Toolset complet (`lymaille::Toolset`) reconstruit depuis le formulaire. */
function buildEditedToolset(): Record<string, unknown> | null {
  const params = parseJsonObject(paramsText.value, 'params');
  const roles = parseJsonObject(rolesText.value, 'roles');
  const requirements = parseJsonObject(requirementsText.value, 'requirements');
  if (!params.ok || !roles.ok || !requirements.ok) return null;

  const skillMap: Record<string, unknown> = {};
  for (const skill of skills.value) {
    if (skill.name === '') continue;
    skillMap[skill.name] =
      skill.original !== undefined
        ? { ...skill.original, name: skill.name, description: skill.description, body: skill.body }
        : {
            name: skill.name,
            description: skill.description,
            body: skill.body,
            license: null,
            compatibility: null,
            metadata: {},
            annexes: {},
          };
  }

  return {
    name: name.value,
    description: description.value,
    version: version.value,
    source: sourceText.value,
    skills: skillMap,
    requirements: requirements.value ?? {},
    params: params.value ?? {},
    roles: roles.value ?? {},
    dependencies: splitList(dependenciesText.value),
  };
}

async function save(): Promise<void> {
  error.value = null;
  const edited = buildEditedToolset();
  if (edited === null) return;
  // Création : `catalog` impose un identifiant `G_…`, `private` le refuse avec un
  // message avant l'envoi (ToolsetForm.sdd `Handles`).
  if (initialRow.value === null) {
    const prefixed = name.value.startsWith('G_');
    if (catalog.value && !prefixed) {
      error.value = 'Nom : un toolset du catalogue porte le préfixe `G_` (ex. G_ops).';
      return;
    }
    if (!catalog.value && prefixed) {
      error.value = 'Nom : un toolset privé ne porte pas le préfixe `G_` (réservé au catalogue).';
      return;
    }
  }
  try {
    const row = initialRow.value;
    if (row !== null) {
      // Le formulaire écrit le BROUILLON (DEC-18) ; l'activation est une action séparée.
      const saved = (await repo.update(resource.value, row.id as number, { draft: edited })) as Record<string, unknown>;
      initialRow.value = saved;
      savedSnapshot.value = formSnapshot();
      emit('saved', saved);
    } else {
      const saved = (await repo.create(resource.value, { draft: edited })) as Record<string, unknown>;
      initialRow.value = saved;
      savedSnapshot.value = formSnapshot();
      emit('saved', saved);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}

/** Entrée du catalogue : identifiant préfixé `G_` en modification ; pour une création,
 *  c'est l'espace choisi dans la liste (prop `space`) qui vise le catalogue. */
const catalog = computed(() =>
  initialRow.value !== null
    ? typeof initialRow.value.toolset_id === 'string' && initialRow.value.toolset_id.startsWith('G_')
    : props.space === 'catalog',
);

const resource = computed<ResourceName>(() =>
  catalog.value ? 'lymaille_catalog_toolsets' : 'lymaille_toolsets',
);

/** Active le brouillon (`POST …/toolsets/{name}/activate`) : la réussite est
 *  affichée avec la version (`ToolsetForm.sdd` `Handles`). Refusé tant qu'une
 *  modification n'est pas enregistrée — l'activation publie le brouillon du
 *  serveur, jamais la saisie courante. */
async function activate(): Promise<void> {
  if (!registered.value || dirty.value) return;
  error.value = null;
  activationResult.value = null;
  try {
    const result = await repo.activateToolset(toolsetName());
    activationResult.value = {
      name: result.name,
      version: result.version,
      previous_version: result.previous_version ?? null,
    };
  } catch (e) {
    error.value = refusalMessage(e);
  }
}

/** Abandonne le brouillon (`DELETE …/draft` ; 404 sans brouillon, présenté tel quel). */
async function discardDraft(): Promise<void> {
  error.value = null;
  activationResult.value = null;
  try {
    await repo.discardToolsetDraft(toolsetName());
  } catch (e) {
    error.value = refusalMessage(e);
  }
}

defineExpose({ sourceText });
</script>

<template>
  <form class="toolset-form" @submit.prevent="save">
    <ErrorCard v-if="error" :message="error" />

    <Field label="Nom">
      <input id="toolset-name" v-model="name" class="field-input" type="text" :readonly="registered" placeholder="mon-toolset (ou G_… pour le catalogue)" />
    </Field>
    <p v-if="registered" class="hint">Le nom d'un toolset ne change pas après la création (refusé par le serveur).</p>

    <Field label="Description">
      <input id="toolset-description" v-model="description" class="field-input" type="text" />
    </Field>

    <Field label="Version">
      <input id="toolset-version" v-model="version" class="field-input" type="text" placeholder="1.0.0" />
    </Field>

    <Field label="Source" top-align>
      <div ref="editorHost" data-testid="source-editor" class="source-editor" />
    </Field>

    <Field label="Skills (sans écran propre)" top-align>
      <div v-for="(skill, index) in skills" :key="skill.key" class="skill-block">
        <input :id="`skill-name-${index}`" v-model="skill.name" class="field-input" type="text" placeholder="nom du skill" />
        <input :id="`skill-desc-${index}`" v-model="skill.description" class="field-input" type="text" placeholder="description" />
        <textarea :id="`skill-body-${index}`" v-model="skill.body" class="field-input" rows="3" placeholder="corps markdown" />
        <button type="button" :data-testid="`skill-remove-${index}`" class="btn btn-delete" @click="removeSkill(skill.key)">
          Retirer
        </button>
      </div>
      <button type="button" data-testid="skill-add" class="btn" @click="addSkill">Ajouter un skill</button>
    </Field>

    <Field label="Params (JSON)" top-align>
      <textarea id="toolset-params" v-model="paramsText" class="field-input" rows="3" />
    </Field>

    <Field label="Roles MCP (JSON)" top-align>
      <textarea id="toolset-roles" v-model="rolesText" class="field-input" rows="3" />
    </Field>

    <Field label="Requirements (JSON)" top-align>
      <textarea id="toolset-requirements" v-model="requirementsText" class="field-input" rows="3" />
    </Field>

    <Field label="Dépendances">
      <input id="toolset-dependencies" v-model="dependenciesText" class="field-input" type="text" placeholder="noms séparés par des virgules" />
    </Field>

    <div class="actions">
      <button type="submit" class="btn btn-create">Enregistrer</button>
      <button type="button" data-testid="activate" class="btn" :disabled="!registered || dirty" @click="activate">Activer</button>
      <button type="button" data-testid="discard-draft" class="btn" :disabled="!registered" @click="discardDraft">
        Abandonner le brouillon
      </button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>
    <p v-if="activationResult" data-testid="activation-result" class="hint" role="status">
      Brouillon activé : version {{ activationResult.version }}
      <template v-if="activationResult.previous_version !== null">(précédente : {{ activationResult.previous_version }})</template>.
    </p>
    <p class="hint">
      Le formulaire écrit le brouillon ; « Activer » le pose comme version active
      (`POST …/toolsets/{name}/activate`). La source n'est jamais exécutée côté interface.
    </p>
  </form>
</template>

<style scoped>
.toolset-form {
  max-width: 760px;
}
.hint {
  font-size: 12px;
  color: #6a7185;
  margin: 4px 0 12px;
}
.source-editor {
  width: 100%;
  min-height: 220px;
  border: 1px solid #1c1c2a;
  border-radius: 8px;
  overflow: hidden;
}
.skill-block {
  display: grid;
  gap: 6px;
  border: 1px solid #1c1c2a;
  border-radius: 8px;
  padding: 8px;
  margin-bottom: 8px;
}
.actions {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
</style>