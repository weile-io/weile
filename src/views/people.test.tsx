import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson, PersonData, WeileApi } from '../api/types';
import { App } from '../App';
import { thenHint } from '../components/ContextSidebar';
import { buildExportFiles } from '../lib/export';
import { completePerson, emptyPerson } from '../lib/people';
import { formatTime, HOUR } from '../lib/time';
import { parseVcards } from '../lib/vcard';
import { clearLost, unsavedTexts } from '../lib/pendingSaves';
import { PERSON_SAVE_DELAY_MS } from '../lib/livePerson';
import { vcardFileName } from './PeopleView';
import { appMenu, chooseFromMenu } from '../test/menu';

// BlockNote braucht ein echtes DOM; für den Export reicht eine einfache Umwandlung.
vi.mock('@blocknote/core', () => ({
  BlockNoteEditor: { create: () => ({ blocksToMarkdownLossy: (b: BlockJson[]) => JSON.stringify(b.map((x) => x.content)) }) },
}));

// Die Prüfung, ob BlockNote einen Block laden kann, braucht das echte; siehe `editor/loadable.dom.test.tsx`.
vi.mock('../editor/loadable', () => ({ loadable: (b: BlockJson[]) => b }));

vi.mock('../editor/Editor', () => ({
  Editor: (props: { initialBlocks: BlockJson[] }) => <div data-testid="editor">{props.initialBlocks.length} Blöcke</div>,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const mention = (personId: string) => ({ type: 'personMention', props: { personId } });
const text = (t: string) => ({ type: 'text', text: t, styles: {} });
const para = (id: string, ...content: unknown[]): BlockJson => ({ id, type: 'paragraph', props: {}, content, children: [] });

async function world() {
  let t = BASE - 10 * HOUR;
  const api = createMemoryApi(() => t);
  const set = (ms: number) => (t = ms);
  const anna = await api.createPerson(
    completePerson({ firstName: 'Anna', lastName: 'Müller', company: 'ACME', department: 'Einkauf', emails: [{ label: 'Arbeit', value: 'anna@acme.example' }] }),
  );
  const bernd = await api.createPerson(completePerson({ firstName: 'Bernd', lastName: 'Albers', company: 'ACME', department: 'Vertrieb', jobTitle: 'Leitung' }));
  const clara = await api.createPerson(completePerson({ firstName: 'Clara', lastName: 'Zander' }));
  const meeting = await api.createDocument('Europe/Berlin', BASE);
  await api.setTitle(meeting.id, 'Meeting');
  await api.saveDocument(meeting.id, [para('a', text('Mit '), mention(anna.id), text(' und '), mention(bernd.id))]);
  const call = await api.createDocument('Europe/Berlin', BASE + HOUR);
  await api.setTitle(call.id, 'Anruf');
  await api.saveDocument(call.id, [para('b', mention(anna.id))]);
  // Nach den Notizen wechselt Anna die Abteilung.
  set(BASE + 2 * HOUR);
  await api.updatePerson(anna.id, { ...emptyPerson(), ...(await api.getPerson(anna.id)), department: 'Vertrieb' });
  set(BASE + 3 * HOUR);
  return { api, set, ids: { anna: anna.id, bernd: bernd.id, clara: clara.id, meeting: meeting.id, call: call.id }, now: () => BASE + 3 * HOUR };
}

async function openPeople(api: WeileApi, now: () => number) {
  render(<App api={api} now={now} />);
  await screen.findByRole('button', { name: /Meeting/ });
  fireEvent.click(screen.getByRole('button', { name: 'Personen' }));
  await screen.findByRole('button', { name: /Anna Müller/ });
}

describe('Personenliste', () => {
  it('gruppiert nach Firma, sucht, filtert nach Firma und „ohne Firma“', async () => {
    const { api, now } = await world();
    await openPeople(api, now);
    const acme = screen.getByRole('region', { name: 'ACME' });
    expect(within(acme).getAllByRole('button').map((b) => b.textContent)).toEqual([
      expect.stringContaining('Bernd Albers'),
      expect.stringContaining('Anna Müller'),
    ]);
    expect(within(acme).getByText('Vertrieb · Leitung')).toBeInTheDocument();
    expect(within(acme).getByText('anna@acme.example')).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Ohne Firma' })).getByText('Clara Zander')).toBeInTheDocument();

    const search = screen.getByRole('searchbox', { name: 'Personen suchen' });
    fireEvent.change(search, { target: { value: 'muller' } });
    await waitFor(() => expect(screen.queryByText('Bernd Albers')).toBeNull());
    expect(screen.getByText('Anna Müller')).toBeInTheDocument();
    fireEvent.change(search, { target: { value: 'gibtsnicht' } });
    expect(await screen.findByRole('button', { name: /Neue Person „gibtsnicht“ anlegen/ })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('Anna Müller')).toBeNull());
    fireEvent.keyDown(search, { key: 'Escape' });
    expect(search).toHaveValue('');

    const firm = screen.getByRole('combobox', { name: 'Firma' });
    expect(within(firm).getByRole('option', { name: 'ACME (2)' })).toBeInTheDocument();
    fireEvent.change(firm, { target: { value: ' ' } });
    // Erst auf das neue Ergebnis warten: davor zeigt die Liste noch das leere Suchergebnis.
    expect(await screen.findByText('Clara Zander')).toBeInTheDocument();
    expect(screen.queryByText('Anna Müller')).toBeNull();
    fireEvent.change(firm, { target: { value: 'ACME' } });
    expect(await screen.findByText('Anna Müller')).toBeInTheDocument();
    expect(screen.queryByText('Clara Zander')).toBeNull();
  });

  it('„/“ springt ins Suchfeld; leere Liste zeigt Hinweis', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Personen' }));
    expect(await screen.findByText(/Noch keine Personen/)).toBeInTheDocument();
    fireEvent.keyDown(window, { key: '/' });
    expect(screen.getByRole('searchbox', { name: 'Personen suchen' })).toHaveFocus();
  });

  it('legt eine Person per Name an und öffnet sie mit Cursor im Vornamen', async () => {
    const { api, now } = await world();
    await openPeople(api, now);
    const field = screen.getByRole('searchbox', { name: 'Personen suchen' });
    expect(screen.queryByRole('button', { name: /anlegen/ })).toBeNull();
    fireEvent.change(field, { target: { value: 'Dora Maria Öztürk' } });
    fireEvent.click(screen.getByRole('button', { name: 'Neue Person „Dora Maria Öztürk“ anlegen' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Dora Maria Öztürk' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Vorname' })).toHaveValue('Dora Maria');
    expect(screen.getByRole('textbox', { name: 'Vorname' })).toHaveFocus();
    expect(screen.getByRole('textbox', { name: 'Nachname' })).toHaveValue('Öztürk');
  });

  it('Enter öffnet die passende Person, den ersten Treffer oder legt neu an', async () => {
    const { api, now } = await world();
    await openPeople(api, now);
    const field = screen.getByRole('searchbox', { name: 'Personen suchen' });
    // Genau passender Name: kein Anlegen-Angebot, Enter öffnet die Person.
    fireEvent.change(field, { target: { value: '  anna   müller ' } });
    await waitFor(() => expect(screen.queryByText('Bernd Albers')).toBeNull());
    expect(screen.queryByRole('button', { name: /anlegen/ })).toBeNull();
    fireEvent.keyDown(field, { key: 'Enter' });
    expect(await screen.findByRole('heading', { level: 1, name: 'Anna Müller' })).toBeInTheDocument();

    // Teiltreffer: Anlegen wird angeboten, Enter öffnet aber den ersten Treffer.
    fireEvent.click(screen.getByRole('button', { name: 'Personen' }));
    const again = await screen.findByRole('searchbox', { name: 'Personen suchen' });
    fireEvent.change(again, { target: { value: 'Clara' } });
    await waitFor(() => expect(screen.queryByText('Bernd Albers')).toBeNull());
    expect(screen.getByRole('button', { name: 'Neue Person „Clara“ anlegen' })).not.toHaveTextContent('Enter');
    fireEvent.keyDown(again, { key: 'Enter' });
    expect(await screen.findByRole('heading', { level: 1, name: 'Clara Zander' })).toBeInTheDocument();

    // Kein Treffer: Enter legt an.
    fireEvent.click(screen.getByRole('button', { name: 'Personen' }));
    const third = await screen.findByRole('searchbox', { name: 'Personen suchen' });
    fireEvent.change(third, { target: { value: 'Erika Neu' } });
    const offer = await screen.findByRole('button', { name: /Neue Person „Erika Neu“ anlegen/ });
    await waitFor(() => expect(offer).toHaveTextContent('Enter')); // sobald klar ist, dass niemand passt
    fireEvent.keyDown(third, { key: 'Enter' });
    expect(await screen.findByRole('heading', { level: 1, name: 'Erika Neu' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Vorname' })).toHaveValue('Erika');
  });

  it('Enter direkt nach dem Tippen nimmt das neue Ergebnis, nicht das alte', async () => {
    const { api, now } = await world();
    await openPeople(api, now);
    const field = screen.getByRole('searchbox', { name: 'Personen suchen' });
    fireEvent.change(field, { target: { value: 'Clara' } });
    fireEvent.keyDown(field, { key: 'Enter' }); // Liste zeigt noch alle, zuerst Bernd – gesucht wird aber neu
    expect(await screen.findByRole('heading', { level: 1, name: 'Clara Zander' })).toBeInTheDocument();
  });

  it('Befehl „Neue Person“ fokussiert das Namensfeld', async () => {
    const { api, now } = await world();
    render(<App api={api} now={now} />);
    await screen.findByRole('button', { name: /Meeting/ });
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'neue person' } });
    fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Enter' });
    expect(await screen.findByRole('searchbox', { name: 'Personen suchen' })).toHaveFocus();
  });

  it('vCard-Import legt an, überspringt Vorhandenes und meldet Hinweise', async () => {
    const { api, now } = await world();
    await openPeople(api, now);
    const vcf = [
      'BEGIN:VCARD\nFN:Anna Müller\nEND:VCARD',
      'BEGIN:VCARD\nN:Neu;Erika;;;\nORG:Beta;Labor\nBDAY:1980-02-30\nEND:VCARD',
    ].join('\n');
    const file = new File([vcf], 'kontakte.vcf', { type: 'text/vcard' });
    Object.defineProperty(file, 'text', { value: () => Promise.resolve(vcf) });
    fireEvent.change(screen.getByTestId('vcard-file'), { target: { files: [file] } });
    const status = await screen.findByText(/1 Person importiert/);
    expect(status.textContent).toContain('1 übersprungen (Anna Müller: gleicher Name schon vorhanden)');
    expect(status.textContent).toContain('Hinweise: Erika Neu: Geburtstag');
    expect(await screen.findByRole('region', { name: 'Beta' })).toBeInTheDocument();
    expect((await api.listPeople('erika'))[0].department).toBe('Labor');
    fireEvent.click(screen.getByRole('button', { name: 'Hinweis schließen' }));
    expect(screen.queryByText(/importiert/)).toBeNull();
  });

  it('vCard-Export schreibt alle Personen in eine Datei', async () => {
    const { api, now } = await world();
    await openPeople(api, now);
    await chooseFromMenu('Weitere Aktionen für Personen', 'Alle als vCard exportieren');
    expect(await screen.findByText(/3 Personen als vCard exportiert/)).toBeInTheDocument();
    const [d] = (api as ReturnType<typeof createMemoryApi>).downloads;
    expect(d.name).toBe(vcardFileName(now()));
    expect(d.name).toMatch(/^weile-personen-2026-12-06_\d{4}\.vcf$/);
    expect(parseVcards(d.text).people.map((p) => p.lastName)).toEqual(['Albers', 'Müller', 'Zander']);
  });

  it('vCard-Export ohne Personen und über die Befehlspalette', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'als vcard' } });
    fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Enter' });
    expect(await screen.findByText('Keine Personen zum Exportieren.')).toBeInTheDocument();
  });
});

