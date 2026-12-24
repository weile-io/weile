// Anhänge, deren Datei hier fehlt: was sich darüber sagen lässt, und neu laden, sobald sie da ist. Nachgefragt wird
// erst, wenn etwas nicht lädt (oder nichts lädt, woran man es merkte), und danach nur auf ein Ereignis hin.
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import type { AttachmentState, WeileApi } from '../api/types';
import { t } from '../i18n';
import { attachmentHost, hashOf } from './attachments';

/** So lange sammelt eine fehlende Datei Meldungen vom Abgleich, bevor sie neu fragt. */
export const ASK_AGAIN_MS = 300;

/** Verbindet die Blöcke mit der Schnittstelle: im Hauptfenster und im Notizfenster. */
export function useAttachmentHost(api: WeileApi): void {
  useLayoutEffect(() => {
    attachmentHost.url = (u) => api.attachmentUrl(u);
    attachmentHost.open = (hash) => api.openAttachment(hash);
    attachmentHost.state = (hash) => api.attachmentState(hash);
    attachmentHost.onArrived = (f) => api.onAttachmentArrived(f);
    attachmentHost.onSyncChanged = (f) => api.onSyncChanged(f);
  }, [api]);
}

/** Adresse zum Laden. Nach einem Fehlschlag eine andere, damit der Browser nicht bei ihm bleibt. */
export function sourceOf(url: string, attempt: number): string {
  const src = attachmentHost.url(url);
  return attempt && !src.startsWith('blob:') ? `${src}?${attempt}` : src;
}

/** Ob das andere Gerät die Datei hat, weiß hier niemand: Versprochen wird sie nicht. */
export function missingText({ source, device }: Pick<AttachmentState, 'source' | 'device'>): string {
  if (source === 'loading')
    return device ? t('Fehlt hier noch. Gerade werden Dateien von „{device}“ geladen …', { device }) : t('Fehlt hier noch. Gerade werden Dateien von einem anderen Gerät geladen …');
  if (source === 'away')
    return device
      ? t('Fehlt hier noch. Liegt die Datei auf „{device}“, kommt sie, sobald beide Geräte verbunden sind.', { device })
      : t('Fehlt hier noch. Liegt sie auf einem anderen Gerät, kommt sie, sobald es verbunden ist.');
  return t('Diese Datei fehlt auf diesem Gerät.');
}

/** Die beiden längeren Texte halten den Platz frei (styles.css): Wechselt der Text, rückt nichts darunter. */
export const missingRoom = ({ device }: AttachmentState) => ({
  'data-loading': missingText({ source: 'loading', device }),
  'data-away': missingText({ source: 'away', device }),
});

/** Eine fehlende Datei, die auf das andere Gerät wartet. */
interface Waiting {
  hash: string;
  missing: () => boolean;
  answer: (s: AttachmentState) => void;
}
const waiting = new Set<Waiting>();
let offSync = () => {};
let later: ReturnType<typeof setTimeout> | undefined;
let round = 0;

/** Woher Dateien kommen können, gilt für alle, die fehlen: Eine Antwort reicht. */
async function askForAll() {
  const mine = ++round;
  for (const one of [...waiting]) {
    if (!one.missing()) continue;
    let s: AttachmentState;
    try {
      s = await attachmentHost.state(one.hash);
    } catch {
      return; // beim nächsten Anlass noch einmal
    }
    if (mine !== round) return; // inzwischen neu gefragt
    if (!s.present) return [...waiting].forEach((w) => w.missing() && w.answer(s));
    if (one.missing()) one.answer(s);
  }
}

function wait(w: Waiting): () => void {
  if (!waiting.size)
    offSync = attachmentHost.onSyncChanged(() => {
      later ??= setTimeout(() => {
        later = undefined;
        void askForAll();
      }, ASK_AGAIN_MS);
    });
  waiting.add(w);
  return () => {
    if (!waiting.delete(w) || waiting.size) return;
    clearTimeout(later);
    later = undefined;
    offSync();
  };
}

