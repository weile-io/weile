// „Behalten oder endgültig löschen?“: Auf einem Gerät endgültig gelöscht, auf einem anderen bearbeitet.
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import type { PurgeQuestionView, SyncObject, SyncStatus, WeileApi } from '../api/types';
import { lostTexts } from '../lib/pendingSaves';
import { answerQuestion, isTrashed, keepText, purgeText, questionText, questionTitle, wasKept } from '../lib/questions';
import { errorKind, errorText, useSync } from '../lib/sync';
import { t } from '../i18n';
import { Button, Confirm } from './Confirm';
import { LostText } from './CopyUnsaved';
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
  inNoteWindow?: boolean;
  /** Weitere Knöpfe. */
  children?: ReactNode;
}

/** Eine Frage mit ihren Antworten; gelöscht wird erst nach einer Rückfrage. */
export function Question({ api, view, save, onAnswered, onSettled, onBusy, inNoteWindow, children }: QuestionProps) {
  const text = useId();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  // Früher Getipptes, das nur noch hier steht, hielt das Löschen auf.
  const [held, setHeld] = useState(false);
  const { target, presentHere } = view.question;
  const [trashed, setTrashed] = useState(false);
  useEffect(() => {
    let alive = true;
    if (presentHere)
      isTrashed(api, target).then(
        (is) => alive && setTrashed(is),
        () => {}, // dann sagt der Satz nichts vom Papierkorb
      );
    return () => {
      alive = false;
    };
  }, [api, target, presentHere]);
  // Was beim Nachfragen dastand: Nur das ist bestätigt, auch wenn inzwischen etwas dazukam.
  const confirming = useRef(view);
  const answer = async (shown: PurgeQuestionView, keep: boolean): Promise<boolean> => {
    const work = (on: boolean) => {
      setBusy(on);
      onBusy?.(on);
    };
    work(true);
    setFailure(null);
    setHeld(false);
    try {
      await answerQuestion(api, shown, keep, save);
      onAnswered();
      return true;
    } catch (e) {
      if (errorKind(e) === 'settled') {
        await onSettled(errorText(e));
        return true;
      }
      if (!keep && lostTexts(target.id).length) setHeld(true);
      else setFailure(t('Das hat nicht geklappt: {e}', { e: errorText(e) }));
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
      <p className="wl-hint">{keepText(view, trashed)}</p>
      {failure && (
        <p className="wl-hint wl-hint--error" role="alert">
          {failure}
        </p>
      )}
      {held && <LostText id={target.id} deleting inNoteWindow={inNoteWindow} />}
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
        {busy && (
          <span className="wl-hint wl-question__busy" role="status">
            {t('Einen Moment …')}
          </span>
        )}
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
  /** Das eigene Fenster einer Notiz: Den Zustand des Abgleichs darf es nicht lesen. */
  inNoteWindow?: boolean;
}

/**
 * Die Löschfrage zur offenen Notiz oder Person und der Dialog dazu. Nachgesehen wird im Hauptfenster nur, wenn der Zustand
 * des Abgleichs offene Fragen nennt; im Notizfenster beim Öffnen, bei einer neuen Frage und solange eine offen ist.
 */
export function usePurgeQuestion({ api, kind, id, inNoteWindow = false, ...options }: Options) {
  const [open, setOpen] = useState(false);
  const { status } = useSync(api, inNoteWindow);
  const asked = useRef(0);
  const known = useRef(false); // offen, oder es ließ sich noch nicht lesen
  const put = useCallback((view: PurgeQuestionView | null) => {
    asked.current++; // was noch unterwegs ist, ist älter
    known.current = view !== null;
    setOpen(known.current);
  }, []);
  const find = useCallback(async () => (await api.syncQuestions()).find((v) => concerns(v, { kind, id })) ?? null, [api, kind, id]);
  const look = useCallback(() => {
    const mine = ++asked.current;
    known.current = true;
    // Scheitert es, bleibt der letzte Stand, bis zum nächsten Anlass.
    find().then(
      (view) => mine === asked.current && put(view),
      () => {},
    );
  }, [find, put]);
  useEffect(() => {
    if (inNoteWindow) return;
    if (status?.available && status.openQuestions) look();
    else put(null);
  }, [inNoteWindow, status, look, put]);
  useEffect(() => {
    if (!inNoteWindow) return;
    look();
    const offs = [
      api.onSyncNotice((n) => n.kind === 'question' && n.object.kind === kind && n.object.id === id && look()),
      api.onSyncChanged(() => known.current && look()),
    ];
    return () => offs.forEach((off) => off());
  }, [inNoteWindow, api, kind, id, look]);
  useEffect(() => () => put(null), [api, kind, id, put]);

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
        {(view) => <QuestionDialog api={api} view={view} save={options.save} inNoteWindow={inNoteWindow} reload={reload} onClose={close} />}
      </Opening>
    ),
  };
}

