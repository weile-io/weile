import { StrictMode } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { splitExcerpt } from '../components/Excerpt';
import { HOUR } from '../lib/time';
import { appMenu, docMenu } from '../test/menu';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { initialBlocks: BlockJson[]; editable?: boolean }) => (
    <div data-testid="editor" data-editable={String(props.editable ?? true)} />
  ),
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const p = (t: string): BlockJson => ({ id: t, type: 'paragraph', props: {}, content: [{ type: 'text', text: t, styles: {} }], children: [] });

async function world() {
  const api = createMemoryApi(() => BASE);
  const mk = async (at: number, title: string, body: string) => {
    const m = await api.createDocument('Europe/Berlin', at);
    await api.setTitle(m.id, title);
    await api.saveDocument(m.id, [p(body)]);
    return m.id;
  };
  const plan = await mk(BASE - 2 * HOUR, 'Wattturnier', 'Planung der Preise');
  const call = await mk(BASE - 1 * HOUR, 'Telefonat', 'Verein anrufen');
  render(<App api={api} now={() => BASE + HOUR} />);
  await screen.findByRole('button', { name: /Wattturnier/ });
  return { api, plan, call };
}

const ctrl = (key: string) => fireEvent.keyDown(window, { key, ctrlKey: true });

describe('Treffer-Auszug', () => {
  it('zerlegt markierte Treffer', () => {
    expect(splitExcerpt('a\u0002b\u0003c\u0002d\u0003')).toEqual([
      { text: 'a', hit: false },
      { text: 'b', hit: true },
      { text: 'c', hit: false },
      { text: 'd', hit: true },
    ]);
    expect(splitExcerpt('')).toEqual([]);
  });
});

describe('Zurück zur Timeline', () => {
  const search = async () => {
    const w = await world();
    fireEvent.change(screen.getByRole('searchbox', { name: 'Suchen' }), { target: { value: 'planung' } });
    await screen.findByText('1 Treffer');
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier/ }));
    await screen.findByTestId('editor');
    return w;
  };
  const field = () => screen.findByRole('searchbox', { name: 'Suchen' });

  it.each([
    ['Zurück', () => ctrl('[')],
    ['Esc', () => fireEvent.keyDown(window, { key: 'Escape' })],
    ['Schließen', () => fireEvent.click(screen.getByRole('button', { name: /Schließen/ }))],
  ])('%s zeigt die Suche samt Treffern wieder', async (_, leave) => {
    await search();
    leave();
    expect(await field()).toHaveValue('planung');
    expect(screen.getByText('1 Treffer')).toBeInTheDocument(); // ohne kurz die ganze Liste zu zeigen
    expect(screen.queryByRole('button', { name: /Telefonat/ })).toBeNull();
  });

  it('Der Reiter „Timeline“ fängt ohne Suche an', async () => {
    await search();
    fireEvent.click(screen.getByRole('button', { name: 'Timeline' }));
    expect(await field()).toHaveValue('');
    expect(screen.getByRole('button', { name: /Telefonat/ })).toBeInTheDocument();
  });

  it('Scheitert die Suche beim Zurückgehen, bleibt die Timeline bedienbar', async () => {
    const { api } = await search();
    api.search = () => Promise.reject(new Error('kaputt'));
    ctrl('[');
    expect(await field()).toHaveValue('planung');
    expect(await screen.findByText(/Suche fehlgeschlagen/)).toBeInTheDocument();
  });
});

