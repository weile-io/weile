import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { dateQuery } from '../components/CommandPalette';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

// Sonntag, 6. Dezember 2026, 14:00
const NOW = new Date(2026, 11, 6, 14, 0).getTime();
const at = (d: number, h: number) => new Date(2026, 11, d, h).getTime();

async function world() {
  const api = createMemoryApi(() => NOW);
  for (const [title, when] of [
    ['Heutiges', at(6, 10)],
    ['Gestriges', at(5, 15)],
    ['Alt', at(1, 9)],
  ] as const) {
    const m = await api.createDocument('Europe/Berlin', when);
    await api.setTitle(m.id, title);
  }
  render(<App api={api} now={() => NOW} />);
  await screen.findByRole('button', { name: /Heutiges/ });
  return api;
}

async function palette(text?: string) {
  fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
  const input = await screen.findByRole('combobox', { name: 'Suchen oder Befehl' });
  if (text !== undefined) fireEvent.change(input, { target: { value: text } });
  return input;
}

const dayRow = (label: RegExp) => screen.getByText(label, { selector: 'li.ctx-day' });

describe('Gehe zu Datum (F5)', () => {
  it('dateQuery: „gehe zu“, „zu“, „springe nach“ werden abgeschnitten', () => {
    expect(dateQuery('gehe zu 3.11.')).toBe('3.11.');
    expect(dateQuery('  Zu gestern ')).toBe('gestern');
    expect(dateQuery('springe nach mo')).toBe('mo');
    expect(dateQuery('zum 3. Mai')).toBe('3. Mai');
    expect(dateQuery('zukunft')).toBe('zukunft');
  });

  it('„Gehe zu gestern“ springt zur Tageszeile von gestern und fokussiert sie', async () => {
    await world();
    const input = await palette('gehe zu gest');
    fireEvent.click(await screen.findByRole('option', { name: /Gehe zu gestern/ }));
    expect(input).not.toBeInTheDocument();
    await waitFor(() => expect(dayRow(/^Gestern/)).toHaveFocus());
    expect(dayRow(/^Gestern/)).toHaveClass('ctx-day--target');
    expect(screen.queryByText(/keine Einträge/)).toBeNull();
  });

  it('getipptes Datum wird als eigener Sprungbefehl angeboten, die festen „Gehe zu“-Befehle verschwinden', async () => {
    await world();
    await palette('gestern');
    const options = await screen.findAllByRole('option');
    expect(options[0]).toHaveTextContent('Gehe zu Samstag, 5. Dezember 2026');
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('option', { name: /Gehe zu gestern/ })).toBeNull();
    fireEvent.keyDown(screen.getByRole('combobox', { name: 'Suchen oder Befehl' }), { key: 'Enter' });
    await waitFor(() => expect(dayRow(/^Gestern/)).toHaveFocus());
  });

  it('Tag ohne Einträge: Hinweis, Lücke als Ziel, Dokument für den Tag anlegen', async () => {
    const api = await world();
    await palette('gehe zu 3. Dezember');
    fireEvent.click(await screen.findByRole('option', { name: /Gehe zu Donnerstag, 3\. Dezember 2026/ }));
    const notice = (await screen.findByText(/Am Do\., 3\. Dez\. gibt es keine Einträge/)).closest('li')!;
    await waitFor(() => expect(notice).toHaveFocus());
    // an der Stelle des Tages: zwischen gestern und der Lücke davor
    expect(notice.previousElementSibling).toHaveTextContent('Gestriges');
    expect(notice.nextElementSibling).toHaveTextContent('3 Tage ohne Einträge');
    fireEvent.click(within(notice).getByRole('button', { name: 'Dokument für diesen Tag anlegen' }));
    await screen.findByTestId('editor');
    const created = (await api.listDocuments()).find((d) => !['Heutiges', 'Gestriges', 'Alt'].includes(d.title))!;
    expect(created.anchorAt).toBe(at(3, 9));
  });

  it('„Gehe zu Datum …“ füllt das Eingabefeld, Palette bleibt offen; Zahlen allein sind kein Datum', async () => {
    await world();
    const input = await palette();
    fireEvent.click(await screen.findByRole('option', { name: /Gehe zu Datum/ }));
    expect(input).toHaveValue('gehe zu ');
    expect(input).toHaveFocus();
    fireEvent.change(input, { target: { value: '2026' } });
    await waitFor(() => expect(screen.queryByRole('option', { name: /^Gehe zu \w+, / })).toBeNull());
    fireEvent.change(input, { target: { value: 'gehe zu 1.12.' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(screen.getByText(/^Di\., 1\. Dez\./, { selector: 'li.ctx-day' })).toHaveFocus());
  });

  it('älter als alle Einträge: Hinweis am Ende der Liste; neuer als alle: am Anfang', async () => {
    await world();
    await palette('gehe zu 1.11.');
    fireEvent.keyDown(screen.getByRole('combobox', { name: 'Suchen oder Befehl' }), { key: 'Enter' });
    const old = (await screen.findByText(/Am So\., 1\. Nov\. gibt es keine Einträge/)).closest('li')!;
    await waitFor(() => expect(old).toHaveFocus());
    expect(old.nextElementSibling).toBeNull();
    expect(old.previousElementSibling).toHaveTextContent('Alt');

    fireEvent.click(screen.getByRole('button', { name: /Heutiges/ }));
    await screen.findByTestId('editor');
    await palette('gehe zu übermorgen');
    fireEvent.keyDown(screen.getByRole('combobox', { name: 'Suchen oder Befehl' }), { key: 'Enter' });
    const future = (await screen.findByText(/Am Di\., 8\. Dez\. gibt es keine Einträge/)).closest('li')!;
    await waitFor(() => expect(future).toHaveFocus());
    expect(future.previousElementSibling).toBeNull();
    expect(future.nextElementSibling).toHaveTextContent(/^Heute/);
  });

  it('auch aus einem Dokument heraus; Zurück führt wieder ins Dokument', async () => {
    await world();
    fireEvent.click(screen.getByRole('button', { name: /Alt/ }));
    await screen.findByTestId('editor');
    await palette('heute');
    fireEvent.keyDown(screen.getByRole('combobox', { name: 'Suchen oder Befehl' }), { key: 'Enter' });
    await waitFor(() => expect(dayRow(/^Heute/)).toHaveFocus());
    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    expect(await screen.findByTestId('editor')).toBeInTheDocument();
  });
});
