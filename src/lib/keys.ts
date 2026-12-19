/** Tastenkürzel: eine Quelle für Anzeige (Hilfe, Palette, Tooltips) und Plattform-Beschriftung. */

import { t } from '../i18n';

export const isMac = (nav: Pick<Navigator, 'platform' | 'userAgent'> = navigator) =>
  /Mac|iPhone|iPad/i.test(nav.platform || nav.userAgent);

/** `Mod+K` → „⌘K“ (macOS) bzw. „Strg+K“; `Shift` → „⇧“ bzw. „Umschalt“. */
export function keyLabel(combo: string, mac = isMac()): string {
  const parts = combo.split('+').map((p) => {
    if (p === 'Mod') return mac ? '⌘' : t('Strg');
    if (p === 'Shift') return mac ? '⇧' : t('Umschalt');
    if (p === 'Alt') return mac ? '⌥' : 'Alt';
    if (p === 'Ctrl') return mac ? '⌃' : t('Strg');
    if (p === 'Super') return mac ? '⌘' : 'Super';
    return p;
  });
  return mac ? parts.join('') : parts.join('+');
}

/** Tauri-Kürzel (`CommandOrControl+Alt+N`, `Control+Shift+Digit1`) lesbar machen. */
export function acceleratorLabel(acc: string, mac = isMac()): string {
  const norm = acc.split('+').map((t) => {
    const u = t.toUpperCase();
    if (['COMMANDORCONTROL', 'COMMANDORCTRL', 'CMDORCTRL', 'CMDORCONTROL'].includes(u)) return 'Mod';
    if (['CONTROL', 'CTRL'].includes(u)) return 'Ctrl';
    if (['SUPER', 'CMD', 'COMMAND', 'META'].includes(u)) return 'Super';
    if (['ALT', 'OPTION'].includes(u)) return 'Alt';
    if (u === 'SHIFT') return 'Shift';
    return t.replace(/^(Key|Digit)(?=.)/, '');
  });
  return keyLabel(norm.join('+'), mac);
}

const MODIFIER_CODES = /^(Control|Shift|Alt|Meta|OS)(Left|Right)?$/;

/**
 * Tastendruck → Tauri-Kürzel (Taste als `KeyboardEvent.code`, das versteht das Plugin direkt).
 * Verlangt Strg, Alt oder ⌘, damit kein normales Tippen als Kürzel gilt.
 */
export function acceleratorFromEvent(e: Pick<KeyboardEvent, 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey' | 'code'>): string | null {
  if (!(e.ctrlKey || e.metaKey || e.altKey) || !e.code || MODIFIER_CODES.test(e.code)) return null;
  const parts = [e.ctrlKey && 'Control', e.metaKey && 'Super', e.altKey && 'Alt', e.shiftKey && 'Shift', e.code];
  return parts.filter(Boolean).join('+');
}

export const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName));

export interface Shortcut {
  combo: string;
  label: string;
}

export const SHORTCUTS: Shortcut[] = [
  { combo: 'Mod+N', label: 'Neues Dokument' },
  { combo: 'Mod+Shift+N', label: 'Neue Aufgabe (Dialog)' },
  { combo: 'Mod+S', label: 'Notiz sofort speichern (geschieht sonst automatisch)' },
  { combo: 'Mod+K', label: 'Suchen und Befehle' },
  { combo: '/', label: 'Suche in der Timeline' },
  { combo: 'Mod+Enter', label: 'In der Palette: Dokument daneben öffnen' },
  { combo: 'Mod+[', label: 'Zurück' },
  { combo: 'Mod+]', label: 'Vor' },
  { combo: 'Esc', label: 'Zur Timeline (außerhalb von Eingabefeldern)' },
  { combo: 'Mod+/', label: 'Diese Übersicht' },
  { combo: 'Mod+,', label: 'Einstellungen' },
  { combo: 'Mod+Q', label: 'Weile beenden (Desktop-App)' },
  { combo: '@', label: 'Im Editor: Dokument verlinken' },
  { combo: '#', label: 'Im Editor: Tag setzen' },
  { combo: '/', label: 'Im Editor: Blocktyp wählen' },
  { combo: 'Mod+Shift+H', label: 'Im Editor: Verlauf des Blocks (auch Uhr am Blockrand)' },
];