describe('Suche in der Timeline', () => {
  it('filtert die Liste, markiert Treffer und Punkte auf der Achse; Esc leert', async () => {
    await world();
    const field = screen.getByRole('searchbox', { name: 'Suchen' });
    fireEvent.change(field, { target: { value: 'planung' } });
    expect(await screen.findByText('1 Treffer')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Telefonat/ })).toBeNull();
    expect(screen.getByText('Planung', { selector: 'mark' })).toBeInTheDocument();
    expect(document.querySelectorAll('.wl-axis__dot--hit')).toHaveLength(1);
    expect(document.querySelectorAll('.wl-axis__dot--dim')).toHaveLength(1);

    fireEvent.change(field, { target: { value: 'gibtsnicht' } });
    expect(await screen.findByText('Keine Treffer für „gibtsnicht“.')).toBeInTheDocument();
    expect(screen.getByText('0 Treffer')).toBeInTheDocument();

    fireEvent.keyDown(field, { key: 'Escape' });
    expect(field).toHaveValue('');
    expect(await screen.findByRole('button', { name: /Telefonat/ })).toBeInTheDocument();
    expect(document.querySelectorAll('.wl-axis__dot--dim')).toHaveLength(0);
  });

  it('meldet Fehler der Suche', async () => {
    const { api } = await world();
    api.search = () => Promise.reject(new Error('kaputt'));
    fireEvent.change(screen.getByRole('searchbox', { name: 'Suchen' }), { target: { value: 'x' } });
    expect(await screen.findByRole('alert')).toHaveTextContent('Suche fehlgeschlagen');
  });
});

describe('Befehlspalette', () => {
  it('Strg+K öffnet; zeigt Befehle und zuletzt bearbeitete Dokumente; Pfeile + Enter öffnen', async () => {
    await world();
    ctrl('k');
    const dialog = screen.getByRole('dialog', { name: 'Befehlspalette' });
    const input = within(dialog).getByRole('combobox');
    expect(input).toHaveFocus();
    await waitFor(() => expect(within(dialog).getAllByRole('option')).toHaveLength(25));
    const options = within(dialog).getAllByRole('option');
    expect(options.map((o) => o.textContent)).toEqual([
      expect.stringContaining('Neues Dokument'),
      expect.stringContaining('Neues Canvas'),
      expect.stringContaining('Neue Aufgabe'),
      expect.stringContaining('Zur Timeline'),
      expect.stringContaining('Gehe zu gestern'),
      expect.stringContaining('Gehe zu Datum'),
      expect.stringContaining('Aufgaben anzeigen'),
      expect.stringContaining('Themen öffnen'),
      expect.stringContaining('Neues Thema'),
      expect.stringContaining('Links öffnen'),
      expect.stringContaining('Neuer Link'),
      expect.stringContaining('Personen öffnen'),
      expect.stringContaining('Neue Person'),
      expect.stringContaining('Graph öffnen'),
      expect.stringContaining('Papierkorb öffnen'),
      expect.stringContaining('Backups öffnen'),
      expect.stringContaining('Speicherort der Bibliothek'),
      expect.stringContaining('Sync öffnen'),
      expect.stringContaining('Alles exportieren'),
      expect.stringContaining('Personen als vCard exportieren'),
      expect.stringContaining('Einstellungen'),
      expect.stringContaining('Tastenkürzel anzeigen'),
      expect.stringContaining('Über Weile'),
      expect.stringContaining('Telefonat'), // zuletzt bearbeitet zuerst
      expect.stringContaining('Wattturnier'),
    ]);
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    expect(options[23]).toHaveAttribute('data-heading', 'Zuletzt bearbeitet');
    fireEvent.keyDown(input, { key: 'ArrowUp' }); // springt ans Ende
    expect(options[24]).toHaveAttribute('aria-selected', 'true');
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(options[1]).toHaveAttribute('aria-selected', 'true');
    fireEvent.keyDown(input, { key: 'ArrowUp' });
    fireEvent.keyDown(input, { key: 'ArrowUp' });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(await screen.findByDisplayValue('Wattturnier')).toBeInTheDocument();
  });

  it('Suche findet Dokumente und filtert Befehle; Esc und Strg+K schließen', async () => {
    await world();
    ctrl('k');
    const dialog = screen.getByRole('dialog');
    const input = within(dialog).getByRole('combobox');
    fireEvent.change(input, { target: { value: 'verein' } });
    const hit = await within(dialog).findByRole('option', { name: /Telefonat/ });
    expect(hit).toHaveAttribute('data-heading', 'Dokumente');
    expect(within(dialog).queryByRole('option', { name: /Neues Dokument/ })).toBeNull();
    expect(within(hit).getByText('Verein', { selector: 'mark' })).toBeInTheDocument();
    fireEvent.mouseMove(hit);
    expect(hit).toHaveAttribute('aria-selected', 'true');

    fireEvent.change(input, { target: { value: 'zzz' } });
    await waitFor(() => expect(within(dialog).queryAllByRole('option')).toHaveLength(0));
    expect(within(dialog).getByText('Nichts gefunden.')).toBeInTheDocument();
    fireEvent.keyDown(input, { key: 'Enter' }); // nichts passiert
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    fireEvent.keyDown(input, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByRole('searchbox', { name: 'Suchen' })).toBeInTheDocument(); // Esc führt nicht weg

    ctrl('k');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    ctrl('k');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('Befehle per Klick; Klick auf den Hintergrund schließt', async () => {
    await world();
    // Auf der Timeline gibt es nur das eigene Suchfeld, sonst den Knopf für die Palette.
    expect(screen.queryByRole('button', { name: /Suchen …/ })).toBeNull();
    await appMenu('Papierkorb');
    fireEvent.click(await screen.findByRole('button', { name: /Suchen …/ }));
    fireEvent.mouseDown(document.querySelector('.wl-palette__backdrop')!);
    expect(screen.queryByRole('dialog')).toBeNull();
    ctrl('k');
    fireEvent.mouseDown(screen.getByRole('dialog')); // innen: bleibt offen
    fireEvent.click(screen.getByRole('option', { name: /Papierkorb öffnen/ }));
    expect(await screen.findByRole('heading', { name: 'Papierkorb' })).toBeInTheDocument();
    ctrl('k');
    fireEvent.click(screen.getByRole('option', { name: /Zur Timeline/ }));
    expect(await screen.findByRole('searchbox')).toBeInTheDocument();
    ctrl('k');
    fireEvent.click(screen.getByRole('option', { name: /Neues Dokument/ }));
    expect(await screen.findByRole('complementary', { name: 'Kontext' })).toBeInTheDocument();
  });

  it('meldet Fehler beim Laden und Suchen', async () => {
    const { api } = await world();
    api.listDocuments = () => Promise.reject(new Error('weg'));
    api.search = () => Promise.reject(new Error('weg'));
    ctrl('k');
    expect(await screen.findByRole('alert')).toHaveTextContent('Dokumente konnten nicht geladen werden');
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'a' } });
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Suche fehlgeschlagen'));
  });
});