const title = () => t('Behalten oder endgültig löschen?');

interface DialogProps {
  api: WeileApi;
  view: PurgeQuestionView;
  save: () => Promise<boolean>;
  inNoteWindow: boolean;
  reload: () => Promise<PurgeQuestionView | null>;
  onClose: (message?: string) => void;
}

function QuestionDialog({ api, view: first, save, inNoteWindow, reload, onClose }: DialogProps) {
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
        inNoteWindow={inNoteWindow}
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
  /** Steht gerade eine Meldung da, dass etwas zu entscheiden ist? */
  asking: () => boolean;
  /** `ask`: Es ist zu entscheiden; sonst ist es nur das Ergebnis. `null`: Was zu Fragen dastand, gilt nicht mehr.
   * `passing`: Es ist nur etwas geblieben; das muss nicht stehen bleiben. */
  tell: (text: string | null, ask: boolean, passing: boolean) => void;
}

const toDecide = (list: PurgeQuestionView[]) =>
  list.length === 1
    ? questionText(list[0])
    : t('{n} Notizen oder Personen wurden auf einem Gerät endgültig gelöscht und unabhängig davon geändert. Du entscheidest, was bleibt.', { n: list.length });

/** Meldungen im Hauptfenster: neue Löschfragen, jede einmal, und wie sie ausgingen. */
export function useQuestionNotices(api: WeileApi, status: SyncStatus | null | undefined, options: NoticeOptions) {
  const now = useRef(options);
  now.current = options;
  const known = useRef(new Map<string, PurgeQuestionView>());
  const told = useRef(new Set<string>());
  const announce = useRef(false);
  const readOnce = useCallback(async () => {
    const announcing = announce.current;
    announce.current = false;
    let list: PurgeQuestionView[];
    try {
      list = await api.syncQuestions();
    } catch {
      announce.current ||= announcing;
      return; // beim nächsten Anlass noch einmal
    }
    const open = new Map(list.map((v) => [keyOf(v), v]));
    const gone = [...known.current].filter(([key]) => !open.has(key)).map(([, v]) => v);
    known.current = open;
    const news = announcing && list.some((v) => !told.current.has(v.question.deletionUid));
    if (announcing) list.forEach((v) => told.current.add(v.question.deletionUid));
    if (!news && !gone.length) return;
    const ends = await Promise.all(gone.map(async (v) => ({ v, kept: await wasKept(api, v) })));
    const named = (kept: boolean | null) => ends.filter((x) => x.kept === kept && !(kept === false && now.current.isOpen(x.v.question.target))).map(({ v }) => t('„{title}“', { title: questionTitle(v) }));
    const say = (titles: string[], text: (titles: string) => string) => (titles.length ? [text(titles.join(', '))] : []);
    // Wer die Erinnerung nicht weggeklickt hat, behält sie, solange noch etwas offen ist.
    const ask = news || (list.length > 0 && now.current.asking());
    const text = [
      ...say(named(true), (titles) => t('Behalten: {titles}.', { titles })),
      ...say(named(false), (titles) => t('Endgültig gelöscht: {titles}.', { titles })),
      ...say(named(null), (titles) => t('Auf einem anderen Gerät entschieden: {titles}. Wurde „Behalten“ gewählt, kommt der Inhalt noch hier an.', { titles })),
      ...(ask ? [toDecide(list)] : []),
    ];
    now.current.tell(text.join(' ') || null, ask, !ask && ends.every((x) => x.kept === true));
  }, [api]);
  // Nacheinander: Eine ältere Liste, die später ankäme, meldete sonst Falsches.
  const reading = useRef(false);
  const again = useRef(false);
  const read = useCallback(async () => {
    again.current = true;
    if (reading.current) return;
    reading.current = true;
    while (again.current) {
      again.current = false;
      await readOnce();
    }
    reading.current = false;
  }, [readOnce]);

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
