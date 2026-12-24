import type { UnsavedText } from '../api/generated';

/**
 * Ausstehende Speichervorgänge (Editor mit Verzögerung, Titel), die vor dem Beenden oder
 * Verstecken des Fensters sofort geschrieben werden müssen.
 */
type Flusher = () => Promise<void> | void;

/** So lange wird nicht getippt, bevor erscheint, was von einem anderen Gerät kam. */
export const ADOPT_PAUSE_MS = 1000;

const flushers = new Set<Flusher>();

/** Meldet eine Speicherfunktion an; gibt die Abmeldung zurück. */
export function registerFlusher(f: Flusher): () => void {
  flushers.add(f);
  return () => {
    flushers.delete(f);
  };
}

/** Mit der Notiz oder Person, zu der sie gehören. */
const inflight = new Map<Promise<unknown>, string | undefined>();

/**
 * Meldet einen laufenden Speichervorgang an. Nötig, weil der Editor beim Verlassen eines Dokuments
 * speichert, während die nächste Ansicht schon lädt (z. B. die Aufgabenliste).
 */
export function trackSave<T>(p: Promise<T>, id?: string): Promise<T> {
  inflight.set(p, id);
  notify();
  const done = () => {
    inflight.delete(p);
    notify();
  };
  p.then(done, done);
  return p;
}

/**
 * Wartet, bis die gerade laufenden Speichervorgänge dieser Notiz oder Person durch sind (ohne neue anzustoßen). Erst nach
 * dem aktuellen Durchlauf, damit Speichern aus Aufräumfunktionen (Editor schließt) mitzählt.
 */
export async function whenSaved(id: string): Promise<void> {
  await new Promise((r) => setTimeout(r, 0));
  await Promise.allSettled([...inflight].filter(([, x]) => x === id).map(([p]) => p));
}

/** Laufen gerade Speicherungen anderer Notizen oder Personen? `true`, sobald sie durch sind; gab es keine, `false`. */
export async function othersSaved(id: string): Promise<boolean> {
  await new Promise((r) => setTimeout(r, 0));
  const others = [...inflight].filter(([, x]) => x !== undefined && x !== id).map(([p]) => p);
  await Promise.allSettled(others);
  return others.length > 0;
}

/** Schlüssel wie bei {@link markPending}: Dass das Speichern scheiterte, ist gemeldet, und seitdem kam nichts Neues dazu. */
const told = new Set<string>();
/** Davon, was gerade von selbst noch einmal versucht wird. */
const retried = new Set<string>();

/** Meldet, dass das Speichern scheiterte; nach einem neuen Versuch von selbst nicht noch einmal dasselbe. */
export function reportFailure(key: string, report: () => void): void {
  told.add(key);
  if (!retried.delete(key)) report();
}

/** Neue Eingabe oder gespeichert: Der nächste Fehler wird wieder gemeldet. */
export function forgetFailure(key: string): void {
  told.delete(key);
  retried.delete(key);
}

async function flushRounds(retry: boolean): Promise<void> {
  for (let round = 0; round < 5; round++) {
    if (retry) told.forEach((key) => retried.add(key));
    await Promise.allSettled([...flushers].map(async (f) => f()));
    await Promise.allSettled([...inflight.keys()]);
    if (!inflight.size && [...pending].every((key) => failed.has(key))) return;
  }
}

/**
 * Alles Ausstehende speichern, auch was während einer langsamen Speicherung dazukam. Fehler melden die Komponenten
 * selbst; hier wird nur gewartet. Nach ein paar Runden ist Schluss, falls laufend weitergetippt wird.
 */
export const flushAll = (): Promise<void> => flushRounds(false);

/** Wie {@link flushAll}, aber ohne dieselbe Meldung noch einmal. */
export async function retryAll(): Promise<void> {
  try {
    await flushRounds(true);
  } finally {
    retried.clear();
  }
}

// ---------------------------------------------------------------- Text, der nicht gespeichert ist

export type { UnsavedText };

const sources = new Set<() => UnsavedText | null>();
const lost: { id: string; kept: UnsavedText }[] = [];

