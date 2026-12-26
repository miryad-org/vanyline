/**
 * Tests du state des documents ouverts de l'IDE (spec `ide.sdd`, section
 * « Documents (ideDocuments.ts) », Scenarios `ouvrir_un_fichier` et
 * `fermeture_d_un_document_modifie`, plus le modèle « Espace de travail à
 * onglets (0.1.1) » — lot IDE-A : kinds, groupes, déplacement,
 * réordonnancement).
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useIdeDocuments } from './ideDocuments';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('Scenario ouvrir_un_fichier (ide.sdd)', () => {
  it('deux appels sur src/main.rs puis Cargo.toml : deux documents (main.rs une seule fois), le dernier actif', () => {
    const docs = useIdeDocuments();
    docs.openEditor('src/main.rs');
    docs.openEditor('src/main.rs');
    docs.openEditor('Cargo.toml');

    expect(docs.documents.value).toHaveLength(2);
    expect(docs.documents.value.map((d) => d.id)).toEqual([
      'editor:src/main.rs',
      'editor:Cargo.toml',
    ]);
    expect(docs.activeId.value).toBe('editor:Cargo.toml');
    expect(docs.active.value?.id).toBe('editor:Cargo.toml');
  });

  it("fermer les deux documents ramène l'état vide", () => {
    const docs = useIdeDocuments();
    docs.openEditor('src/main.rs');
    docs.openEditor('Cargo.toml');

    expect(docs.close('editor:Cargo.toml')).toBe(true);
    expect(docs.close('editor:src/main.rs')).toBe(true);

    expect(docs.documents.value).toEqual([]);
    expect(docs.activeId.value).toBeNull();
  });
});

describe('titres des documents', () => {
  it("éditeur : nom de base (dernier segment après /)", () => {
    const docs = useIdeDocuments();
    docs.openEditor('src/main.rs');
    expect(docs.documents.value[0]?.title).toBe('main.rs');
    docs.openEditor('Cargo.toml');
    expect(docs.documents.value[1]?.title).toBe('Cargo.toml');
  });

  it('diff : Diff · <nom>', () => {
    const docs = useIdeDocuments();
    docs.openDiff('src/main.rs');
    expect(docs.documents.value[0]?.title).toBe('Diff · main.rs');
  });
});

describe('open crée ou active, jamais de doublon', () => {
  it("rouvrir un éditeur déjà ouvert l'active sans créer de doublon", () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('a.rs');

    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:a.rs', 'editor:b.rs']);
    expect(docs.activeId.value).toBe('editor:a.rs');
  });

  it('rouvrir une diff du même chemin avec un autre staged met à jour staged, sans doublon', () => {
    const docs = useIdeDocuments();
    docs.openDiff('src/main.rs', true);
    docs.openDiff('src/main.rs', false);

    expect(docs.documents.value).toHaveLength(1);
    expect(docs.documents.value[0]?.staged).toBe(false);
    expect(docs.activeId.value).toBe('diff:src/main.rs');
  });
});

describe('close : voisin activé', () => {
  it("ferme l'actif : le voisin précédent est activé", () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');

    expect(docs.close('editor:c.rs')).toBe(true);
    expect(docs.activeId.value).toBe('editor:b.rs');
  });

  it('ferme le premier document : le suivant est activé', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.activate('editor:a.rs');

    expect(docs.close('editor:a.rs')).toBe(true);
    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:b.rs']);
    expect(docs.activeId.value).toBe('editor:b.rs');
  });

  it("ferme un document non actif : l'actif ne change pas", () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');
    docs.activate('editor:a.rs');

    expect(docs.close('editor:b.rs')).toBe(true);
    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:a.rs', 'editor:c.rs']);
    expect(docs.activeId.value).toBe('editor:a.rs');
  });

  it('ferme un id inconnu : false, rien ne change', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');

    expect(docs.close('editor:inconnu.rs')).toBe(false);
    expect(docs.documents.value).toHaveLength(1);
    expect(docs.activeId.value).toBe('editor:a.rs');
  });
});

describe('Scenario fermeture_d_un_document_modifie (ide.sdd)', () => {
  it("document modifié et confirm refusé : l'onglet reste, confirm reçoit le message du contrat", () => {
    const confirm = vi.fn(() => false);
    const docs = useIdeDocuments({ confirm });
    docs.openEditor('src/main.rs');
    docs.setDirty('editor:src/main.rs', true);

    expect(docs.close('editor:src/main.rs')).toBe(false);
    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:src/main.rs']);
    expect(docs.activeId.value).toBe('editor:src/main.rs');
    expect(confirm).toHaveBeenCalledTimes(1);
    // Le `confirm` injecté reçoit le TITRE ; c'est le confirm par défaut qui
    // construit le message complet pour window.confirm (test ci-dessous).
    expect(confirm).toHaveBeenCalledWith('main.rs');
  });

  it('document modifié et confirm accepté : fermé, état dirty retiré', () => {
    const confirm = vi.fn(() => true);
    const docs = useIdeDocuments({ confirm });
    docs.openEditor('src/main.rs');
    docs.setDirty('editor:src/main.rs', true);

    expect(docs.close('editor:src/main.rs')).toBe(true);
    expect(docs.documents.value).toEqual([]);
    expect(docs.isDirty('editor:src/main.rs')).toBe(false);
  });

  it('document non modifié : fermé sans confirmation', () => {
    const confirm = vi.fn(() => false);
    const docs = useIdeDocuments({ confirm });
    docs.openEditor('src/main.rs');

    expect(docs.close('editor:src/main.rs')).toBe(true);
    expect(confirm).not.toHaveBeenCalled();
  });

  it('confirm par défaut : window.confirm avec le message du contrat', () => {
    const spy = vi.spyOn(window, 'confirm').mockReturnValue(true);
    const docs = useIdeDocuments();
    docs.openEditor('src/main.rs');
    docs.setDirty('editor:src/main.rs', true);

    expect(docs.close('editor:src/main.rs')).toBe(true);
    expect(spy).toHaveBeenCalledWith(
      'main.rs a des modifications non enregistrées. Fermer quand même ?',
    );
  });
});

describe('closeOthers / closeAll', () => {
  it("closeOthers ne garde que le document demandé et l'active", () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');

    docs.closeOthers('editor:b.rs');

    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:b.rs']);
    expect(docs.activeId.value).toBe('editor:b.rs');
  });

  it('closeAll avec un document modifié refusé : les autres sont fermés, le refusé reste', () => {
    const confirm = vi.fn(() => false);
    const docs = useIdeDocuments({ confirm });
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');
    docs.setDirty('editor:b.rs', true);

    docs.closeAll();

    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:b.rs']);
    expect(docs.activeId.value).toBe('editor:b.rs');
  });
});

describe('closeByPath', () => {
  it("ferme l'éditeur et la diff du chemin, sans confirmation, et active le voisin", () => {
    const confirm = vi.fn(() => true);
    const docs = useIdeDocuments({ confirm });
    docs.openEditor('src/main.rs');
    docs.openDiff('src/main.rs');
    docs.openEditor('Cargo.toml');
    docs.activate('diff:src/main.rs');
    // La diff est modifiée, mais closeByPath ne demande jamais : le fichier n'existe plus.
    docs.setDirty('diff:src/main.rs', true);

    docs.closeByPath('src/main.rs');

    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:Cargo.toml']);
    expect(docs.activeId.value).toBe('editor:Cargo.toml');
    expect(confirm).not.toHaveBeenCalled();
  });

  it('closeByPath sur un chemin inconnu : rien ne change', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');

    docs.closeByPath('inconnu.rs');

    expect(docs.documents.value).toHaveLength(1);
    expect(docs.activeId.value).toBe('editor:a.rs');
  });
});

describe('état modifié', () => {
  it('isDirty faux par défaut, setDirty pose puis retire', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');

    expect(docs.isDirty('editor:a.rs')).toBe(false);
    docs.setDirty('editor:a.rs', true);
    expect(docs.isDirty('editor:a.rs')).toBe(true);
    docs.setDirty('editor:a.rs', false);
    expect(docs.isDirty('editor:a.rs')).toBe(false);
  });

  it("fermer un document modifié retire son état dirty", () => {
    const docs = useIdeDocuments({ confirm: () => true });
    docs.openEditor('a.rs');
    docs.setDirty('editor:a.rs', true);

    docs.close('editor:a.rs');

    expect(docs.isDirty('editor:a.rs')).toBe(false);
  });
});

// ---------------------------------------------------------------------------
// Lot IDE-A (0.1.1) — modèle « Espace de travail à onglets » de ide.sdd :
// kinds, emplacement (groupes gauche/droit du centre, panneau inférieur),
// déplacement, réordonnancement. Scenarios couverts : `scinder et fermer le
// groupe`, `réordonner`, `ouvrir une ressource dans un onglet`,
// `santé du code en onglet`, `un terminal monte dans l'éditeur sans
// redémarrer` (partie modèle : le Teleport « même instance » relève du lot
// IDE-B).
// ---------------------------------------------------------------------------

describe('kinds, identifiants et emplacement (paragraphe 0.1.1)', () => {
  it("chaque kind de ressource porte l'identifiant <kind>:<clé>, sans doublon", () => {
    const docs = useIdeDocuments();
    docs.openMemory('mem-1');
    docs.openMemory('mem-1'); // jamais de doublon
    docs.openArtifact('art-1');
    docs.openWorkflow('wf-1');
    docs.openRun('run-1');
    docs.openHealth('demo/base');
    docs.openTerminal('1');

    const ids = docs.documents.value.map((d) => d.id);
    expect(ids).toEqual([
      'memory:mem-1',
      'artifact:art-1',
      'workflow:wf-1',
      'run:run-1',
      'health:demo/base',
      'terminal:1',
    ]);
    expect(new Set(ids).size).toBe(ids.length);
    expect(docs.documents.value.map((d) => d.kind)).toEqual([
      'memory',
      'artifact',
      'workflow',
      'run',
      'health',
      'terminal',
    ]);
  });

  it('les ressources ouvrent dans le dernier groupe utilisé (gauche par défaut), les terminaux dans le panneau inférieur', () => {
    const docs = useIdeDocuments();
    docs.openMemory('mem-1');
    docs.openTerminal('1');

    expect(docs.documentsIn('left').value.map((d) => d.id)).toEqual(['memory:mem-1']);
    expect(docs.documentsIn('bottom').value.map((d) => d.id)).toEqual(['terminal:1']);
    expect(docs.documentsIn('right').value).toEqual([]);
  });
});

describe('Scenario ouvrir une ressource dans un onglet (modèle)', () => {
  it('une mémoire choisie puis choisie de nouveau : un seul onglet d\'édition, actif', () => {
    const docs = useIdeDocuments();
    docs.openMemory('mem-1');
    docs.openMemory('mem-1');

    expect(docs.documents.value.filter((d) => d.kind === 'memory')).toHaveLength(1);
    expect(docs.activeId.value).toBe('memory:mem-1');
    expect(docs.active.value?.id).toBe('memory:mem-1');
  });

  it('un artefact, un workflow et un run s\'ouvrent de même dans des onglets', () => {
    const docs = useIdeDocuments();
    docs.openArtifact('art-1');
    docs.openWorkflow('wf-1');
    docs.openRun('run-1');

    expect(docs.documents.value.map((d) => d.id)).toEqual([
      'artifact:art-1',
      'workflow:wf-1',
      'run:run-1',
    ]);
    expect(docs.activeId.value).toBe('run:run-1');

    // Rouvert : un seul onglet, il redevient actif (jamais de doublon).
    docs.openArtifact('art-1');
    expect(docs.documents.value.filter((d) => d.kind === 'artifact')).toHaveLength(1);
    expect(docs.activeId.value).toBe('artifact:art-1');
  });
});

describe('Scenario santé du code en onglet (modèle)', () => {
  it('« Santé du code » ouvre un onglet health ; le rouvrir active l\'onglet existant', () => {
    const docs = useIdeDocuments();
    docs.openHealth('demo/base');

    expect(docs.documents.value).toHaveLength(1);
    expect(docs.documents.value[0]).toMatchObject({
      id: 'health:demo/base',
      kind: 'health',
      group: 'left',
    });
    expect(docs.activeId.value).toBe('health:demo/base');

    docs.openEditor('a.rs');
    docs.openHealth('demo/base');

    expect(docs.documents.value.filter((d) => d.kind === 'health')).toHaveLength(1);
    expect(docs.activeId.value).toBe('health:demo/base');
  });
});

describe('Scenario scinder et fermer le groupe (modèle)', () => {
  it('déplacer un onglet à droite crée le groupe droit, chacun avec son document actif', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');

    docs.moveTo('editor:b.rs', 'right');

    expect(docs.documentsIn('left').value.map((d) => d.id)).toEqual(['editor:a.rs']);
    expect(docs.documentsIn('right').value.map((d) => d.id)).toEqual(['editor:b.rs']);
    expect(docs.activeIdIn('left').value).toBe('editor:a.rs');
    expect(docs.activeIdIn('right').value).toBe('editor:b.rs');
    // Le groupe droit est le dernier groupe utilisé : il reçoit les ouvertures.
    expect(docs.activeId.value).toBe('editor:b.rs');
    expect(docs.targetGroup.value).toBe('right');
  });

  it('fermer le dernier onglet du groupe droit le retire', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.moveTo('editor:b.rs', 'right');

    expect(docs.close('editor:b.rs')).toBe(true);

    expect(docs.documentsIn('right').value).toEqual([]);
    expect(docs.documentsIn('left').value.map((d) => d.id)).toEqual(['editor:a.rs']);
    expect(docs.activeId.value).toBe('editor:a.rs');
    expect(docs.targetGroup.value).toBe('left');
  });

  it('le groupe droit n\'existe que s\'il a un onglet', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    expect(docs.documentsIn('right').value).toEqual([]);

    docs.openEditor('b.rs');
    docs.moveTo('editor:b.rs', 'right');
    expect(docs.documentsIn('right').value).toHaveLength(1);

    docs.close('editor:b.rs');
    expect(docs.documentsIn('right').value).toEqual([]);
  });
});

describe('Scenario réordonner (modèle)', () => {
  it('c déplacé vers la gauche deux fois : ordre c, a, b ; le document actif ne change pas', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');
    expect(docs.activeId.value).toBe('editor:c.rs');

    docs.moveTo('editor:c.rs', 'left', 1);
    expect(docs.documents.value.map((d) => d.id)).toEqual([
      'editor:a.rs',
      'editor:c.rs',
      'editor:b.rs',
    ]);

    docs.moveTo('editor:c.rs', 'left', 0);
    expect(docs.documents.value.map((d) => d.id)).toEqual([
      'editor:c.rs',
      'editor:a.rs',
      'editor:b.rs',
    ]);
    expect(docs.activeId.value).toBe('editor:c.rs');
  });

  it('c glissé avant a : ordre c, a, b ; le document actif ne change pas', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');

    docs.moveTo('editor:c.rs', 'left', 0);

    expect(docs.documents.value.map((d) => d.id)).toEqual([
      'editor:c.rs',
      'editor:a.rs',
      'editor:b.rs',
    ]);
    expect(docs.activeId.value).toBe('editor:c.rs');
  });

  it('réordonner un onglet non actif ne change pas le document actif', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');
    docs.activate('editor:a.rs');

    docs.moveTo('editor:c.rs', 'left', 0);

    expect(docs.documents.value.map((d) => d.id)).toEqual([
      'editor:c.rs',
      'editor:a.rs',
      'editor:b.rs',
    ]);
    expect(docs.activeId.value).toBe('editor:a.rs');
  });
});

describe('le dernier groupe utilisé reçoit les ouvertures', () => {
  it('après un déplacement vers la droite, les ouvertures vont au groupe droit', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.moveTo('editor:b.rs', 'right');

    docs.openEditor('c.rs');

    expect(docs.documentsIn('right').value.map((d) => d.id)).toEqual([
      'editor:b.rs',
      'editor:c.rs',
    ]);
    expect(docs.documentsIn('left').value.map((d) => d.id)).toEqual(['editor:a.rs']);
    expect(docs.activeId.value).toBe('editor:c.rs');
  });

  it('activer un document de l\'autre groupe en fait le dernier groupe utilisé', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.moveTo('editor:b.rs', 'right');
    expect(docs.targetGroup.value).toBe('right');

    docs.activate('editor:a.rs');

    expect(docs.targetGroup.value).toBe('left');
    expect(docs.activeId.value).toBe('editor:a.rs');
    expect(docs.activeIdIn('left').value).toBe('editor:a.rs');
    expect(docs.activeIdIn('right').value).toBe('editor:b.rs');
  });

  it('fermer l\'actif d\'un groupe active le voisin du même groupe', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openEditor('b.rs');
    docs.openEditor('c.rs');
    docs.moveTo('editor:b.rs', 'right');
    docs.openEditor('d.rs'); // va au groupe droit (dernier utilisé)
    docs.activate('editor:c.rs'); // retour au groupe gauche

    expect(docs.close('editor:c.rs')).toBe(true);

    expect(docs.activeIdIn('left').value).toBe('editor:a.rs');
  });
});

describe("Scenario un terminal monte dans l'éditeur sans redémarrer (modèle)", () => {
  it('un terminal se glisse du panneau inférieur vers un groupe et inversement', () => {
    const docs = useIdeDocuments();
    docs.openTerminal('1');
    expect(docs.documentsIn('bottom').value.map((d) => d.id)).toEqual(['terminal:1']);

    docs.moveTo('terminal:1', 'left');
    expect(docs.documentsIn('bottom').value).toEqual([]);
    expect(docs.documentsIn('left').value.map((d) => d.id)).toEqual(['terminal:1']);
    expect(docs.activeId.value).toBe('terminal:1');

    docs.moveTo('terminal:1', 'bottom');
    expect(docs.documentsIn('left').value).toEqual([]);
    expect(docs.documentsIn('bottom').value.map((d) => d.id)).toEqual(['terminal:1']);
  });

  it('le déplacement ne recrée pas le document : même identifiant, état « modifié » conservé', () => {
    const docs = useIdeDocuments();
    docs.openTerminal('1');
    docs.setDirty('terminal:1', true);

    docs.moveTo('terminal:1', 'left');
    docs.moveTo('terminal:1', 'bottom');

    expect(docs.documents.value.map((d) => d.id)).toEqual(['terminal:1']);
    expect(docs.isDirty('terminal:1')).toBe(true);
  });

  it('seul un terminal peut aller dans le panneau inférieur', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');

    docs.moveTo('editor:a.rs', 'bottom');

    expect(docs.documentsIn('bottom').value).toEqual([]);
    expect(docs.documents.value[0]?.group).toBe('left');
  });

  it('le panneau inférieur garde la possibilité d\'ouvrir un terminal', () => {
    const docs = useIdeDocuments();
    docs.openTerminal('1');
    docs.moveTo('terminal:1', 'left');

    docs.openTerminal('2');

    expect(docs.documentsIn('bottom').value.map((d) => d.id)).toEqual(['terminal:2']);
    expect(docs.documentsIn('left').value.map((d) => d.id)).toEqual(['terminal:1']);
  });

  it('un terminal quittant un groupe où il était actif rend l\'actif au voisin du groupe', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');
    docs.openTerminal('1');
    docs.moveTo('terminal:1', 'left');
    expect(docs.activeId.value).toBe('terminal:1');

    docs.moveTo('terminal:1', 'bottom');

    expect(docs.activeIdIn('left').value).toBe('editor:a.rs');
  });

  it('un id inconnu ou une cible interdite : moveTo sans effet', () => {
    const docs = useIdeDocuments();
    docs.openEditor('a.rs');

    docs.moveTo('editor:inconnu.rs', 'right');
    docs.moveTo('editor:a.rs', 'bottom');

    expect(docs.documents.value.map((d) => d.id)).toEqual(['editor:a.rs']);
    expect(docs.documents.value[0]?.group).toBe('left');
    expect(docs.targetGroup.value).toBe('left');
  });
});

// Scenario « le titre suit un renommage » (ide.sdd) : l'enregistrement réussi
// d'une mémoire renomme son onglet — IdeShell appelle `setTitle` sur le
// document `memory:<clé>` (le titre vit dans `ideDocuments.ts`).
describe('setTitle (ide.sdd, Scenario « le titre suit un renommage »)', () => {
  it('renomme le document ouvert ; un id inconnu est sans effet', () => {
    const docs = useIdeDocuments();
    docs.openMemory('m-1', 'Ancien titre');
    expect(docs.documents.value[0]?.title).toBe('Ancien titre');

    docs.setTitle('memory:m-1', 'Nouveau titre');
    expect(docs.documents.value[0]?.title).toBe('Nouveau titre');

    docs.setTitle('memory:inconnu', 'Sans effet');
    expect(docs.documents.value).toHaveLength(1);
    expect(docs.documents.value[0]?.title).toBe('Nouveau titre');
  });
});