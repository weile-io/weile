import type { BlockJson, DueInput } from '../api/types';
import { normalizeTag, replaceDue, TASK_TYPE } from './blocks';
import { parseDue, type Due } from './time';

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
export function quickTaskBlocks(text: string, due: DueInput | null = null): BlockJson[] {
  const content = taskContent(text.trim());
  return [
    {
      id: crypto.randomUUID(),
      type: TASK_TYPE,
      props: { checked: false, backgroundColor: 'default', textColor: 'default', textAlignment: 'left' },
      content: due ? replaceDue(content, due) : content,
      children: [],
    },
  ];
}

/** Füllwörter vor einer Fälligkeit, die mit ihr wegfallen („bis morgen“, „by Friday“). */
const FILLERS = new Set(['bis', 'am', 'um', 'ab', 'zum', 'spätestens', 'by', 'on', 'at', 'until', 'due']);

const SHORT_DAYS = new Set(['so', 'mo', 'di', 'mi', 'do', 'fr', 'sa', 'son', 'mon', 'sun', 'sat', 'wed']);

export interface SplitDue {
  /** Der Text ohne die erkannte Fälligkeit (Tags am Ende bleiben stehen). */
  text: string;
  due: Due;
  /** Die erkannten Wörter, so wie sie getippt wurden – für den Hinweis im Dialog. */
  matched: string;
}

/**
 * Erkennt eine Fälligkeit am Ende des Textes: „Steuer abgeben bis Fr“, „Anrufen morgen 10 Uhr
 * #arbeit“. Nur am Ende, damit „Morgenrunde planen“ oder „3 Äpfel“ Text bleiben; eine bloße Zahl
 * zählt nicht („Kapitel 3“), und vor der Fälligkeit muss ein Wort übrig bleiben.
 */
export function splitDue(text: string, now: number): SplitDue | null {
  const words = text.trim().split(/\s+/).filter(Boolean);
  // `#tag`s am Ende beiseitelegen, sie gehören nicht zur Zeitangabe.
  let end = words.length;
  while (end > 0 && /^#[\p{L}\p{N}_-]+$/u.test(words[end - 1])) end--;
  const tags = words.slice(end);
  for (let n = Math.min(5, end - 1); n >= 1; n--) {
    const suffix = words.slice(end - n, end).join(' ');
    if (!/[\p{L}.:]/u.test(suffix)) continue;
    // „mach es so“, „was ich mi…“: kleingeschriebene Kurzformen von Wochentagen sind meist
    // Wörter. Allein zählen sie nur großgeschrieben („Fr“) oder nach einem Füllwort („bis fr“).
    if (n === 1 && SHORT_DAYS.has(suffix) && !FILLERS.has(words[end - 2].toLowerCase())) continue;
    const due = parseDue(suffix, now);
    if (!due) continue;
    let start = end - n;
    while (start > 1 && FILLERS.has(words[start - 1].toLowerCase())) start--;
    const rest = [...words.slice(0, start), ...tags].join(' ');
    return { text: rest, due, matched: words.slice(start, end).join(' ') };
  }
  return null;
}
