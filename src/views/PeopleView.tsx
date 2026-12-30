import { getLang, t, tn } from '../i18n';
import { useEffect, useRef, useState } from 'react';
import type { WeileApi, Person } from '../api/types';
import { Menu } from '../components/Menu';
import { personStore } from '../editor/docLinkStore';
import { emptyPerson, fold, splitName } from '../lib/people';
import { useListPlace, type ListPlaceProps } from '../lib/useListPlace';
import { useSlashFocus } from '../lib/useSlashFocus';
import { parseVcards, peopleToVcards } from '../lib/vcard';

export const PEOPLE_SEARCH_DELAY_MS = 150;
/** Wert des Firmenfilters für „ohne Firma“: Firmennamen sind getrimmt, also nie ein Leerzeichen. */
const NO_COMPANY = ' ';

interface Props extends ListPlaceProps {
  api: WeileApi;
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
  return `weile-personen-${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}_${two(d.getHours())}${two(d.getMinutes())}.vcf`;
}

/** Alle Personen als .vcf in den Download-Ordner; gibt den Pfad und die Anzahl zurück. */
export async function exportVcards(api: WeileApi, now: number): Promise<{ path: string; count: number }> {
  const people = await api.listPeople();
  if (!people.length) return { path: '', count: 0 };
  return { path: await api.saveDownload(vcardFileName(now), peopleToVcards(people)), count: people.length };
}