describe('Papierkorb', () => {
  it('Löschen im Dokument → Timeline mit Rückgängig', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier/ }));
    await docMenu('In den Papierkorb');
    expect(await screen.findByText('„Wattturnier“ liegt jetzt im Papierkorb.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: /Wattturnier/ })).toBeNull());
    expect((await api.getDocument(plan)).deletedAt).not.toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Rückgängig' }));
    expect(await screen.findByRole('button', { name: /Wattturnier/ })).toBeInTheDocument();
    expect(screen.queryByText(/liegt jetzt im Papierkorb/)).toBeNull();
    expect((await api.getDocument(plan)).deletedAt).toBeNull();
  });

  it('zurück zu einem gelöschten Dokument: schreibgeschützt mit Wiederherstellen', async () => {
    await world();
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier/ }));
    await docMenu('In den Papierkorb');
    await screen.findByText(/liegt jetzt im Papierkorb/);
    fireEvent.click(screen.getByRole('button', { name: 'Hinweis schließen' }));
    expect(screen.queryByText(/liegt jetzt im Papierkorb/)).toBeNull();
    ctrl('['); // zurück
    expect(await screen.findByText(/liegt im Papierkorb und ist schreibgeschützt/)).toBeInTheDocument();
    expect(screen.getByTestId('editor')).toHaveAttribute('data-editable', 'false');
    expect(screen.getByDisplayValue('Wattturnier')).toHaveAttribute('readonly');
    expect(screen.queryByRole('button', { name: 'Weitere Aktionen für dieses Dokument' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Wiederherstellen' }));
    await waitFor(() => expect(screen.getByTestId('editor')).toHaveAttribute('data-editable', 'true'));
    expect(screen.getByRole('button', { name: 'Weitere Aktionen für dieses Dokument' })).toBeInTheDocument();
  });

  it('Historie eines gelöschten Dokuments: ansehen ja, Stand wiederherstellen nein', async () => {
    const { api, plan } = await world();
    await api.saveDocument(plan, [p('Planung der Preise'), p('Nachtrag')]);
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier/ }));
    await docMenu('In den Papierkorb');
    await screen.findByText(/liegt jetzt im Papierkorb/);
    ctrl('['); // zurück
    await screen.findByText(/liegt im Papierkorb und ist schreibgeschützt/);
    fireEvent.click(screen.getByRole('button', { name: 'Historie' }));
    const slider = await screen.findByRole('slider');
    expect(screen.getByText('aktueller Stand')).toBeInTheDocument();
    fireEvent.change(slider, { target: { value: '0' } });
    expect(await screen.findByText(/erst das Dokument aus dem Papierkorb holen/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Diesen Stand wiederherstellen' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Zum aktuellen Stand' })).toBeInTheDocument();
  });

  it('zurück zu einem endgültig gelöschten Dokument: eigener Hinweis statt Fehler', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier/ }));
    await screen.findByDisplayValue('Wattturnier');
    fireEvent.keyDown(window, { key: 'Escape' });
    await screen.findByRole('searchbox');
    await api.trash(plan);
    await api.purge(plan);
    ctrl('['); // zurück
    expect(await screen.findByText(/wurde endgültig gelöscht/)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /Schließen/ }));
    expect(await screen.findByRole('searchbox')).toBeInTheDocument();
  });

  it('Ansicht: wiederherstellen, einzeln endgültig löschen (mit Abbrechen), leeren', async () => {
    const { api, plan, call } = await world();
    const extra = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.trash(plan);
    await api.trash(call);
    await api.trash(extra);
    await appMenu('Papierkorb');
    expect(await screen.findByRole('heading', { name: 'Papierkorb' })).toBeInTheDocument();
    const item = (name: RegExp) => screen.getByText(name).closest('li')!;
    await screen.findByText('Wattturnier');

    fireEvent.click(within(item(/^Wattturnier$/)).getByRole('button', { name: 'Wiederherstellen' }));
    await waitFor(() => expect(screen.queryByText('Wattturnier')).toBeNull());
    expect((await api.getDocument(plan)).deletedAt).toBeNull();

    fireEvent.click(within(item(/^Telefonat$/)).getByRole('button', { name: 'Endgültig löschen …' }));
    fireEvent.click(within(item(/^Telefonat$/)).getByRole('button', { name: 'Abbrechen' }));
    fireEvent.click(within(item(/^Telefonat$/)).getByRole('button', { name: 'Endgültig löschen …' }));
    fireEvent.click(within(item(/^Telefonat$/)).getByRole('button', { name: 'Ja, endgültig löschen' }));
    await waitFor(() => expect(screen.queryByText('Telefonat')).toBeNull());
    await expect(api.getDocument(call)).rejects.toThrow();

    fireEvent.click(screen.getByRole('button', { name: 'Papierkorb leeren' }));
    expect(screen.getByText('Alle 1 endgültig löschen?')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Abbrechen' }));
    fireEvent.click(screen.getByRole('button', { name: 'Papierkorb leeren' }));
    fireEvent.click(screen.getByRole('button', { name: 'Ja, endgültig löschen' }));
    expect(await screen.findByText('Der Papierkorb ist leer.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Papierkorb leeren' })).toBeNull();
    expect(await api.listTrash()).toEqual([]);

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(await screen.findByRole('searchbox')).toBeInTheDocument();
  });

  it('meldet Fehler', async () => {
    const { api, plan } = await world();
    await api.trash(plan);
    api.restore = () => Promise.reject(new Error('nein'));
    await appMenu('Papierkorb');
    fireEvent.click(await screen.findByRole('button', { name: 'Wiederherstellen' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Wiederherstellen fehlgeschlagen: Error: nein');
    api.listTrash = () => Promise.reject(new Error('weg'));
    await appMenu('Papierkorb');
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Papierkorb konnte nicht geladen werden'));
  });

  it('meldet Fehler beim Löschen und Rückgängig', async () => {
    const { api } = await world();
    const trash = api.trash;
    api.trash = () => Promise.reject(new Error('nein'));
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier/ }));
    await docMenu('In den Papierkorb');
    expect(await screen.findByRole('alert')).toHaveTextContent('Verschieben in den Papierkorb fehlgeschlagen');
    api.trash = trash;
    api.restore = () => Promise.reject(new Error('nein'));
    await docMenu('In den Papierkorb');
    fireEvent.click(await screen.findByRole('button', { name: 'Rückgängig' }));
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Wiederherstellen fehlgeschlagen'));
  });
});

