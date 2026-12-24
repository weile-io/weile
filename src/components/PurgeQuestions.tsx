// „Behalten oder endgültig löschen?“: Auf einem Gerät endgültig gelöscht, auf einem anderen bearbeitet.
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import type { PurgeQuestionView, SyncObject, SyncStatus, WeileApi } from '../api/types';
import { answerQuestion, keepText, purgeText, questionText, questionTitle, wasKept } from '../lib/questions';
import { errorKind, errorText } from '../lib/sync';
import { t } from '../i18n';
import { Button, Confirm } from './Confirm';
import { Frame, Opening, useOpening, type OpeningOptions } from './DecideDialog';

interface QuestionProps {
  api: WeileApi;
  view: PurgeQuestionView;
  /** Vor dem Löschen: speichert Ungespeichertes; `false`: Es gelang nicht. */
  save: () => Promise<boolean>;
  onAnswered: () => void;
  /** Zu spät: Es ist schon entschieden oder sieht nicht mehr so aus. `message` sagt es. */
  onSettled: (message: string) => Promise<void> | void;
  onBusy?: (busy: boolean) => void;
  /** Weitere Knöpfe. */
  children?: ReactNode;
}

/** Eine Frage mit ihren Antworten; gelöscht wird erst nach einer Rückfrage. */
export function Question({ api, view, save, onAnswered, onSettled, onBusy, children }: QuestionProps) {
  const text = useId();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  // Was beim Nachfragen dastand: Nur das ist bestätigt, auch wenn inzwischen etwas dazukam.
  const confirming = useRef(view);
  const answer = async (shown: PurgeQuestionView, keep: boolean): Promise<boolean> => {
    const work = (on: boolean) => {
      setBusy(on);
      onBusy?.(on);
    };
    work(true);
    setFailure(null);
    try {
      await answerQuestion(api, shown, keep, save);
      onAnswered();
      return true;
    } catch (e) {
      if (errorKind(e) === 'settled') {
        await onSettled(errorText(e));
        return true;
      }
      setFailure(t('Das hat nicht geklappt: {e}', { e: errorText(e) }));
      return false;
    } finally {
      work(false);
    }
  };
  return (
    <>
      <p id={text} className="wl-question__text">
        {questionText(view)}
      </p>
      <p className="wl-hint">{keepText(view)}</p>
      {failure && (
        <p className="wl-hint wl-hint--error" role="alert">
          {failure}
        </p>
      )}
      <div className="wl-question__answers">
        <Button data-first className="wl-btn wl-btn--small wl-btn--primary" busy={busy} aria-describedby={text} onClick={() => void answer(view, true)}>
          {t('Behalten')}
        </Button>
        {children}
        <Confirm
          label={t('Endgültig löschen …')}
          name={t('Endgültig löschen bestätigen')}
          question={purgeText(view)}
          yes={t('Ja, endgültig löschen')}
          busy={busy}
          describedBy={text}
          onAsk={(open) => open && (confirming.current = view)}
          onYes={() => answer(confirming.current, false)}
        />
      </div>
    </>
  );
}

/** Eine Frage in der Liste „Zu entscheiden“. */
export function QuestionCard({ onGone, ...props }: QuestionProps & { /** Sie verschwindet und nimmt den Fokus mit. */ onGone: () => void }) {
  const box = useRef<HTMLLIElement>(null);
  const gone = useRef(onGone);
  gone.current = onGone;
  useLayoutEffect(() => {
    const li = box.current;
    return () => {
      if (li?.contains(document.activeElement)) gone.current();
    };
  }, []);
  return (
    <li ref={box} className="wl-conflict__side wl-question">
      <Question {...props} />
    </li>
  );
}

const concerns = ({ question: { target } }: PurgeQuestionView, { kind, id }: SyncObject) => target.kind === kind && target.id === id;

interface Options extends Omit<OpeningOptions<unknown>, 'load' | 'failed'> {
  api: WeileApi;
  kind: SyncObject['kind'];
  id: string;
}

/**
 * Die Löschfrage zur offenen Notiz oder Person und der Dialog dazu. Nachgesehen wird beim Öffnen, wenn eine neue gemeldet
 * wird und, solange eine offen ist, bei jedem neuen Zustand; sonst nie.
 */
export function usePurgeQuestion({ api, kind, id, ...options }: Options) {
  const [open, setOpen] = useState(false);
  const known = useRef(false);
  const asked = useRef(0);
  const put = useCallback((view: PurgeQuestionView | null) => {
    asked.current++; // was noch unterwegs ist, ist älter
    known.current = view !== null;
    setOpen(known.current);
  }, []);
  const find = useCallback(async () => (await api.syncQuestions()).find((v) => concerns(v, { kind, id })) ?? null, [api, kind, id]);
  useEffect(() => {
    const load = () => {
      const mine = ++asked.current;
      // Scheitert es, bleibt der letzte Stand, bis zum nächsten Anlass.
      find().then(
        (view) => mine === asked.current && put(view),
        () => {},
      );
    };
    load();
    const offs = [
      api.onSyncNotice((n) => n.kind === 'question' && n.object.kind === kind && n.object.id === id && load()),
      api.onSyncChanged(() => known.current && load()),
    ];
    return () => {
      offs.forEach((off) => off());
      put(null);
    };
  }, [api, kind, id, find, put]);

  const reload = async () => {
    const view = await find();
    put(view);
    return view;
  };
  const opening = useOpening({
    ...options,
    load: async () => {
      const view = await find();
      return { found: view, use: () => put(view) };
    },
    failed: (e) => t('Die Löschfrage konnte nicht geladen werden: {e}', { e }),
  });
  const { shown, close } = opening;
  return {
    /** Zu dieser Notiz oder Person ist eine Frage offen. */
    asked: open,
    open: useCallback(() => opening.open(), [opening.open]),
    dialog: shown && (
      <Opening title={title()} shown={shown} onClose={close}>
        {(view) => <QuestionDialog api={api} view={view} save={options.save} reload={reload} onClose={close} />}
      </Opening>
    ),
  };
}

