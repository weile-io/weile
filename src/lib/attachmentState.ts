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
export function missingText({ source, device }: AttachmentState): string {
  const missing = t('Diese Datei fehlt auf diesem Gerät.');
  const more = {
    nowhere: '',
    loading: device ? t('Gerade werden Dateien von „{device}“ geladen …', { device }) : t('Gerade werden Dateien von einem anderen Gerät geladen …'),
    away: device
      ? t('Hat „{device}“ sie, wird sie geladen, sobald beide Geräte verbunden sind.', { device })
      : t('Hat eins deiner anderen Geräte sie, wird sie geladen, sobald es verbunden ist.'),
  }[source ?? 'nowhere'];
  return more ? `${missing} ${more}` : missing;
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
  let later: ReturnType<typeof setTimeout> | undefined;
  let offs: (() => void)[] = [];

  const put = (next: Partial<Shown>) => {
    shown = { ...shown, known: true, ...next };
    show(shown);
  };
  const rest = () => {
    asked++; // was noch unterwegs ist, gilt nicht mehr
    clearTimeout(later);
    later = undefined;
    offs.forEach((off) => off());
    offs = [];
  };
  const answer = (s: AttachmentState | null) => {
    if (s && !s.present) {
      [phase, retried] = ['missing', false];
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
        attachmentHost.onSyncChanged(() => {
          if (phase !== 'missing') return;
          later ??= setTimeout(() => {
            later = undefined;
            if (phase === 'missing') ask();
          }, ASK_AGAIN_MS);
        }),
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
