/**
 * Tests du state des documents ouverts de l'IDE (spec `ide.sdd`, section
 * « Documents (ideDocuments.ts) », Scenarios `ouvrir_un_fichier` et
 * `fermeture_d_un_document_modifie`).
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