describe('Personenseite', () => {
  it('speichert Änderungen verzögert, schlägt Firma/Abteilung vor und zeigt Notizen und Verlauf', async () => {
    const { api, set, ids, now } = await world();
    await openPeople(api, now);
    fireEvent.click(screen.getByRole('button', { name: /Anna Müller/ }));
    await screen.findByRole('heading', { level: 1, name: 'Anna Müller' });
    const side = screen.getByRole('complementary', { name: 'Zur Person' });
    expect(within(side).getAllByRole('button').map((b) => b.textContent)).toEqual([expect.stringContaining('Anruf'), expect.stringContaining('Meeting')]);
    expect(within(side).getByText('Abteilung: Einkauf → Vertrieb')).toBeInTheDocument();
    expect(within(side).getByText('angelegt')).toBeInTheDocument();
    expect(document.querySelector('#wl-companies option')).toHaveAttribute('value', 'ACME');
    await waitFor(() => expect(document.querySelectorAll('#wl-departments option')).toHaveLength(1));
    expect(document.querySelector('#wl-departments option')).toHaveAttribute('value', 'Vertrieb');

    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      set(BASE + 4 * HOUR);
      fireEvent.change(screen.getByRole('textbox', { name: 'Nachname' }), { target: { value: 'Schmidt' } });
      fireEvent.change(screen.getByRole('textbox', { name: 'Position' }), { target: { value: 'Leitung' } });
      expect((await api.getPerson(ids.anna)).lastName).toBe('Müller');
      await act(async () => {
        vi.advanceTimersByTime(PERSON_SAVE_DELAY_MS);
      });
    } finally {
      vi.useRealTimers();
    }
    expect(await screen.findByRole('heading', { level: 1, name: 'Anna Schmidt' })).toBeInTheDocument();
    expect((await api.getPerson(ids.anna)).jobTitle).toBe('Leitung');
    expect(await within(side).findByText('Nachname: Müller → Schmidt · Position: – → Leitung')).toBeInTheDocument();

    fireEvent.click(within(side).getByRole('button', { name: /Meeting/ }));
    expect(await screen.findByDisplayValue('Meeting')).toBeInTheDocument();
  });

  it('Listen: E-Mail, Telefon, Adresse und Web hinzufügen und entfernen; Speichern beim Verlassen des Feldes', async () => {
    const { api, ids, now } = await world();
    await openPeople(api, now);
    fireEvent.click(screen.getByRole('button', { name: /Clara Zander/ }));
    await screen.findByRole('heading', { level: 1, name: 'Clara Zander' });

    fireEvent.click(screen.getByRole('button', { name: '+ Telefon' }));
    const tel = screen.getByRole('textbox', { name: 'Telefon 1' });
    expect(tel).toHaveFocus();
    expect(screen.getByRole('combobox', { name: 'Telefon 1: Bezeichnung' })).toHaveValue('Mobil');
    fireEvent.change(tel, { target: { value: '0170 1' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'Telefon 1: Bezeichnung' }), { target: { value: 'Privat' } });
    fireEvent.blur(tel);
    await waitFor(async () => expect((await api.getPerson(ids.clara)).phones).toEqual([{ label: 'Privat', value: '0170 1' }]));

    fireEvent.click(screen.getByRole('button', { name: '+ E-Mail' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'E-Mail 1' }), { target: { value: 'c@z.example' } });
    fireEvent.click(screen.getByRole('button', { name: '+ Link' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Web 1' }), { target: { value: 'https://z.example' } });
    fireEvent.click(screen.getByRole('button', { name: '+ Adresse' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Adresse 1: Straße' }), { target: { value: 'Gasse 3' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Adresse 1: PLZ' }), { target: { value: '1010' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Adresse 1: Ort' }), { target: { value: 'Wien' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Adresse 1: Land' }), { target: { value: 'Österreich' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Adresse 1: Bundesland/Region' }), { target: { value: 'Wien' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Notiz' }), { target: { value: 'Mag Tee' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Spitzname' }), { target: { value: 'Clari' } });
    fireEvent.blur(screen.getByRole('textbox', { name: 'Spitzname' }));
    await waitFor(async () => expect((await api.getPerson(ids.clara)).note).toBe('Mag Tee'));
    const saved = await api.getPerson(ids.clara);
    expect(saved.emails).toEqual([{ label: 'Arbeit', value: 'c@z.example' }]);
    expect(saved.urls).toEqual([{ label: 'Website', value: 'https://z.example' }]);
    expect(saved.addresses).toEqual([{ label: 'Arbeit', street: 'Gasse 3', postalCode: '1010', city: 'Wien', region: 'Wien', country: 'Österreich' }]);
    expect(saved.nickname).toBe('Clari');

    fireEvent.click(screen.getByRole('button', { name: 'Telefon 1 entfernen' }));
    fireEvent.click(screen.getByRole('button', { name: 'Adresse 1 entfernen' }));
    fireEvent.click(screen.getByRole('button', { name: 'Personen' }));
    await screen.findByRole('searchbox', { name: 'Personen suchen' });
    await waitFor(async () => expect((await api.getPerson(ids.clara)).phones).toEqual([]));
    expect((await api.getPerson(ids.clara)).addresses).toEqual([]);
  });

  it('Geburtstag: deutsche Eingabe, Fehlerhinweis, ungültige Eingabe wird nicht gespeichert', async () => {
    const { api, ids, now } = await world();
    await openPeople(api, now);
    fireEvent.click(screen.getByRole('button', { name: /Clara Zander/ }));
    const field = await screen.findByRole('textbox', { name: /Geburtstag/ });
    fireEvent.change(field, { target: { value: '31.02.1980' } });
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText(/Datum nicht erkannt.*kein Geburtstag/)).toBeInTheDocument();
    fireEvent.change(field, { target: { value: '06.12.1980' } });
    expect(field).toHaveAttribute('aria-invalid', 'false');
    fireEvent.blur(field);
    expect(field).toHaveValue('6.12.1980');
    await waitFor(async () => expect((await api.getPerson(ids.clara)).birthday).toBe('1980-12-06'));
    fireEvent.change(field, { target: { value: 'kaputt' } });
    expect(screen.getByText(/gespeichert bleibt 6.12.1980/)).toBeInTheDocument();
    fireEvent.blur(field);
    expect(field).toHaveValue('kaputt');
  });

  it('Löschen mit Rückgängig; im Papierkorb schreibgeschützt und wiederherstellbar', async () => {
    const { api, ids, now } = await world();
    await openPeople(api, now);
    fireEvent.click(screen.getByRole('button', { name: /Clara Zander/ }));
    await screen.findByRole('heading', { level: 1, name: 'Clara Zander' });
    fireEvent.click(screen.getByRole('button', { name: 'Löschen' }));
    expect(await screen.findByText('„Clara Zander“ liegt jetzt im Papierkorb.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: /Clara Zander/ })).toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'Rückgängig' }));
    expect(await screen.findByRole('button', { name: /Clara Zander/ })).toBeInTheDocument();

    await api.trashPerson(ids.clara);
    await appMenu('Papierkorb');
    fireEvent.keyDown(window, { key: '[', ctrlKey: true }); // Personenliste
    fireEvent.keyDown(window, { key: '[', ctrlKey: true }); // Clara
    expect(await screen.findByText('Diese Person liegt im Papierkorb und ist schreibgeschützt.')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Vorname' })).toHaveAttribute('readonly');
    expect(screen.queryByRole('button', { name: '+ E-Mail' })).toBeNull();
    expect(screen.getAllByText('in den Papierkorb verschoben')).toHaveLength(2); // zweimal gelöscht
    fireEvent.click(screen.getByRole('button', { name: 'Wiederherstellen' }));
    await waitFor(() => expect(screen.queryByText(/liegt im Papierkorb/)).toBeNull());
    expect(screen.getAllByText('wiederhergestellt')).toHaveLength(2);
  });

  it('meldet Fehler beim Laden und Speichern', async () => {
    const { api, now } = await world();
    api.updatePerson = () => Promise.reject(new Error('voll'));
    await openPeople(api, now);
    fireEvent.click(screen.getByRole('button', { name: /Clara Zander/ }));
    const first = await screen.findByRole('textbox', { name: 'Vorname' });
    fireEvent.change(first, { target: { value: 'Klara' } });
    fireEvent.blur(first);
    expect(await screen.findByRole('alert')).toHaveTextContent('Person nicht gespeichert');
    api.getPerson = () => Promise.reject(new Error('weg'));
    fireEvent.click(screen.getByRole('button', { name: 'Personen' }));
    fireEvent.click(await screen.findByRole('button', { name: /Anna Müller/ }));
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Person konnte nicht geladen werden'));
  });
});

describe('Offene Person, geändert auf einem anderen Gerät', () => {
  /** Öffnet Anna; `there` ändert sie von dort. */
  async function open() {
    const { api, ids, now } = await world();
    await openPeople(api, now);
    fireEvent.click(screen.getByRole('button', { name: /Anna Müller/ }));
    const name = await screen.findByRole('textbox', { name: 'Nachname' });
    const there = (change: Partial<PersonData>) =>
      act(async () => {
        api.testing.foreignPerson(ids.anna, change);
      });
    return { api, id: ids.anna, name, there };
  }

  it('foreign company appears while the name is being typed', async () => {
    const { api, id, name, there } = await open();
    act(() => name.focus());
    fireEvent.change(name, { target: { value: 'Schmi' } });
    await there({ company: 'Beta' });
    await waitFor(() => expect(screen.getByRole('combobox', { name: 'Firma' })).toHaveValue('Beta'));
    expect(name).toHaveValue('Schmi');
    expect(name).toHaveFocus();
    expect(screen.getByText('Auf einem anderen Gerät geändert')).toBeInTheDocument();
    fireEvent.change(name, { target: { value: 'Schmidt' } });
    fireEvent.blur(name);
    await waitFor(async () => expect(await api.getPerson(id)).toMatchObject({ lastName: 'Schmidt', company: 'Beta' }));
  });

  it('saving the name keeps the foreign phone number', async () => {
    const { api, id, name, there } = await open();
    api.onDocumentsChanged = () => () => {}; // die Meldung kommt erst nach dem Speichern
    fireEvent.change(name, { target: { value: 'Schmidt' } });
    await there({ phones: [{ label: 'Mobil', value: '0170 1' }] });
    fireEvent.blur(name);
    await waitFor(async () => expect((await api.getPerson(id)).lastName).toBe('Schmidt'));
    expect((await api.getPerson(id)).phones).toEqual([{ label: 'Mobil', value: '0170 1' }]);
    expect(await screen.findByRole('textbox', { name: 'Telefon 1' })).toHaveValue('0170 1');
  });

  it('purged person shows a notice and keeps the unsaved text', async () => {
    clearLost(); // aus dem Test oben
    const { api, id, name } = await open();
    fireEvent.change(name, { target: { value: 'Schmidt' } });
    await act(async () => {
      await api.trashPerson(id);
      await api.purgePerson(id);
      api.emit('documents-changed');
    });
    expect(await screen.findByText(/Diese Person wurde endgültig gelöscht/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
    expect(unsavedTexts()).toEqual([{ title: 'Anna Schmidt', text: expect.stringContaining('anna@acme.example') }]);
    clearLost();
  });
});

describe('Personen im Dokument', () => {
  it('Seitenleiste zeigt erwähnte Personen mit Stand zur Ankerzeit; Klick öffnet die Person', async () => {
    const { api, now } = await world();
    render(<App api={api} now={now} />);
    fireEvent.click(await screen.findByRole('button', { name: /Meeting/ }));
    const side = await screen.findByRole('complementary', { name: 'Kontext' });
    const anna = await within(side).findByRole('button', { name: /^Anna Müller/ });
    expect(anna).toHaveTextContent('ACME · Vertrieb');
    expect(anna).toHaveTextContent('damals: ACME · Einkauf');
    expect(within(side).getByRole('button', { name: /^Bernd Albers/ })).not.toHaveTextContent('damals');
    // Zeitlich nah: Anruf erwähnt Anna ebenfalls
    expect(within(side).getByText('gemeinsam: @Anna Müller')).toBeInTheDocument();
    fireEvent.click(anna);
    expect(await screen.findByRole('heading', { level: 1, name: 'Anna Müller' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Personen' })).toHaveAttribute('aria-current', 'page');
  });

  it('ohne Erwähnung ein Hinweis; Textanfang zeigt Namen', async () => {
    const { api, ids, now } = await world();
    const empty = await api.createDocument('Europe/Berlin', BASE - 5 * HOUR);
    render(<App api={api} now={now} />);
    expect(await screen.findByText('@Anna Müller')).toBeInTheDocument(); // Textanfang „Anruf“
    expect((await api.getDocument(ids.meeting)).snippet).toBe('Mit @Anna Müller und @Bernd Albers');
    fireEvent.click(screen.getByRole('button', { name: new RegExp(`^${formatTime(BASE - 5 * HOUR)}`) }));
    expect(await screen.findByText('Niemand erwähnt. Mit @ eine Person erwähnen.')).toBeInTheDocument();
    expect(empty.id).toBeTruthy();
  });

  it('thenHint nur bei Unterschied', () => {
    const person = { ...completePerson({ company: 'A' }), id: 'p', displayName: 'X', createdAt: 0, updatedAt: 0, deletedAt: null, agentCreated: false };
    expect(thenHint({ person, then: null })).toBeNull();
    expect(thenHint({ person, then: completePerson({ company: 'A' }) })).toBeNull();
    expect(thenHint({ person, then: completePerson({}) })).toBe('damals: ohne Firma');
  });
});

describe('Personen in Palette, Papierkorb und Export', () => {
  it('Palette findet Personen und öffnet sie', async () => {
    const { api, now } = await world();
    render(<App api={api} now={now} />);
    await screen.findByRole('button', { name: /Meeting/ });
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'albers' } });
    const option = await screen.findByRole('option', { name: /@Bernd Albers/ });
    expect(option).toHaveAttribute('data-heading', 'Personen');
    expect(option).toHaveTextContent('ACME · Vertrieb · Leitung');
    fireEvent.click(option);
    expect(await screen.findByRole('heading', { level: 1, name: 'Bernd Albers' })).toBeInTheDocument();
  });

  it('Papierkorb: Personen wiederherstellen, endgültig löschen, alles leeren', async () => {
    const { api, ids, now } = await world();
    await api.trashPerson(ids.clara);
    await api.trashPerson(ids.bernd);
    await api.trash(ids.call);
    render(<App api={api} now={now} />);
    await appMenu('Papierkorb');
    const people = await screen.findByRole('region', { name: 'Personen im Papierkorb' });
    expect(within(people).getByText('Bernd Albers')).toBeInTheDocument();
    expect(within(people).getByText(/ACME · Vertrieb · Leitung · gelöscht/)).toBeInTheDocument();

    const row = within(people).getByText('Clara Zander').closest('li')!;
    fireEvent.click(within(row as HTMLElement).getByRole('button', { name: 'Wiederherstellen' }));
    await waitFor(() => expect(within(people).queryByText('Clara Zander')).toBeNull());
    expect((await api.getPerson(ids.clara)).deletedAt).toBeNull();

    const brow = within(people).getByText('Bernd Albers').closest('li')! as HTMLElement;
    fireEvent.click(within(brow).getByRole('button', { name: 'Endgültig löschen …' }));
    fireEvent.click(within(brow).getByRole('button', { name: 'Abbrechen' }));
    fireEvent.click(within(brow).getByRole('button', { name: 'Endgültig löschen …' }));
    fireEvent.click(within(brow).getByRole('button', { name: 'Ja, endgültig löschen' }));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Personen im Papierkorb' })).toBeNull());
    await expect(api.getPerson(ids.bernd)).rejects.toThrow(/Nicht gefunden/);

    await api.trashPerson(ids.clara);
    fireEvent.click(screen.getByRole('button', { name: 'Personen' }));
    await appMenu('Papierkorb');
    fireEvent.click(await screen.findByRole('button', { name: 'Papierkorb leeren' }));
    expect(screen.getByText('Alle 2 endgültig löschen?')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Ja, endgültig löschen' }));
    expect(await screen.findByText('Der Papierkorb ist leer.')).toBeInTheDocument();
    expect(await api.listTrashedPeople()).toEqual([]);
  });

  it('Markdown-Export: Erwähnung als @Name, Personen im Frontmatter', async () => {
    const { api, ids } = await world();
    const doc = await api.getDocument(ids.meeting);
    const files = buildExportFiles([doc], (blocks) => JSON.stringify(blocks[0].content), new Map([[ids.anna, 'Anna Müller']]));
    expect(files[0].markdown).toContain('people: ["Anna Müller"]');
    expect(files[0].markdown).toContain('"text":"@Anna Müller"');
    expect(files[0].markdown).toContain('"text":"@(gelöschte Person)"');
  });

  it('Gesamtexport enthält die vCard aller Personen und Namen im Markdown', async () => {
    const { api, now } = await world();
    const { exportAll } = await import('../editor/exportAll');
    await exportAll(api, now());
    const [e] = (api as ReturnType<typeof createMemoryApi>).exports;
    expect(parseVcards(e.vcard ?? '').people.map((p) => p.lastName)).toEqual(['Albers', 'Müller', 'Zander']);
    expect(e.files.find((f) => f.name.endsWith('Meeting'))?.markdown).toContain('people: ["Anna Müller","Bernd Albers"]');
  });
});
