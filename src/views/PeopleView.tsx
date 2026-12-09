import { useEffect, useRef, useState } from 'react';
import type { ContextApi, Person } from '../api/types';
import { personStore } from '../editor/docLinkStore';
import { isTyping } from '../lib/keys';
import { emptyPerson, splitName } from '../lib/people';
import { parseVcards, peopleToVcards } from '../lib/vcard';

export const PEOPLE_SEARCH_DELAY_MS = 150;
/** Wert des Firmenfilters für „ohne Firma“: Firmennamen sind getrimmt, also nie ein Leerzeichen. */
const NO_COMPANY = ' ';

interface Props {
  api: ContextApi;
  now: () => number;
  onOpen: (id: string, fresh?: boolean) => void;
  onError: (message: string) => void;
  /** Feld „Neue Person“ beim Öffnen fokussieren (Befehl „Neue Person“). */
  focusNew?: boolean;
}

const two = (n: number) => String(n).padStart(2, '0');

/** Dateiname für den vCard-Export, lokale Zeit. */
export function vcardFileName(now: number): string {
  const d = new Date(now);
  return `context-personen-${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}_${two(d.getHours())}${two(d.getMinutes())}.vcf`;
}

/** Alle Personen als .vcf in den Download-Ordner; gibt den Pfad und die Anzahl zurück. */
export async function exportVcards(api: ContextApi, now: number): Promise<{ path: string; count: number }> {
  const people = await api.listPeople();
  if (!people.length) return { path: '', count: 0 };
  return { path: await api.saveDownload(vcardFileName(now), peopleToVcards(people)), count: people.length };
}

