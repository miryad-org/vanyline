// Contrat : ./screenTitle.ts (shell.sdd « screenTitle ») — un titre partagé (un seul
// état d'application) que l'écran dont le titre n'est pas dans la route (tableau
// complémentaire) pose à son montage et à chaque renommage, et retire à son démontage ;
// AppBreadcrumb le lit pour le dernier segment de la route `dashboard`.
import { describe, expect, it, beforeEach } from 'vitest';
import { useScreenTitle } from './screenTitle';

describe('useScreenTitle', () => {
  // L'état est celui du module : chaque test repart d'un titre vide.
  beforeEach(() => {
    useScreenTitle().clear();
  });

  it('un seul état partagé : le titre posé par une instance est lu par une autre', () => {
    const a = useScreenTitle();
    const b = useScreenTitle();
    a.setTitle('Qualité');
    expect(b.title.value, 'titre lu depuis une autre instance').toBe('Qualité');
    expect(a.title.value).toBe('Qualité');
  });

  it('clear retire le titre (l\'écran le fait à son démontage)', () => {
    const { title, setTitle, clear } = useScreenTitle();
    setTitle('Qualité 2');
    expect(title.value).toBe('Qualité 2');
    clear();
    expect(title.value, 'titre retiré').toBe('');
  });
});