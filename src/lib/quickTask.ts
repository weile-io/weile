import type { BlockJson } from '../api/types';
import { normalizeTag, TASK_TYPE } from './blocks';

/** `#tag` wie im Editor: Buchstaben, Ziffern, `_` und `-` nach dem `#`, davor Anfang oder Leerraum. */
const TAG = /(^|\s)#([\p{L}\p{N}_-]+)/gu;

/** Text → Inline-Inhalt; `#tag` wird zum Tag-Element. */
export function taskContent(text: string): unknown[] {
  const out: unknown[] = [];
  const push = (s: string) => {
    if (s) out.push({ type: 'text', text: s, styles: {} });
  };
  let last = 0;
  for (const m of text.matchAll(TAG)) {
    const start = m.index + m[1].length;
    push(text.slice(last, start));
    out.push({ type: 'tag', props: { name: normalizeTag(m[2]) } });
    last = start + 1 + m[2].length;
  }
  push(text.slice(last));
  return out;
}

/**
 * Eine Aufgabe ohne eigene Notiz anlegen (Aufgabenansicht): Sie bekommt eine kleine Notiz zum
 * jetzigen Zeitpunkt mit genau diesem Checklisten-Block. So bleibt eine Aufgabe ein Block mit
 * Historie und Zeitpunkt (ARCHITECTURE.md 6.5c).
 */
export function quickTaskBlocks(text: string): BlockJson[] {
  return [
    {
      id: crypto.randomUUID(),
      type: TASK_TYPE,
      props: { checked: false, backgroundColor: 'default', textColor: 'default', textAlignment: 'left' },
      content: taskContent(text.trim()),
      children: [],
    },
  ];
}