export interface Shown {
  /** Zählt mit, wenn neu zu laden ist. */
  attempt: number;
  /** Sie fehlt, und dazu ist etwas zu sagen; `null` auch, wenn es kein anderes Gerät gibt: Dann bleibt der Fehler, wie er ist. */
  missing: AttachmentState | null;
  /** Es wurde schon nachgesehen. */
  known: boolean;
}

/**
 * Verfolgt eine Datei. Wer beim Laden merkt, dass etwas fehlt, ruft `failed` und `loaded`; wer es nicht merkt, einmal
 * `check`. Solange alles da ist, wird nichts gefragt und auf nichts gehört.
 */
export function followAttachment(hash: string, show: (s: Shown) => void) {
  let phase: 'fine' | 'missing' | 'retry' | 'broken' = 'fine';
  let shown: Shown = { attempt: 0, missing: null, known: false };
  let retried = false;
  let probing = false;
  let asked = 0;
  let offs: (() => void)[] = [];

  const put = (next: Partial<Shown>) => {
    shown = { ...shown, known: true, ...next };
    show(shown);
  };
  const rest = () => {
    asked++; // was noch unterwegs ist, gilt nicht mehr
    offs.forEach((off) => off());
    offs = [];
  };
  const answer = (s: AttachmentState | null) => {
    if (s && !s.present) {
      const same = phase === 'missing' && shown.missing?.source === s.source && shown.missing.device === s.device;
      [phase, retried] = ['missing', false];
      if (same) return;
      return put({ missing: s.source && s });
    }
    if (s && probing) {
      const again = phase === 'missing';
      phase = 'fine';
      rest();
      return put({ missing: null, attempt: shown.attempt + Number(again) });
    }
    if (s && !retried) {
      [phase, retried] = ['retry', true];
      return put({ attempt: shown.attempt + 1 }); // der Hinweis bleibt, bis sie geladen ist
    }
    if (!s && phase === 'missing') return; // nicht zu erfahren: beim nächsten Anlass noch einmal
    phase = 'broken'; // sie ist da, lässt sich aber nicht anzeigen
    put({ missing: null });
  };
  const ask = () => {
    const mine = ++asked;
    attachmentHost.state(hash).then(
      (s) => mine === asked && answer(s),
      () => mine === asked && answer(null),
    );
  };
  // Erst zuhören, dann fragen: Dazwischen kann sie ankommen.
  const follow = () => {
    if (!offs.length)
      offs = [
        attachmentHost.onArrived((h) => {
          if (h !== hash || phase === 'retry') return;
          retried = false;
          ask();
        }),
        wait({ hash, missing: () => phase === 'missing', answer }),
      ];
    ask();
  };
  return {
    failed: follow,
    check: () => {
      probing = true;
      follow();
    },
    loaded: () => {
      if (phase === 'fine' && !offs.length) return;
      [phase, retried] = ['fine', false];
      rest();
      put({ missing: null });
    },
    stop: rest,
  };
}

/** `probe`: Beim Anzeigen lädt nichts, was scheitern könnte. `change` umschließt, was die Höhe ändert. */
export function useAttachment(url: string, { probe = false, change = (f: () => void) => f() } = {}) {
  const hash = hashOf(url);
  const [shown, setShown] = useState<Shown>({ attempt: 0, missing: null, known: hash === null });
  const follower = useRef<ReturnType<typeof followAttachment> | null>(null);
  const around = useRef(change);
  around.current = change;
  useEffect(() => {
    if (hash === null) return;
    let missing: AttachmentState | null = null;
    const f = followAttachment(hash, (next) => {
      const moves = missing !== next.missing;
      missing = next.missing;
      if (moves) around.current(() => flushSync(() => setShown(next)));
      else setShown(next);
    });
    follower.current = f;
    if (probe) f.check();
    return () => {
      follower.current = null;
      f.stop();
    };
  }, [hash, probe]);
  return { ...shown, src: sourceOf(url, shown.attempt), failed: () => follower.current?.failed(), loaded: () => follower.current?.loaded() };
}
