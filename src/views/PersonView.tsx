import { useEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import type { WeileApi, DocumentMeta, LabeledValue, Person, PersonData, PersonVersion, PostalAddress } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { ConflictButton, useConflicts } from '../components/ConflictDialog';
import { CopyUnsaved, LostText, useLost } from '../components/CopyUnsaved';
import { DecideLine } from '../components/DecideDialog';
import { useForeignHint } from '../components/ForeignHint';
import { usePurgeQuestion } from '../components/PurgeQuestions';
import { docLinkStore, personStore } from '../editor/docLinkStore';
import { livePerson, personNotFound, rowId, sameRow, type LivePerson, type PersonState } from '../lib/livePerson';
import { registerFlusher, registerUnsaved, whenSaved } from '../lib/pendingSaves';
import { diffPerson, fieldText, formatBirthday, normalizePerson, parseBirthday, personData } from '../lib/people';
import { formatDay, formatTime } from '../lib/time';
import { t } from '../i18n';
import { findUnlinkedDocuments, type UnlinkedDocument } from '../lib/unlinked';

interface Props {
  api: WeileApi;
  id: string;
  /** Frisch angelegt: Cursor in den Vornamen. */
  autoFocus?: boolean;
  onOpenDocument: (id: string) => void;
  /** Nach dem Verschieben in den Papierkorb (App geht zur Personenliste und bietet „Rückgängig“). */
  onTrashed: (person: Person) => void;
  /** Hier aus dem Papierkorb geholt. */
  onRestored?: () => void;
  onError: (message: string, here?: boolean) => void;
  /** Feld, zu dem beim Öffnen gesprungen wird, weil dort eine Fassung zu wählen ist. */
  focusField?: string;
  /** Über der Ansicht liegt ein Dialog: Darunter ist nichts zu bedienen. */
  onCover?: (covered: boolean) => void;
}

const EMAIL_LABELS = ['Arbeit', 'Privat', 'Sonstige'];
const PHONE_LABELS = ['Mobil', 'Arbeit', 'Privat', 'Fax', 'Sonstige'];
const URL_LABELS = ['Website', 'LinkedIn', 'Xing', 'Sonstige'];
const ADDRESS_LABELS = ['Arbeit', 'Privat', 'Sonstige'];

type ListKey = 'emails' | 'phones' | 'urls';

const when = (ms: number) => `${formatDay(ms)} · ${formatTime(ms)}`;

/** Eine Zeile des Verlaufs: was sich gegenüber der Fassung davor geändert hat. */
function describe(v: PersonVersion, prev: PersonVersion | undefined): string {
  if (!prev) return t('angelegt');
  if (v.deletedAt !== null && prev.deletedAt === null) return t('in den Papierkorb verschoben');
  if (v.deletedAt === null && prev.deletedAt !== null) return t('wiederhergestellt');
  const changes = diffPerson(prev.data, v.data);
  if (!changes.length) return t('gespeichert');
  return changes
    .map((c) => (c.from !== undefined ? `${t(c.label)}: ${c.from || '–'} → ${c.to || '–'}` : t('{field} geändert', { field: t(c.label) })))
    .join(' · ');
}

/** Zeigt sofort, was `render` ändert; der Cursor bleibt an seiner Stelle im Text. */
function keepCaret(render: () => void) {
  const el = document.activeElement;
  const field = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement ? el : null;
  const [before, at] = [field?.value ?? '', field?.selectionStart ?? null];
  flushSync(render);
  if (!field || at === null || field.value === before) return;
  const now = field.value;
  const to = now.startsWith(before.slice(0, at)) ? at : Math.max(0, now.length - (before.length - at));
  field.setSelectionRange(to, to);
}

/** Personenseite: alle Angaben bearbeiten (speichert automatisch), dazu Notizen und Verlauf. */
export function PersonView({ api, id, autoFocus, onOpenDocument, onTrashed, onRestored, onError, focusField, onCover }: Props) {
  const [state, setState] = useState<PersonState | null>(null);
  // Endgültig gelöscht; `unsaved`: Hier stand noch Ungespeichertes.
  const [purged, setPurged] = useState<{ unsaved: boolean } | null>(null);
  const lost = useLost(id);
  const [docs, setDocs] = useState<DocumentMeta[]>([]);
  const [unlinked, setUnlinked] = useState<UnlinkedDocument[]>([]);
  const [history, setHistory] = useState<PersonVersion[]>([]);
  const [companies, setCompanies] = useState<string[]>([]);
  const [departments, setDepartments] = useState<string[]>([]);
  const [hint, showHint] = useForeignHint(api, 'person', id);
  const report = useRef(onError);
  report.current = onError;

  // Hier gewählte Fassungen, je Feld: Dass sie erscheinen, ist keine Änderung von anderswo.
  const own = useRef(new Map<string, { text: string; valid: boolean }>());
  const seen = useRef<PersonData | null>(null);
  const page = useRef<HTMLElement>(null);
  const liveRef = useRef<LivePerson | null>(null);
  const deciding = {
    api,
    id,
    save: async () => {
      await liveRef.current!.flush();
      return liveRef.current!.unsaved() === null;
    },
    gone: purged !== null,
    onError,
    onCover,
    focusBack: (field: string | null) => (page.current?.querySelector<HTMLElement>(`[data-field="${field}"] :is(input, textarea)`) ?? page.current?.querySelector<HTMLElement>('.wl-person-page__name'))?.focus(),
  };
  const question = usePurgeQuestion({ ...deciding, kind: 'person' });
  const conflicts = useConflicts({
    ...deciding,
    readOnly: state?.person.deletedAt !== null,
    onOwn: ({ conflict: { target } }, side) => {
      if (side) own.current.set(target, { text: side.text ?? '', valid: false });
      else own.current.delete(target);
    },
    onChosen: ({ conflict: { target } }) => {
      const choice = own.current.get(target);
      if (choice) choice.valid = true;
      if (target === 'birthday') liveRef.current!.dropHalfBirthday();
    },
  });
  const { load: loadConflicts, any: anyConflicts } = conflicts;

  const live = useMemo(
    () =>
      livePerson(api, id, {
        load: async () => {
          const valid = [...own.current].filter(([, choice]) => choice.valid);
          const p = await api.getPerson(id);
          const now = normalizePerson(personData(p));
          // Inzwischen steht dort Neueres: Die Wahl erscheint nicht mehr und darf später nichts verschweigen.
          for (const [field, choice] of valid) if (own.current.get(field) === choice && fieldText(now[field as keyof PersonData]) !== choice.text) own.current.delete(field);
          return p;
        },
        show: (next, adopted) => {
          const before = seen.current;
          seen.current = next.data;
          if (!adopted) return setState(next);
          keepCaret(() => setState(next));
          // Zeilen ohne Wert gibt es nur hier.
          const now = normalizePerson(next.data);
          const mine = [...own.current].filter(([field, { text }]) => fieldText(now[field as keyof PersonData]) === text).map(([field]) => field);
          mine.forEach((field) => own.current.delete(field));
          if (!mine.length || (before && diffPerson(normalizePerson(before), now).some((c) => !mine.includes(c.field)))) showHint(adopted);
        },
        focused: () => document.activeElement?.closest('[data-field]')?.getAttribute('data-field') ?? null,
        onVersion: () => void api.personHistory(id).then(setHistory, () => {}),
        onPurged: (unsaved) => setPurged({ unsaved }),
        onSaved: (p, behind) => {
          personStore.remember([p]);
          if (behind || anyConflicts()) loadConflicts();
        },
        onLoaded: loadConflicts,
        onError: (message) => report.current(message),
      }),
    [api, id, showHint, loadConflicts, anyConflicts],
  );
  liveRef.current = live;
  const { person, data, birthday } = state ?? {};

  useEffect(() => {
    let alive = true;
    // Wie bei Dokumenten: Solange die Seite offen ist, ändern KI-Agenten die Person nicht (sonst
    // überschriebe die nächste Eingabe hier ihre Änderung).
    const opened = api.documentOpened(id).catch(() => {});
    opened
      .then(live.load)
      .then((p) => Promise.all([p, api.personDocuments(id), api.personHistory(id), api.companies()]))
      .then(([p, d, h, c]) => {
        if (!alive) return;
        live.begin(p);
        loadConflicts();
        docLinkStore.remember(d);
        setDocs(d);
        setHistory(h);
        setCompanies(c.map(([name]) => name));
      })
      .catch((e) => {
        if (!alive) return;
        if (personNotFound(e)) setPurged({ unsaved: false });
        else report.current(t('Person konnte nicht geladen werden: {e}', { e: String(e) }));
      });
    return () => {
      alive = false;
      // Abmelden, wenn das letzte Speichern (beim Schließen ausgelöst) durch ist.
      void opened
        .then(() => whenSaved(id))
        .then(() => api.documentClosed(id))
        .catch(() => {});
    };
  }, [api, id, live, loadConflicts]);

  // Von der Liste „Zu entscheiden“: das Feld zeigen und den Fokus auf seinen Knopf.
  const jump = useRef(focusField);
  useEffect(() => {
    const at = jump.current && page.current?.querySelector(`[data-field="${CSS.escape(jump.current)}"]`);
    // Bei einer Liste steht er im Feld, sonst daneben.
    const button = at && (at.matches('fieldset') ? at : at.parentElement!).querySelector<HTMLElement>('.wl-conflict-pick');
    if (!button) return;
    jump.current = undefined;
    button.scrollIntoView?.({ block: 'center' });
    button.focus({ preventScroll: true });
  });
  // Ist dort schon entschieden, springt später nichts mehr.
  useEffect(() => {
    const timer = setTimeout(() => (jump.current = undefined), 5000);
    return () => clearTimeout(timer);
  }, []);

  // Notizen, in denen der Name steht, ohne Erwähnung (nach Namensänderungen neu).
  const nameKey = person ? `${person.firstName}|${person.lastName}|${person.nickname}` : '';
  useEffect(() => {
    if (!nameKey) return;
    let alive = true;
    findUnlinkedDocuments(api, id).then(
      (u) => alive && setUnlinked(u),
      () => alive && setUnlinked([]),
    );
    return () => {
      alive = false;
    };
  }, [api, id, nameKey]);

  // Abteilungen passend zur eingetragenen Firma vorschlagen.
  const company = data?.company.trim() ?? '';
  useEffect(() => {
    api.departments(company || undefined).then(
      (d) => setDepartments(d.map(([name]) => name)),
      () => setDepartments([]),
    );
  }, [api, company]);

  useEffect(() => {
    live.enter();
    const offs = [
      registerFlusher(live.flush),
      registerUnsaved(live.unsaved),
      // Für Personen gibt es kein eigenes Ereignis: Ohne ID heißt es „alles neu laden“.
      api.onDocumentsChanged((changed) => {
        if (!changed) live.look();
      }),
    ];
    window.addEventListener('beforeunload', live.unload);
    window.addEventListener('focus', live.catchUp);
    return () => {
      window.removeEventListener('beforeunload', live.unload);
      window.removeEventListener('focus', live.catchUp);
      offs.forEach((off) => off());
      live.leave();
    };
  }, [api, live]);

  if (purged)
    return (
      <main className="wl-person-page">
        <div className="wl-notice" role="status">
          <span>{t('Diese Person wurde endgültig gelöscht und lässt sich nicht mehr öffnen.')}</span>
          {(purged.unsaved || lost) && <CopyUnsaved />}
        </div>
      </main>
    );
  if (!person || !data || birthday === undefined) return <main className="wl-person-page" aria-busy="true" />;

  const trashed = person.deletedAt !== null;
  const flush = live.flush;
  const set = <K extends keyof PersonData>(key: K, value: PersonData[K]) => live.change({ [key]: value });

  /** Knopf neben einem Feld, für das es mehrere Fassungen gibt. */
  const pick = (key: keyof PersonData, label: string) =>
    conflicts.views.some((v) => v.conflict.target === key) && <ConflictButton field={t(label)} onOpen={() => conflicts.open(key)} />;

  const text = (key: 'prefix' | 'firstName' | 'lastName' | 'nickname' | 'company' | 'department' | 'jobTitle', label: string, list?: string) => (
    <div className="wl-field-slot">
      <label className="wl-field" data-field={key}>
        <span className="wl-label">{t(label)}</span>
        <input
          className="wl-input"
          value={data[key]}
          readOnly={trashed}
          list={list}
          autoFocus={autoFocus && key === 'firstName'}
          onChange={(e) => set(key, e.target.value)}
          onBlur={() => void flush()}
        />
      </label>
      {pick(key, label)}
    </div>
  );

  const valueList = (key: ListKey, title: string, labels: string[], type: string, add: string) => {
    const items = data[key];
    const update = (i: number, patch: Partial<LabeledValue>) => set(key, items.map((x, j) => (j === i ? sameRow({ ...x, ...patch }, x) : x)));
    return (
      <fieldset className="wl-fieldset" data-field={key}>
        <legend className="wl-label">{t(title)}</legend>
        {pick(key, title)}
        <datalist id={`wl-labels-${key}`}>
          {labels.map((l) => (
            <option key={l} value={t(l)} />
          ))}
        </datalist>
        {items.map((x, i) => (
          <div key={rowId(x)} className="wl-field-row">
            <input
              className="wl-input wl-input--label"
              aria-label={`${t(title)} ${i + 1}: ${t('Bezeichnung')}`}
              placeholder={t('Bezeichnung')}
              list={`wl-labels-${key}`}
              value={x.label}
              readOnly={trashed}
              onChange={(e) => update(i, { label: e.target.value })}
              onBlur={() => void flush()}
            />
            <input
              className="wl-input wl-input--grow"
              // „email“ gäbe die Stelle des Cursors nicht her (`keepCaret`).
              type={type === 'email' ? 'text' : type}
              {...(type === 'email' && { inputMode: 'email', autoCapitalize: 'off', autoCorrect: 'off', spellCheck: false })}
              aria-label={`${t(title)} ${i + 1}`}
              value={x.value}
              readOnly={trashed}
              autoFocus={x.value === '' && i === items.length - 1 && !trashed}
              onChange={(e) => update(i, { value: e.target.value })}
              onBlur={() => void flush()}
            />
            {!trashed && (
              <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('{field} {n} entfernen', { field: t(title), n: i + 1 })} onClick={() => set(key, items.filter((_, j) => j !== i))}>
                ×
              </button>
            )}
          </div>
        ))}
        {!trashed && (
          <button type="button" className="wl-btn wl-btn--small" onClick={() => set(key, [...items, { label: t(labels[0]), value: '' }])}>
            + {t(add)}
          </button>
        )}
      </fieldset>
    );
  };

  const updateAddress = (i: number, patch: Partial<PostalAddress>) =>
    set('addresses', data.addresses.map((a, j) => (j === i ? sameRow({ ...a, ...patch }, a) : a)));
  const addressField = (i: number, key: keyof PostalAddress, label: string, cls = '') => (
    <input
      className={`wl-input ${cls}`}
      aria-label={`${t('Adresse')} ${i + 1}: ${t(label)}`}
      placeholder={t(label)}
      list={key === 'label' ? 'wl-labels-addresses' : undefined}
      value={data.addresses[i][key]}
      readOnly={trashed}
      onChange={(e) => updateAddress(i, { [key]: e.target.value })}
      onBlur={() => void flush()}
    />
  );

  const parsedBirthday = parseBirthday(birthday);

  const moveToTrash = async () => {
    try {
      await flush();
      const p = await api.trashPerson(id);
      live.trashed();
      onTrashed(p);
    } catch (e) {
      onError(t('Verschieben in den Papierkorb fehlgeschlagen: {e}', { e: String(e) }));
    }
  };
  const restore = () =>
    api
      .restorePerson(id)
      .then(() => (onRestored?.(), live.refresh()))
      .catch((e) => onError(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) })));

  return (
    <div className="wl-docwrap">
      <main
        ref={page}
        className="wl-person-page"
        onCompositionStart={() => live.compose(true)}
        onCompositionEnd={() => live.compose(false)}
        // Erst danach steht fest, welches Feld den Fokus bekommt.
        onBlur={() => void setTimeout(live.adopt)}
      >
        {hint}
        <div className="wl-doc__head wl-person-page__head">
          <h1 className="wl-person-page__name" tabIndex={-1}>
            {person.displayName}
            {person.agentCreated && (
              <>
                {' '}
                <span className="wl-agentmark" title={t('Von einem KI-Agenten angelegt.')}>
                  <span aria-hidden="true">{t('KI')}</span>
                  <span className="wl-visually-hidden">{t('Von einem KI-Agenten angelegt.')}</span>
                </span>
              </>
            )}
          </h1>
          <DecideLine conflicts={conflicts.views.length} onConflicts={conflicts.open} question={question.asked} onQuestion={question.open} />
          {!trashed && (
            <button type="button" className="wl-btn" title={t('In den Papierkorb verschieben')} onClick={() => void moveToTrash()}>
              {t('Löschen')}
            </button>
          )}
        </div>
        <LostText key={id} id={id} />
        {trashed && (
          <div className="wl-notice" role="status">
            <span>{t('Diese Person liegt im Papierkorb und ist schreibgeschützt.')}</span>
            <button type="button" className="wl-btn" onClick={() => void restore()}>
              {t('Wiederherstellen')}
            </button>
          </div>
        )}
        <fieldset className="wl-fieldset">
          <legend className="wl-label">{t('Name')}</legend>
          <div className="wl-field-grid">
            {text('prefix', 'Anrede/Titel')}
            {text('firstName', 'Vorname')}
            {text('lastName', 'Nachname')}
            {text('nickname', 'Spitzname')}
          </div>
        </fieldset>
        <fieldset className="wl-fieldset">
          <legend className="wl-label">{t('Organisation')}</legend>
          <datalist id="wl-companies">
            {companies.map((c) => (
              <option key={c} value={c} />
            ))}
          </datalist>
          <datalist id="wl-departments">
            {departments.map((d) => (
              <option key={d} value={d} />
            ))}
          </datalist>
          <div className="wl-field-grid">
            {text('company', 'Firma', 'wl-companies')}
            {text('department', 'Abteilung', 'wl-departments')}
            {text('jobTitle', 'Position')}
          </div>
        </fieldset>
        {valueList('emails', 'E-Mail', EMAIL_LABELS, 'email', 'E-Mail')}
        {valueList('phones', 'Telefon', PHONE_LABELS, 'tel', 'Telefon')}
        <fieldset className="wl-fieldset" data-field="addresses">
          <legend className="wl-label">{t('Adresse')}</legend>
          {pick('addresses', 'Adresse')}
          <datalist id="wl-labels-addresses">
            {ADDRESS_LABELS.map((l) => (
              <option key={l} value={t(l)} />
            ))}
          </datalist>
          {data.addresses.map((a, i) => (
            <div key={rowId(a)} className="wl-address">
              <div className="wl-field-row">
                {addressField(i, 'label', 'Bezeichnung', 'wl-input--label')}
                {addressField(i, 'street', 'Straße', 'wl-input--grow')}
                {!trashed && (
                  <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('{field} {n} entfernen', { field: t('Adresse'), n: i + 1 })} onClick={() => set('addresses', data.addresses.filter((_, j) => j !== i))}>
                    ×
                  </button>
                )}
              </div>
              <div className="wl-field-row">
                {addressField(i, 'postalCode', 'PLZ', 'wl-input--label')}
                {addressField(i, 'city', 'Ort', 'wl-input--grow')}
              </div>
              <div className="wl-field-row">
                {addressField(i, 'region', 'Bundesland/Region', 'wl-input--grow')}
                {addressField(i, 'country', 'Land', 'wl-input--grow')}
              </div>
            </div>
          ))}
          {!trashed && (
            <button
              type="button"
              className="wl-btn wl-btn--small"
              onClick={() => set('addresses', [...data.addresses, { label: t('Arbeit'), street: '', postalCode: '', city: '', region: '', country: '' }])}
            >
              + {t('Adresse')}
            </button>
          )}
        </fieldset>
        {valueList('urls', 'Web', URL_LABELS, 'url', 'Link')}
        <fieldset className="wl-fieldset">
          <legend className="wl-label">{t('Weiteres')}</legend>
          <div className="wl-field-slot">
            <label className="wl-field" data-field="birthday">
              <span className="wl-label">{t('Geburtstag')}</span>
              <input
                className="wl-input"
                placeholder={t('TT.MM.JJJJ oder TT.MM.')}
                value={birthday}
                readOnly={trashed}
                aria-invalid={parsedBirthday === null}
                aria-describedby={parsedBirthday === null ? 'wl-birthday-error' : undefined}
                onChange={(e) => {
                  live.typeBirthday(e.target.value);
                  const b = parseBirthday(e.target.value);
                  if (b !== null) set('birthday', b);
                }}
                onBlur={() => {
                  if (parsedBirthday !== null) live.typeBirthday(formatBirthday(parsedBirthday));
                  void flush();
                }}
              />
              {parsedBirthday === null && (
                <span id="wl-birthday-error" className="wl-hint wl-hint--error">
                  {t('Datum nicht erkannt, z. B. 6.12.1980 oder 6.12. – gespeichert bleibt {value}.', {
                    value: data.birthday ? formatBirthday(data.birthday) : t('kein Geburtstag'),
                  })}
                </span>
              )}
            </label>
            {pick('birthday', 'Geburtstag')}
          </div>
          <div className="wl-field-slot">
            <label className="wl-field" data-field="note">
              <span className="wl-label">{t('Notiz')}</span>
              <textarea
                className="wl-input wl-textarea"
                value={data.note}
                readOnly={trashed}
                rows={4}
                onChange={(e) => set('note', e.target.value)}
                onBlur={() => void flush()}
              />
            </label>
            {pick('note', 'Notiz')}
          </div>
        </fieldset>
        {conflicts.dialog}
        {question.dialog}
      </main>
      <aside className="wl-sidebar" aria-label={t('Zur Person')}>
        <section>
          <h2 className="wl-sidebar__h">{t('Notizen mit {name}', { name: person.displayName })}</h2>
          <ul className="wl-cards">
            {docs.map((d) => (
              <li key={d.id} className="wl-card">
                <button type="button" className="wl-card__head" onClick={() => onOpenDocument(d.id)}>
                  <span className="wl-card__meta">{when(d.anchorAt)}</span>
                  <span className="wl-card__title">{cardTitle(d)}</span>
                </button>
              </li>
            ))}
          </ul>
          {docs.length === 0 && <p className="wl-hint">{t('Noch in keiner Notiz erwähnt. Im Text mit @ eine Person erwähnen.')}</p>}
        </section>
        {unlinked.length > 0 && (
          <section>
            <h2 className="wl-sidebar__h">{t('Name im Text, nicht verknüpft')}</h2>
            <ul className="wl-cards">
              {unlinked.map((u) => (
                <li key={u.doc.id} className="wl-card wl-card--unlinked">
                  <button
                    type="button"
                    className="wl-card__head"
                    title={t('Öffnen; in der Seitenleiste lässt sich der Name verknüpfen')}
                    onClick={() => onOpenDocument(u.doc.id)}
                  >
                    <span className="wl-card__meta">
                      {[when(u.doc.anchorAt), `„${u.found}“`, u.weak ? t('nur Vorname') : ''].filter(Boolean).join(' · ')}
                    </span>
                    <span className="wl-card__title">{cardTitle(u.doc)}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}
        <section>
          <h2 className="wl-sidebar__h">{t('Verlauf')}</h2>
          <ol className="wl-versions">
            {[...history]
              .map((v, i) => ({ v, text: describe(v, history[i - 1]) }))
              .reverse()
              .map(({ v, text }, i) => (
                <li key={`${v.validFrom}-${i}`} className="wl-version">
                  <span className="wl-card__meta">{when(v.lastEdit)}</span>
                  <span>{text}</span>
                </li>
              ))}
          </ol>
          <p className="wl-hint">{t('Zeitpunkte sind die der Bearbeitung in Weile, nicht des Wechsels selbst.')}</p>
        </section>
      </aside>
    </div>
  );
}
