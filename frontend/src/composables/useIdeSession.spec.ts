import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  clearIdeActions,
  registerIdeActions,
  useIdeSession,
} from './useIdeSession';

describe('useIdeSession', () => {
  beforeEach(() => {
    clearIdeActions();
  });

  afterEach(() => {
    clearIdeActions();
  });

  it('registerIdeActions fusionne au lieu de remplacer', () => {
    registerIdeActions({ saveActiveFile: () => {} });
    registerIdeActions({ closeActiveTab: () => {} });

    const { ideActions } = useIdeSession();
    expect(ideActions.value.saveActiveFile).toBeDefined();
    expect(ideActions.value.closeActiveTab).toBeDefined();
  });

  it('IdeActions porte toggleAssistant (colonne d\'assistant de l\'IDE, ide.sdd)', () => {
    const toggle = () => {};
    registerIdeActions({ toggleAssistant: toggle });
    expect(useIdeSession().ideActions.value.toggleAssistant).toBe(toggle);
  });

  it('clearIdeActions réinitialise handlers et conversation', () => {
    registerIdeActions({ saveActiveFile: () => {} });
    const { activeConversationId, ideActions } = useIdeSession();
    activeConversationId.value = 'conv-1';

    clearIdeActions();

    expect(ideActions.value).toEqual({});
    expect(activeConversationId.value).toBeNull();
  });
});