/** Personenliste: anlegen, suchen, nach Firma filtern, nach Firma gruppiert; vCard-Import/-Export. */
export function PeopleView({ api, now, onOpen, onError, focusNew }: Props) {
  const [people, setPeople] = useState<Person[] | null>(null);
  const [companies, setCompanies] = useState<[string, number][]>([]);
  const [query, setQuery] = useState('');
  const [company, setCompany] = useState('');
  const [newName, setNewName] = useState('');
  const [status, setStatus] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const fileRef = useRef<HTMLInputElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  // „/“ springt ins Suchfeld (wie in der Timeline).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target) && searchRef.current) {
        e.preventDefault();
        searchRef.current.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  // Ein KI-Agent hat etwas angelegt (MCP): Liste neu laden.
  useEffect(() => api.onDocumentsChanged(() => setReload((r) => r + 1)), [api]);

  useEffect(() => {
    api.companies().then(setCompanies, (e) => onError(`Firmen konnten nicht geladen werden: ${String(e)}`));
  }, [api, onError, reload]);

  useEffect(() => {
    let alive = true;
    const c = company === '' ? undefined : company === NO_COMPANY ? '' : company;
    const timer = setTimeout(
      () =>
        api.listPeople(query.trim() || undefined, c).then(
          (p) => {
            if (!alive) return;
            personStore.remember(p);
            setPeople(p);
          },
          (e) => onError(`Personen konnten nicht geladen werden: ${String(e)}`),
        ),
      query ? PEOPLE_SEARCH_DELAY_MS : 0,
    );
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, query, company, onError, reload]);

  const create = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = newName.trim();
    if (!name) return;
    try {
      const p = await api.createPerson({ ...emptyPerson(), ...splitName(name) });
      setNewName('');
      onOpen(p.id, true);
    } catch (err) {
      onError(`Person konnte nicht angelegt werden: ${String(err)}`);
    }
  };

  const importFiles = async (files: FileList | null) => {
    if (!files?.length) return;
    try {
      const texts = await Promise.all([...files].map((f) => f.text()));
      const parsed = texts.map(parseVcards);
      const list = parsed.flatMap((p) => p.people);
      const warnings = parsed.flatMap((p) => p.warnings);
      const r = await api.importPeople(list);
      const parts = [r.created.length === 1 ? '1 Person importiert' : `${r.created.length} Personen importiert`];
      if (r.skipped.length) parts.push(`${r.skipped.length} übersprungen (${r.skipped.map((s) => `${s.name}: ${s.reason}`).join('; ')})`);
      if (warnings.length) parts.push(`Hinweise: ${warnings.join('; ')}`);
      setStatus(parts.join(' · '));
      setReload((n) => n + 1);
    } catch (err) {
      onError(`Import fehlgeschlagen: ${String(err)}`);
    } finally {
      if (fileRef.current) fileRef.current.value = '';
    }
  };

  const runExport = async () => {
    try {
      const { path, count } = await exportVcards(api, now());
      setStatus(count ? `${count === 1 ? '1 Person' : `${count} Personen`} als vCard exportiert nach ${path}` : 'Keine Personen zum Exportieren.');
    } catch (err) {
      onError(`vCard-Export fehlgeschlagen: ${String(err)}`);
    }
  };

  // Nach Firma gruppiert (Firmen alphabetisch, „Ohne Firma“ zuletzt), innerhalb nach Name.
  const groups = new Map<string, Person[]>();
  [...(people ?? [])]
    .sort((a, b) => (a.company ? 0 : 1) - (b.company ? 0 : 1) || a.company.localeCompare(b.company, 'de'))
    .forEach((p) => groups.set(p.company, [...(groups.get(p.company) ?? []), p]));

  return (
    <main className="ctx-people" aria-busy={people === null}>
      <div className="ctx-people__head">
        <h1 className="ctx-trash__title">Personen</h1>
        <span className="ctx-trash__actions">
          <button type="button" className="ctx-btn" onClick={() => fileRef.current?.click()}>
            vCard importieren …
          </button>
          <button type="button" className="ctx-btn" onClick={() => void runExport()}>
            vCard exportieren
          </button>
        </span>
        <input
          ref={fileRef}
          type="file"
          accept=".vcf,text/vcard,text/x-vcard"
          multiple
          hidden
          data-testid="vcard-file"
          onChange={(e) => void importFiles(e.target.files)}
        />
      </div>
      <form className="ctx-people__new" onSubmit={(e) => void create(e)}>
        <label htmlFor="ctx-new-person" className="ctx-visually-hidden">
          Neue Person
        </label>
        <input
          id="ctx-new-person"
          className="ctx-search__input"
          placeholder="Neue Person: Vor- und Nachname"
          autoFocus={focusNew}
          value={newName}
          onChange={(e) => setNewName(e.target.value)}
        />
        <button type="submit" className="ctx-btn ctx-btn--primary" disabled={!newName.trim()}>
          Anlegen
        </button>
      </form>
      <div className="ctx-search">
        <input
          ref={searchRef}
          type="search"
          className="ctx-search__input"
          aria-label="Personen suchen"
          placeholder="Suchen … (Name, Firma, Abteilung, E-Mail, Telefon)  –  Taste /"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && query) {
              e.stopPropagation();
              setQuery('');
            }
          }}
        />
        <select className="ctx-select" aria-label="Firma" value={company} onChange={(e) => setCompany(e.target.value)}>
          <option value="">Alle Firmen</option>
          {companies.map(([c, n]) => (
            <option key={c} value={c}>
              {c} ({n})
            </option>
          ))}
          <option value={NO_COMPANY}>Ohne Firma</option>
        </select>
      </div>
      {status && (
        <div className="ctx-notice" role="status">
          <span>{status}</span>
          <button type="button" className="ctx-btn ctx-btn--quiet" aria-label="Hinweis schließen" onClick={() => setStatus(null)}>
            ×
          </button>
        </div>
      )}
      {people !== null && people.length === 0 && (
        <p className="ctx-hint">{query || company ? 'Keine passenden Personen.' : 'Noch keine Personen. Oben einen Namen eingeben oder eine vCard importieren.'}</p>
      )}
      {[...groups.entries()].map(([c, list]) => (
        <section key={c || NO_COMPANY} aria-label={c || 'Ohne Firma'}>
          <h2 className="ctx-day">{c || 'Ohne Firma'}</h2>
          <ul className="ctx-people__list">
            {list.map((p) => (
              <li key={p.id}>
                <button type="button" className="ctx-entry" onClick={() => onOpen(p.id)}>
                  <span className="ctx-entry__main">
                    <span className="ctx-entry__title">{p.displayName}</span>
                    <span className="ctx-entry__snippet">{[p.department, p.jobTitle].filter(Boolean).join(' · ') || ' '}</span>
                  </span>
                  <span className="ctx-people__contact">{p.emails[0]?.value ?? p.phones[0]?.value ?? ''}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </main>
  );
}
