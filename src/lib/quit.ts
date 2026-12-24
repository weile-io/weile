import { useSyncExternalStore } from 'react';
import type { QuitQuestion, WeileApi } from '../api/types';
import { anythingOpen, canRetry, flushAll, openTexts, retryAll } from './pendingSaves';

/** So lange kommt der Text einer Eingabemethode noch an, nachdem sie abgeschlossen wurde. */
const COMPOSED_MS = 100;
/**
 * Dauert das Speichern so lange, meldet das Fenster, was noch offen ist: Dann kann es selbst danach fragen, statt als
 * eines zu gelten, das nicht antwortet (`QUIT_TIMEOUT` in background.rs ist länger).
 */
export const ANSWER_MS = 4000;
/** Solange gefragt wird: So oft wird das Speichern noch einmal versucht. */
export const RETRY_MS = 3000;
/** Nach „Abbrechen“ seltener: Meist speichert ohnehin die nächste Eingabe. */
export const RETRY_LATER_MS = 10_000;
/** So schnell ist meist alles vorbei. Erst danach wird die App darunter gesperrt: Das kostet bei vielen Notizen Zeit. */
const COVER_MS = 250;

/** Das laufende Beenden; `null`: keines. `before`: wo der Fokus war. */
let current: { round: number; before: Element | null } | null = null;
let covered = false;
let question: QuitQuestion | null = null;
let cancelled = 0;
let composing = false;
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

/** Das Beenden läuft: Dieses Fenster nimmt keine Eingabe mehr an. */
export const isQuitting = () => current !== null;
export const useQuitting = () => useSyncExternalStore(subscribe, isQuitting);
/** Das Beenden läuft schon einen Moment: Was unter `Quitting` liegt, ist `inert`. Nur für `AppFrame`, sonst zeichnet sich alles neu. */
export const useQuitCover = () => useSyncExternalStore(subscribe, () => covered);
/** Die Frage, die dieses Fenster gerade stellt. */
export const useQuitQuestion = () => useSyncExternalStore(subscribe, () => question);
/** Zählt, wie oft das Beenden abgebrochen wurde. */
export const useQuitCancelled = () => useSyncExternalStore(subscribe, () => cancelled);

/** In der Frage selbst gehen Tasten; überall sonst holen sie nur den Fokus dorthin zurück. */
const block = (e: Event) => {
  const dialog = question && document.querySelector('.wl-unsaved-question');
  if (dialog && e.target instanceof Node && dialog.contains(e.target)) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (dialog && e.type === 'keydown') dialog.querySelector<HTMLElement>('[data-safe]')?.focus();
};
const INPUT = ['beforeinput', 'paste', 'cut', 'drop'];
const unblock = () => ['keydown', ...INPUT].forEach((type) => window.removeEventListener(type, block, true));
const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

let later: ReturnType<typeof setTimeout> | undefined;
/** Nach „Abbrechen“: weiter versuchen, bis es gespeichert ist, auch wenn niemand mehr tippt. */
export function keepSaving(): void {
  clearTimeout(later);
  if (!current && canRetry()) later = setTimeout(() => void retryAll().then(keepSaving), RETRY_LATER_MS);
}

type Api = Pick<WeileApi, 'onQuitRequested' | 'onQuitQuestion' | 'onQuitCancelled' | 'quitReady'>;

/**
 * Beenden: Von da an nimmt das Fenster keine Eingabe mehr an, speichert und meldet dann, welcher Text übrig blieb. Was daraus
 * folgt, steht an einer Stelle, in src-tauri/src/background.rs (`finish_quit`): beenden oder in einem Fenster fragen. Bis zur
 * Antwort wird weiter versucht zu speichern; nach „Abbrechen“ ist alles wieder wie vorher.
 */
export function answerQuit(api: Api): () => void {
  let cover: ReturnType<typeof setTimeout> | undefined;
  const compose = (e: Event) => void (composing = e.type === 'compositionstart');
  window.addEventListener('compositionstart', compose, true);
  window.addEventListener('compositionend', compose, true);

  const answer = async (round: number) => {
    const open = composing;
    const mine = { round, before: current?.before ?? document.activeElement };
    const active = () => current === mine;
    // Ohne Fokus schließt der Browser die Eingabemethode ab; was sie noch schreibt, gehört dazu.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    current = mine;
    question = null;
    clearTimeout(cover);
    cover = setTimeout(() => {
      covered = true;
      notify();
    }, COVER_MS);
    notify();
    window.addEventListener('keydown', block, true);
    if (open) await pause(COMPOSED_MS);
    if (!active()) return;
    INPUT.forEach((type) => window.addEventListener(type, block, true));
    let sent = '';
    const tell = async () => {
      if (!active()) return;
      const [unsaved, texts, retrying] = [anythingOpen(), openTexts(), canRetry()];
      const now = JSON.stringify([unsaved, texts, retrying]);
      if (now === sent) return;
      sent = now;
      await api.quitReady(unsaved, texts, retrying, round);
    };
    const early = setTimeout(() => void tell(), ANSWER_MS);
    await flushAll();
    clearTimeout(early);
    await tell();
    while (active() && anythingOpen()) {
      await pause(RETRY_MS);
      if (!active()) return;
      await retryAll();
      await tell();
    }
  };

  const end = () => {
    current = question = null;
    covered = false;
    clearTimeout(cover);
    unblock();
  };
  // Alles davor ist abgebrochen. Ein Fenster, das gerade lädt, kann von einem Versuch erst nach dessen Ende hören.
  let next = 0;
  const offs = [
    api.onQuitRequested((round) => {
      if (round >= next && (!current || current.round !== round)) void answer(round).catch((e) => console.error('Beenden:', e));
    }),
    api.onQuitQuestion((q) => {
      question = q && q.round === current?.round ? q : null;
      if (question) covered = true;
      notify();
    }),
    api.onQuitCancelled((round) => {
      next = Math.max(next, round);
      if (!current || current.round >= next) return;
      const { before } = current;
      end();
      cancelled++;
      notify();
      keepSaving();
      // Erst wenn darunter nichts mehr gesperrt ist.
      setTimeout(() => {
        if (!current && before instanceof HTMLElement && before.isConnected) before.focus();
      });
    }),
  ];
  return () => {
    offs.forEach((off) => off());
    window.removeEventListener('compositionstart', compose, true);
    window.removeEventListener('compositionend', compose, true);
    composing = false;
    clearTimeout(later);
    end();
    notify();
  };
}

/** Strg/⌘ + Q, ohne Umschalt und Alt (Strg+Alt+Q ist auf deutschen Tastaturen das @). */
export const isQuitKey = (e: KeyboardEvent): boolean =>
  (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'q';
