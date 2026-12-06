/** Tastenkürzel: eine Quelle für Anzeige (Hilfe, Palette, Tooltips) und Plattform-Beschriftung. */

export const isMac = (nav: Pick<Navigator, 'platform' | 'userAgent'> = navigator) =>
  /Mac|iPhone|iPad/i.test(nav.platform || nav.userAgent);

/** `Mod+K` → „⌘K“ (macOS) bzw. „Strg+K“; `Shift` → „⇧“ bzw. „Umschalt“. */
export function keyLabel(combo: string, mac = isMac()): string {
  const parts = combo.split('+').map((p) => {
    if (p === 'Mod') return mac ? '⌘' : 'Strg';
    if (p === 'Shift') return mac ? '⇧' : 'Umschalt';
    return p;
  });
  return mac ? parts.join('') : parts.join('+');
}

export const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName));

export interface Shortcut {
  combo: string;
  label: string;
}

export const SHORTCUTS: Shortcut[] = [
  { combo: 'Mod+N', label: 'Neues Dokument' },
  { combo: 'Mod+K', label: 'Suchen und Befehle' },
  { combo: '/', label: 'Suche in der Timeline' },
  { combo: 'Mod+[', label: 'Zurück' },
  { combo: 'Mod+]', label: 'Vor' },
  { combo: 'Esc', label: 'Zur Timeline (außerhalb von Eingabefeldern)' },
  { combo: 'Mod+/', label: 'Diese Übersicht' },
  { combo: '@', label: 'Im Editor: Dokument verlinken' },
  { combo: '#', label: 'Im Editor: Tag setzen' },
  { combo: '/', label: 'Im Editor: Blocktyp wählen' },
];
