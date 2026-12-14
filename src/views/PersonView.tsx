import { useCallback, useEffect, useRef, useState } from 'react';
import type { WeileApi, DocumentMeta, LabeledValue, Person, PersonData, PersonVersion, PostalAddress } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { docLinkStore, personStore } from '../editor/docLinkStore';
import { registerFlusher } from '../lib/pendingSaves';
import { diffPerson, formatBirthday, parseBirthday, personData } from '../lib/people';
import { formatDay, formatTime } from '../lib/time';

export const PERSON_SAVE_DELAY_MS = 500;

interface Props {
  api: WeileApi;
  id: string;
  /** Frisch angelegt: Cursor in den Vornamen. */
  autoFocus?: boolean;
  onOpenDocument: (id: string) => void;
  /** Nach dem Verschieben in den Papierkorb (App geht zur Personenliste und bietet „Rückgängig“). */
  onTrashed: (person: Person) => void;
  onError: (message: string) => void;
}

const EMAIL_LABELS = ['Arbeit', 'Privat', 'Sonstige'];
const PHONE_LABELS = ['Mobil', 'Arbeit', 'Privat', 'Fax', 'Sonstige'];
const URL_LABELS = ['Website', 'LinkedIn', 'Xing', 'Sonstige'];
const ADDRESS_LABELS = ['Arbeit', 'Privat', 'Sonstige'];

type ListKey = 'emails' | 'phones' | 'urls';

const when = (ms: number) => `${formatDay(ms)} · ${formatTime(ms)}`;

/** Eine Zeile des Verlaufs: was sich gegenüber der Fassung davor geändert hat. */
function describe(v: PersonVersion, prev: PersonVersion | undefined): string {
  if (!prev) return 'angelegt';
  if (v.deletedAt !== null && prev.deletedAt === null) return 'in den Papierkorb verschoben';
  if (v.deletedAt === null && prev.deletedAt !== null) return 'wiederhergestellt';
  const changes = diffPerson(prev.data, v.data);
  if (!changes.length) return 'gespeichert';
  return changes
    .map((c) => (c.from !== undefined ? `${c.label}: ${c.from || '–'} → ${c.to || '–'}` : `${c.label} geändert`))
    .join(' · ');
}