/** Personenliste: anlegen, suchen, nach Firma filtern, nach Firma gruppiert; vCard-Import/-Export. */
export function PeopleView({ api, now, onOpen, onError, focusNew, ...at }: Props) {
  const [people, setPeople] = useState<Person[] | null>(null);
  // Suchtext und Firmenfilter, zu denen `people` gehört (die Suche läuft verzögert).
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const [companies, setCompanies] = useState<[string, number][]>([]);
  const { query, setQuery, filter: company, setFilter: setCompany, restored } = useListPlace(at, people !== null);
  const [status, setStatus] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const fileRef = useRef<HTMLInputElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  useSlashFocus(searchRef);

  // Ein KI-Agent hat etwas angelegt (MCP): Liste neu laden.
  useEffect(() => api.onDocumentsChanged(() => setReload((r) => r + 1)), [api]);

  useEffect(() => {
    api.companies().then(setCompanies, (e) => onError(t('Firmen konnten nicht geladen werden: {e}', { e: String(e) })));
  }, [api, onError, reload]);

  // Eine wiederhergestellte Suche läuft sofort, nur Getipptes wartet kurz.
  const restoredQuery = useRef(restored ? query : undefined);
  useEffect(() => {
    let alive = true;
    const delay = query && restoredQuery.current !== query ? PEOPLE_SEARCH_DELAY_MS : 0;
    restoredQuery.current = undefined;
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
          (e) => onError(t('Personen konnten nicht geladen werden: {e}', { e: String(e) })),
        ),
      delay,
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
      const target = targetIn(list);
      if (target === 'create') void create();
      else onOpen(target.id);
    } catch (err) {
      onError(t('Personen konnten nicht geladen werden: {e}', { e: String(err) }));
    }
  };

  const create = async () => {
    if (!typed) return;
    try {
      const p = await api.createPerson({ ...emptyPerson(), ...splitName(typed) });
      setQuery('');
      onOpen(p.id, true);
    } catch (err) {
      onError(t('Person konnte nicht angelegt werden: {e}', { e: String(err) }));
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
      const parts = [tn(r.created.length, '1 Person importiert', '{n} Personen importiert')];
      if (r.skipped.length)
        parts.push(t('{n} übersprungen ({list})', { n: r.skipped.length, list: r.skipped.map((s) => `${s.name}: ${s.reason}`).join('; ') }));
      if (warnings.length) parts.push(t('Hinweise: {list}', { list: warnings.join('; ') }));
      setStatus(parts.join(' · '));
      setReload((n) => n + 1);
    } catch (err) {
      onError(t('Import fehlgeschlagen: {e}', { e: String(err) }));
    } finally {
      if (fileRef.current) fileRef.current.value = '';
    }
  };

  const runExport = async () => {
    try {
      const { path, count } = await exportVcards(api, now());
      setStatus(
        count
          ? tn(count, '1 Person als vCard exportiert nach {path}', '{n} Personen als vCard exportiert nach {path}', { path })
          : t('Keine Personen zum Exportieren.'),
      );
    } catch (err) {
      onError(t('vCard-Export fehlgeschlagen: {e}', { e: String(err) }));
    }
  };

  // Nach Firma gruppiert (Firmen alphabetisch, „Ohne Firma“ zuletzt), innerhalb nach Name.
  const groups = new Map<string, Person[]>();
  [...(people ?? [])]
    .sort((a, b) => (a.company ? 0 : 1) - (b.company ? 0 : 1) || a.company.localeCompare(b.company, getLang()))
    .forEach((p) => groups.set(p.company, [...(groups.get(p.company) ?? []), p]));

  return (
    <main className="wl-people" aria-busy={people === null}>
      <div className="wl-people__head">
        <h1 className="wl-trash__title">{t('Personen')}</h1>
        <Menu
          label={t('Weitere Aktionen für Personen')}
          items={[
            { label: t('vCard importieren …'), run: () => fileRef.current?.click() },
            { label: t('Alle als vCard exportieren'), run: () => void runExport() },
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
      <div className="wl-search">
        <input
          ref={searchRef}
          type="search"
          className="wl-search__input"
          aria-label={t('Personen suchen')}
          aria-describedby="wl-people-hint"
          placeholder={t('Suchen oder neue Person anlegen …  –  Taste /')}
          autoFocus={focusNew && !restored}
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
        <select className="wl-select" aria-label={t('Firma')} value={company} onChange={(e) => setCompany(e.target.value)}>
          <option value="">{t('Alle Firmen')}</option>
          {/* Die gewählte Firma bleibt da, auch wenn inzwischen niemand mehr dort ist. */}
          {company !== '' && company !== NO_COMPANY && !companies.some(([c]) => c === company) && <option value={company}>{company} (0)</option>}
          {companies.map(([c, n]) => (
            <option key={c} value={c}>
              {c} ({n})
            </option>
          ))}
          <option value={NO_COMPANY}>{t('Ohne Firma')}</option>
        </select>
      </div>
      {status && (
        <div className="wl-notice" role="status">
          <span>{status}</span>
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => setStatus(null)}>
            ×
          </button>
        </div>
      )}
      <p id="wl-people-hint" className="wl-visually-hidden">
        {t('Enter öffnet die passende Person oder legt eine neue an.')}
      </p>
      {offerCreate && (
        <button type="button" className="wl-people__create" onClick={() => void create()}>
          <span>
            {t('Neue Person „{name}“ anlegen', { name: typed })}
          </span>
          {enterTarget === 'create' && <kbd>Enter</kbd>}
        </button>
      )}
      {people !== null && people.length === 0 && !offerCreate && (
        <p className="wl-hint">
          {query || company
            ? t('Keine passenden Personen.')
            : t('Noch keine Personen. Oben einen Namen eingeben oder über „…“ eine vCard importieren.')}
        </p>
      )}
      {[...groups.entries()].map(([c, list]) => (
        <section key={c || NO_COMPANY} aria-label={c || t('Ohne Firma')}>
          <h2 className="wl-day">{c || t('Ohne Firma')}</h2>
          <ul className="wl-people__list">
            {list.map((p) => (
              <li key={p.id}>
                <button type="button" className="wl-entry" onClick={() => onOpen(p.id)}>
                  <span className="wl-entry__main">
                    <span className="wl-entry__title">{p.displayName}</span>
                    <span className="wl-entry__snippet">{[p.department, p.jobTitle].filter(Boolean).join(' · ') || ' '}</span>
                  </span>
                  <span className="wl-people__contact">{p.emails[0]?.value ?? p.phones[0]?.value ?? ''}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </main>
  );
}