/** Meldet eine offene Ansicht an: Sie liefert ihren Text, solange er nicht gespeichert ist, sonst `null`. */
export function registerUnsaved(source: () => UnsavedText | null): () => void {
  sources.add(source);
  return () => {
    sources.delete(source);
  };
}

/** Das Speichern beim Verlassen dieser Notiz oder Person scheiterte: Nirgends sonst steht der Text noch. */
export function keepLost(text: UnsavedText, id: string): void {
  lost.push({ id, kept: text });
  notify();
}

/** Diese Texte aus {@link lostTexts} oder {@link unsavedTexts} (sonst alle) sind kopiert oder verworfen. */
export function clearLost(texts?: UnsavedText[]): void {
  lost.splice(0, lost.length, ...lost.filter((x) => texts && !texts.includes(x.kept)));
  notify();
}

/** Wie {@link clearLost}, aber nach Inhalt: Kopiert wurde in der Frage vor dem Beenden oder Schließen. */
export const clearCopied = (texts: UnsavedText[]): void =>
  clearLost(lost.map((x) => x.kept).filter((x) => texts.some((c) => c.title === x.title && c.text === x.text)));

/** Was {@link keepLost} zu dieser Notiz oder Person aufhob. */
export const lostTexts = (id: string): UnsavedText[] => lost.filter((x) => x.id === id).map((x) => x.kept);

export function unsavedTexts(): UnsavedText[] {
  return [...lost.map((x) => x.kept), ...[...sources].map((s) => s()).filter((x) => x !== null)];
}

const drafts = new Set<() => UnsavedText | null>();

/**
 * Halb Getipptes, das von selbst nie gespeichert wird (Dialog „Neue Aufgabe“, halber Geburtstag). Es zählt nur, wenn es mit
 * dem Fenster verschwände: beim Beenden und beim Schließen.
 */
export function registerDraft(source: () => UnsavedText | null): () => void {
  drafts.add(source);
  return () => {
    drafts.delete(source);
  };
}

/** Was weg wäre, wenn dieses Fenster jetzt zuginge. */
export const openTexts = (): UnsavedText[] => [...unsavedTexts(), ...[...drafts].map((s) => s()).filter((x) => x !== null)];

/** Lohnt ein neuer Versuch? Was {@link keepLost} aufhob und halb Getipptes speichert keiner mehr. */
export const canRetry = (): boolean => saveState() !== 'saved' || [...sources].some((s) => s() !== null);

/** Auch ohne bekannten Text: Etwas wird noch gespeichert, oder es ging nicht. */
export const anythingOpen = (): boolean => saveState() !== 'saved' || openTexts().length > 0;

// ---------------------------------------------------------------- Speicherstatus für die Oberfläche

/** `saved`: nichts offen · `pending`: Änderung wartet aufs Speichern · `saving`: wird geschrieben · `failed`: Fehler. */
export type SaveState = 'saved' | 'pending' | 'saving' | 'failed';

const pending = new Set<string>();
const failed = new Set<string>();
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());

/** Eine Änderung (z. B. `doc:<id>`, `title:<id>`) wartet aufs Speichern. */
export function markPending(key: string): void {
  forgetFailure(key);
  pending.add(key);
  failed.delete(key);
  notify();
}

/** Gespeichert: Markierung entfernen. */
export function markSaved(key: string): void {
  forgetFailure(key);
  pending.delete(key);
  failed.delete(key);
  notify();
}

/** Speichern fehlgeschlagen: bleibt offen, bis es gelingt. */
export function markFailed(key: string): void {
  pending.add(key);
  failed.add(key);
  notify();
}

/** Wartet zu einem dieser Schlüssel eine Änderung, oder wird sie gerade geschrieben? */
export function isPending(...keys: string[]): boolean {
  return keys.some((k) => pending.has(k));
}

export function saveState(): SaveState {
  if (failed.size) return 'failed';
  if (inflight.size) return 'saving';
  if (pending.size) return 'pending';
  return 'saved';
}

export function subscribeSaveState(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