describe('Export', () => {
  it('exportiert über den Knopf und meldet den Ordner', async () => {
    const { api } = await world();
    await appMenu('Alles exportieren …');
    expect(await screen.findByText(/Exportiert \(JSON mit Historie \+ Markdown\) nach Browser-Vorschau/)).toBeInTheDocument();
    expect(api.exports[0].files).toHaveLength(2);
    expect(api.calls).toEqual(['chooseExportDir']);
  });

  it('erst Zielordner wählen; Abbruch exportiert nichts', async () => {
    const { api } = await world();
    let answer: (dir: string | null) => void = () => {};
    api.chooseExportDir = () => new Promise((r) => (answer = r));
    const exportAll = vi.spyOn(api, 'exportAll');
    await appMenu('Alles exportieren …');
    expect(await screen.findByText('Zielordner wählen …')).toBeInTheDocument();
    expect(exportAll).not.toHaveBeenCalled();
    answer(null);
    expect(await screen.findByText('Export abgebrochen.')).toBeInTheDocument();
    expect(exportAll).not.toHaveBeenCalled();
    expect(api.exports).toHaveLength(0);
  });

  it('Fehler beim Ordnerdialog wird gemeldet', async () => {
    const { api } = await world();
    api.chooseExportDir = () => Promise.reject(new Error('kein Dialog'));
    await appMenu('Alles exportieren …');
    expect(await screen.findByRole('alert')).toHaveTextContent('Export fehlgeschlagen: Error: kein Dialog');
    expect(screen.queryByText('Zielordner wählen …')).toBeNull();
  });

  it('meldet Fehler', async () => {
    const { api } = await world();
    api.exportAll = () => Promise.reject(new Error('voll'));
    ctrl('k');
    fireEvent.click(screen.getByRole('option', { name: /Alles exportieren/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Export fehlgeschlagen: Error: voll');
    expect(screen.queryByText('Exportiere …')).toBeNull();
  });
});

describe('Fokus', () => {
  it('Palette gibt den Fokus beim Schließen zurück', async () => {
    await world();
    const field = screen.getByRole('searchbox', { name: 'Suchen' });
    field.focus();
    ctrl('k');
    expect(screen.getByRole('combobox')).toHaveFocus();
    fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Escape' });
    expect(field).toHaveFocus();
  });

  it('auch unter StrictMode bleibt der Fokus beim Öffnen in der Palette', async () => {
    const api = createMemoryApi(() => BASE);
    await api.createDocument('Europe/Berlin', BASE);
    render(
      <StrictMode>
        <App api={api} now={() => BASE} />
      </StrictMode>,
    );
    const field = await screen.findByRole('searchbox', { name: 'Suchen' });
    field.focus();
    ctrl('k');
    await waitFor(() => expect(screen.getByRole('combobox')).toHaveFocus());
    fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Escape' });
    expect(field).toHaveFocus();
  });
});