const title = () => t('Behalten oder endgültig löschen?');

interface DialogProps {
  api: WeileApi;
  view: PurgeQuestionView;
  save: () => Promise<boolean>;
  reload: () => Promise<PurgeQuestionView | null>;
  onClose: (message?: string) => void;
}

function QuestionDialog({ api, view: first, save, reload, onClose }: DialogProps) {
  // Was hier steht, ändert sich nur durch die eigene Antwort.
  const [view, setView] = useState(first);
  const [late, setLate] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const again = async (message: string) => {
    const next = await reload().catch(() => null);
    if (!next) return onClose(message);
    setLate(message);
    setView(next);
  };
  return (
    <Frame title={title()} busy={busy} onClose={onClose} top={view}>
      {late && (
        <p className="wl-hint wl-hint--error" role="alert">
          {late}
        </p>
      )}
      <Question
        api={api}
        view={view}
        save={save}
        onBusy={setBusy}
        onSettled={again}
        onAnswered={() => {
          onClose();
          void reload().catch(() => {});
        }}
      />
    </Frame>
  );
}

const keyOf = ({ question: { target } }: PurgeQuestionView) => `${target.kind}:${target.id}`;

interface NoticeOptions {
  /** Ist sie gerade hier offen? Dann sagt sie selbst, dass sie gelöscht ist. */
  isOpen: (o: SyncObject) => boolean;
  /** `ask`: Es ist zu entscheiden; sonst ist es das Ergebnis. `null`: Was zu Fragen dastand, gilt nicht mehr. */
  tell: (text: string | null, ask: boolean) => void;
}

/** Meldungen im Hauptfenster: neue Löschfragen, jede einmal, und wie sie ausgingen. */
export function useQuestionNotices(api: WeileApi, status: SyncStatus | null | undefined, options: NoticeOptions) {
  const now = useRef(options);
  now.current = options;
  const known = useRef(new Map<string, PurgeQuestionView>());
  const told = useRef(new Set<string>());
  const announce = useRef(false);
  const turn = useRef(0);
  const read = useCallback(async () => {
    const mine = ++turn.current;
    let list: PurgeQuestionView[];
    try {
      list = await api.syncQuestions();
    } catch {
      return; // beim nächsten Anlass noch einmal
    }
    if (mine !== turn.current) return;
    const open = new Map(list.map((v) => [keyOf(v), v]));
    const gone = [...known.current].filter(([key]) => !open.has(key)).map(([, v]) => v);
    known.current = open;
    const news = announce.current && list.some((v) => !told.current.has(v.question.deletionUid));
    if (announce.current) list.forEach((v) => told.current.add(v.question.deletionUid));
    announce.current = false;
    if (news) {
      const text =
        list.length === 1
          ? questionText(list[0])
          : t('{n} Notizen oder Personen wurden auf einem Gerät endgültig gelöscht und auf einem anderen bearbeitet. Du entscheidest, was bleibt.', { n: list.length });
      return now.current.tell(text, true);
    }
    if (!gone.length) return;
    const ends = await Promise.all(gone.map(async (v) => ({ v, kept: await wasKept(api, v) })));
    const named = (kept: boolean | null) => ends.filter((x) => x.kept === kept && !(kept === false && now.current.isOpen(x.v.question.target))).map(({ v }) => t('„{title}“', { title: questionTitle(v) }));
    const say = (titles: string[], text: (titles: string) => string) => (titles.length ? [text(titles.join(', '))] : []);
    const text = [
      ...say(named(true), (titles) => t('Behalten, auf allen Geräten: {titles}.', { titles })),
      ...say(named(false), (titles) => t('Endgültig gelöscht, auf allen Geräten: {titles}.', { titles })),
      ...say(named(null), (titles) => t('Auf einem anderen Gerät entschieden: {titles}. Wurde „Behalten“ gewählt, steht es hier, sobald es übertragen ist.', { titles })),
    ];
    now.current.tell(text.join(' ') || null, false);
  }, [api]);

  useEffect(() => {
    if (status?.available && (status.openQuestions > 0 || known.current.size > 0)) void read();
  }, [status, read]);
  useEffect(
    () =>
      api.onSyncNotice((n) => {
        if (n.kind !== 'question') return;
        announce.current = true;
        void read();
      }),
    [api, read],
  );
}