/** Personenseite: alle Angaben bearbeiten (speichert automatisch), dazu Notizen und Verlauf. */
export function PersonView({ api, id, autoFocus, onOpenDocument, onTrashed, onError }: Props) {
  const [person, setPerson] = useState<Person | null>(null);
  const [data, setData] = useState<PersonData | null>(null);
  const [birthday, setBirthday] = useState('');
  const [docs, setDocs] = useState<DocumentMeta[]>([]);
  const [history, setHistory] = useState<PersonVersion[]>([]);
  const [companies, setCompanies] = useState<string[]>([]);
  const [departments, setDepartments] = useState<string[]>([]);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pending = useRef<PersonData | null>(null);

  useEffect(() => {
    let alive = true;
    Promise.all([api.getPerson(id), api.personDocuments(id), api.personHistory(id), api.companies()])
      .then(([p, d, h, c]) => {
        if (!alive) return;
        setPerson(p);
        setData(personData(p));
        setBirthday(formatBirthday(p.birthday));
        docLinkStore.remember(d);
        setDocs(d);
        setHistory(h);
        setCompanies(c.map(([name]) => name));
      })
      .catch((e) => onError(`Person konnte nicht geladen werden: ${String(e)}`));
    return () => {
      alive = false;
    };
  }, [api, id, onError]);

  // Abteilungen passend zur eingetragenen Firma vorschlagen.
  const company = data?.company.trim() ?? '';
  useEffect(() => {
    api.departments(company || undefined).then(
      (d) => setDepartments(d.map(([name]) => name)),
      () => setDepartments([]),
    );
  }, [api, company]);

  const flush = useCallback((): Promise<void> => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    const d = pending.current;
    pending.current = null;
    if (!d) return Promise.resolve();
    return api
      .updatePerson(id, d)
      .then((p) => {
        personStore.remember([p]);
        setPerson(p);
        return api.personHistory(id).then(setHistory);
      })
      .catch((e) => onError(`Person nicht gespeichert: ${String(e)}`));
  }, [api, id, onError]);

  useEffect(
    () => () => {
      void flush();
    },
    [flush],
  );
  useEffect(() => registerFlusher(flush), [flush]);

  if (!person || !data) return <main className="wl-person-page" aria-busy="true" />;

  const trashed = person.deletedAt !== null;
  const change = (next: PersonData) => {
    setData(next);
    pending.current = next;
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => void flush(), PERSON_SAVE_DELAY_MS);
  };
  const set = <K extends keyof PersonData>(key: K, value: PersonData[K]) => change({ ...data, [key]: value });

  const text = (key: 'prefix' | 'firstName' | 'lastName' | 'nickname' | 'company' | 'department' | 'jobTitle', label: string, list?: string) => (
    <label className="wl-field">
      <span className="wl-label">{label}</span>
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
  );

  const valueList = (key: ListKey, title: string, labels: string[], type: string, add: string) => {
    const items = data[key];
    const update = (i: number, patch: Partial<LabeledValue>) => set(key, items.map((x, j) => (j === i ? { ...x, ...patch } : x)));
    return (
      <fieldset className="wl-fieldset">
        <legend className="wl-label">{title}</legend>
        <datalist id={`wl-labels-${key}`}>
          {labels.map((l) => (
            <option key={l} value={l} />
          ))}
        </datalist>
        {items.map((x, i) => (
          <div key={i} className="wl-field-row">
            <input
              className="wl-input wl-input--label"
              aria-label={`${title} ${i + 1}: Bezeichnung`}
              placeholder="Bezeichnung"
              list={`wl-labels-${key}`}
              value={x.label}
              readOnly={trashed}
              onChange={(e) => update(i, { label: e.target.value })}
              onBlur={() => void flush()}
            />
            <input
              className="wl-input wl-input--grow"
              type={type}
              aria-label={`${title} ${i + 1}`}
              value={x.value}
              readOnly={trashed}
              autoFocus={x.value === '' && i === items.length - 1 && !trashed}
              onChange={(e) => update(i, { value: e.target.value })}
              onBlur={() => void flush()}
            />
            {!trashed && (
              <button type="button" className="wl-btn wl-btn--quiet" aria-label={`${title} ${i + 1} entfernen`} onClick={() => set(key, items.filter((_, j) => j !== i))}>
                ×
              </button>
            )}
          </div>
        ))}
        {!trashed && (
          <button type="button" className="wl-btn wl-btn--small" onClick={() => set(key, [...items, { label: labels[0], value: '' }])}>
            + {add}
          </button>
        )}
      </fieldset>
    );
  };

  const updateAddress = (i: number, patch: Partial<PostalAddress>) =>
    set('addresses', data.addresses.map((a, j) => (j === i ? { ...a, ...patch } : a)));
  const addressField = (i: number, key: keyof PostalAddress, label: string, cls = '') => (
    <input
      className={`wl-input ${cls}`}
      aria-label={`Adresse ${i + 1}: ${label}`}
      placeholder={label}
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
      onTrashed(await api.trashPerson(id));
    } catch (e) {
      onError(`Verschieben in den Papierkorb fehlgeschlagen: ${String(e)}`);
    }
  };
  const restore = () =>
    api.restorePerson(id).then(
      (p) => {
        personStore.remember([p]);
        setPerson(p);
        return api.personHistory(id).then(setHistory);
      },
      (e) => onError(`Wiederherstellen fehlgeschlagen: ${String(e)}`),
    );

  return (
    <div className="wl-docwrap">
      <main className="wl-person-page">
        <div className="wl-doc__head">
          <h1 className="wl-person-page__name">{person.displayName}</h1>
          {!trashed && (
            <button type="button" className="wl-btn" title="In den Papierkorb verschieben" onClick={() => void moveToTrash()}>
              Löschen
            </button>
          )}
        </div>
        {trashed && (
          <div className="wl-notice" role="status">
            <span>Diese Person liegt im Papierkorb und ist schreibgeschützt.</span>
            <button type="button" className="wl-btn" onClick={() => void restore()}>
              Wiederherstellen
            </button>
          </div>
        )}
        <fieldset className="wl-fieldset">
          <legend className="wl-label">Name</legend>
          <div className="wl-field-grid">
            {text('prefix', 'Anrede/Titel')}
            {text('firstName', 'Vorname')}
            {text('lastName', 'Nachname')}
            {text('nickname', 'Spitzname')}
          </div>
        </fieldset>
        <fieldset className="wl-fieldset">
          <legend className="wl-label">Organisation</legend>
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
        <fieldset className="wl-fieldset">
          <legend className="wl-label">Adresse</legend>
          <datalist id="wl-labels-addresses">
            {ADDRESS_LABELS.map((l) => (
              <option key={l} value={l} />
            ))}
          </datalist>
          {data.addresses.map((_, i) => (
            <div key={i} className="wl-address">
              <div className="wl-field-row">
                {addressField(i, 'label', 'Bezeichnung', 'wl-input--label')}
                {addressField(i, 'street', 'Straße', 'wl-input--grow')}
                {!trashed && (
                  <button type="button" className="wl-btn wl-btn--quiet" aria-label={`Adresse ${i + 1} entfernen`} onClick={() => set('addresses', data.addresses.filter((_, j) => j !== i))}>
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
              onClick={() => set('addresses', [...data.addresses, { label: 'Arbeit', street: '', postalCode: '', city: '', region: '', country: '' }])}
            >
              + Adresse
            </button>
          )}
        </fieldset>
        {valueList('urls', 'Web', URL_LABELS, 'url', 'Link')}
        <fieldset className="wl-fieldset">
          <legend className="wl-label">Weiteres</legend>
          <label className="wl-field">
            <span className="wl-label">Geburtstag</span>
            <input
              className="wl-input"
              placeholder="TT.MM.JJJJ oder TT.MM."
              value={birthday}
              readOnly={trashed}
              aria-invalid={parsedBirthday === null}
              aria-describedby={parsedBirthday === null ? 'wl-birthday-error' : undefined}
              onChange={(e) => {
                setBirthday(e.target.value);
                const b = parseBirthday(e.target.value);
                if (b !== null) set('birthday', b);
              }}
              onBlur={() => {
                if (parsedBirthday !== null) setBirthday(formatBirthday(parsedBirthday));
                void flush();
              }}
            />
            {parsedBirthday === null && (
              <span id="wl-birthday-error" className="wl-hint wl-hint--error">
                Datum nicht erkannt, z. B. 6.12.1980 oder 6.12. – gespeichert bleibt {data.birthday ? formatBirthday(data.birthday) : 'kein Geburtstag'}.
              </span>
            )}
          </label>
          <label className="wl-field">
            <span className="wl-label">Notiz</span>
            <textarea
              className="wl-input wl-textarea"
              value={data.note}
              readOnly={trashed}
              rows={4}
              onChange={(e) => set('note', e.target.value)}
              onBlur={() => void flush()}
            />
          </label>
        </fieldset>
      </main>
      <aside className="wl-sidebar" aria-label="Zur Person">
        <section>
          <h2 className="wl-sidebar__h">Notizen mit {person.displayName}</h2>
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
          {docs.length === 0 && <p className="wl-hint">Noch in keiner Notiz erwähnt. Im Text mit @ eine Person erwähnen.</p>}
        </section>
        <section>
          <h2 className="wl-sidebar__h">Verlauf</h2>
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
          <p className="wl-hint">Zeitpunkte sind die der Bearbeitung in Weile, nicht des Wechsels selbst.</p>
        </section>
      </aside>
    </div>
  );
}
