import { useEffect, useRef, useState } from 'react';
import type { ContextApi, Person } from '../api/types';
import { Menu } from '../components/Menu';
import { personStore } from '../editor/docLinkStore';
import { isTyping } from '../lib/keys';
import { emptyPerson, fold, splitName } from '../lib/people';
import { parseVcards, peopleToVcards } from '../lib/vcard';

export const PEOPLE_SEARCH_DELAY_MS = 150;
/** Wert des Firmenfilters für „ohne Firma“: Firmennamen sind getrimmt, also nie ein Leerzeichen. */
const NO_COMPANY = ' ';

interface Props {
  api: ContextApi;
  now: () => number;
  onOpen: (id: string, fresh?: boolean) => void;
  onError: (message: string) => void;
  /** Such- und Anlegefeld beim Öffnen fokussieren (Befehl „Neue Person“). */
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
  // Suchtext und Firmenfilter, zu denen `people` gehört (die Suche läuft verzögert).
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const [companies, setCompanies] = useState<[string, number][]>([]);
  const [query, setQuery] = useState('');
  const [company, setCompany] = useState('');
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
            setLoadedFor(`${company}\n${query.trim()}`);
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

  // Ein Feld für beides: tippen filtert; passt kein Name genau, wird Anlegen angeboten.
  const typed = query.trim().replace(/\s+/g, ' ');
  const fresh = loadedFor === `${company}\n${query.trim()}`;
  const exact = typed ? (people ?? []).find((p) => fold(p.displayName) === fold(typed)) : undefined;
  const offerCreate = typed !== '' && !exact;
  // Enter: die genau passende Person, sonst der erste Treffer, sonst neu anlegen.
  const targetIn = (list: Person[]): 'create' | Person =>
    list.find((p) => fold(p.displayName) === fold(typed)) ?? list[0] ?? 'create';
  const enterTarget = typed && fresh && people ? targetIn(people) : null;

  const onEnter = async () => {
    if (!typed) return;
    try {
      // Noch nicht geladen (schnell getippt): erst das passende Ergebnis holen, nicht das alte nehmen.
      const list = fresh && people ? people : await api.listPeople(typed, company === '' ? undefined : company === NO_COMPANY ? '' : company);
      const t = targetIn(list);
      if (t === 'create') void create();
      else onOpen(t.id);
    } catch (err) {
      onError(`Personen konnten nicht geladen werden: ${String(err)}`);
    }
  };

  const create = async () => {
    if (!typed) return;
    try {
      const p = await api.createPerson({ ...emptyPerson(), ...splitName(typed) });
      setQuery('');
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
        <Menu
          label="Weitere Aktionen für Personen"
          items={[
            { label: 'vCard importieren …', run: () => fileRef.current?.click() },
            { label: 'Alle als vCard exportieren', run: () => void runExport() },
          ]}
        />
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
      <div className="ctx-search">
        <input
          ref={searchRef}
          type="search"
          className="ctx-search__input"
          aria-label="Personen suchen"
          aria-describedby="ctx-people-hint"
          placeholder="Suchen oder neue Person anlegen …  –  Taste /"
          autoFocus={focusNew}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && query) {
              e.stopPropagation();
              setQuery('');
            } else if (e.key === 'Enter' && typed) {
              e.preventDefault();
              void onEnter();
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
      <p id="ctx-people-hint" className="ctx-visually-hidden">
        Enter öffnet die passende Person oder legt eine neue an.
      </p>
      {offerCreate && (
        <button type="button" className="ctx-people__create" onClick={() => void create()}>
          <span>
            Neue Person „{typed}“ anlegen
          </span>
          {enterTarget === 'create' && <kbd>Enter</kbd>}
        </button>
      )}
      {people !== null && people.length === 0 && !offerCreate && (
        <p className="ctx-hint">
          {query || company ? 'Keine passenden Personen.' : 'Noch keine Personen. Oben einen Namen eingeben oder über „…“ eine vCard importieren.'}
        </p>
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
