import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { sortTasks, TASK_SORT_SETTING } from '../lib/taskSort';
import { DAY } from '../lib/time';

vi.mock('../editor/Editor', () => ({ Editor: () => <div data-testid="editor" /> }));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const chip = (value: string) => ({ type: 'status', props: { value } });
const due = (at: number) => ({ type: 'due', props: { at, allDay: false, tz: 'Europe/Berlin' } });
const todo = (id: string, t: string, extra: unknown[] = []): BlockJson => ({
  id,
  type: 'checkListItem',
  props: { checked: false },
  content: [{ type: 'text', text: t, styles: {} }, ...extra],
  children: [],
});

async function world(sort?: string) {
  const api = createMemoryApi(() => BASE);
  if (sort) await api.setSetting(TASK_SORT_SETTING, sort);
  const old = (await api.createDocument('Europe/Berlin', BASE - 3 * DAY)).id;
  await api.setTitle(old, 'Alt');
  await api.saveDocument(old, [todo('a', 'Alt offen'), todo('b', 'Alt wartet', [chip('pending')]), todo('c', 'Alt fällig', [due(BASE + 2 * DAY)])]);
  const mid = (await api.createDocument('Europe/Berlin', BASE - 2 * DAY)).id;
  await api.setTitle(mid, 'Mitte');
  await api.saveDocument(mid, [todo('d', 'Mitte in Arbeit', [chip('inProgress')]), todo('e', 'Mitte fällig', [due(BASE + DAY)])]);
  const recent = (await api.createDocument('Europe/Berlin', BASE - DAY)).id;
  await api.setTitle(recent, 'Neu');
  await api.saveDocument(recent, [todo('f', 'Neu offen')]);
  render(<App api={api} now={() => BASE} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
  await screen.findByRole('heading', { name: 'Aufgaben' });
  return api;
}

const taskTexts = (root: HTMLElement = document.body) =>
  within(root)
    .getAllByRole('checkbox')
    .map((c) => c.getAttribute('aria-label'));
const groups = () => screen.getAllByRole('region').map((g) => g.getAttribute('aria-label'));

describe('Sortierung der Aufgaben', () => {
  it('Standard „Nach Fälligkeit“: Fällige vorne, übrige je Dokument, neuestes zuerst', async () => {
    await world();
    expect(screen.getByRole('combobox', { name: 'Sortierung' })).toHaveValue('due');
    expect(taskTexts()).toEqual(['Mitte fällig', 'Alt fällig', 'Neu offen', 'Mitte in Arbeit', 'Alt offen', 'Alt wartet']);
  });

  it('„Älteste Dokumente zuerst“ gruppiert alles je Dokument und merkt sich die Wahl', async () => {
    const api = await world();
    fireEvent.change(screen.getByRole('combobox', { name: 'Sortierung' }), { target: { value: 'oldest' } });
    expect(groups()).toEqual(['Alt', 'Mitte', 'Neu']);
    expect(taskTexts()).toEqual(['Alt offen', 'Alt wartet', 'Alt fällig', 'Mitte in Arbeit', 'Mitte fällig', 'Neu offen']);
    await waitFor(async () => expect(await api.getSetting(TASK_SORT_SETTING)).toBe('oldest'));
    fireEvent.change(screen.getByRole('combobox', { name: 'Sortierung' }), { target: { value: 'newest' } });
    expect(groups()).toEqual(['Neu', 'Mitte', 'Alt']);
  });

  it('„Nach Phase“: In Arbeit, Wartet, Offen; Abhaken lässt die Aufgabe im Abschnitt', async () => {
    const api = await world('phase');
    await waitFor(() => expect(screen.getByRole('combobox', { name: 'Sortierung' })).toHaveValue('phase'));
    const headings = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent?.replace(/^[▾▸]/, ''));
    expect(headings).toEqual(['In Arbeit 1', 'Wartet 1', 'Offen 4']);
    expect(taskTexts()).toEqual(['Mitte in Arbeit', 'Alt wartet', 'Neu offen', 'Mitte fällig', 'Alt offen', 'Alt fällig']);
    fireEvent.click(screen.getByRole('checkbox', { name: 'Mitte in Arbeit' }));
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Mitte in Arbeit' })).toBeChecked());
    expect(taskTexts()[0]).toBe('Mitte in Arbeit');
    expect((await api.listTasks(false)).some((t) => t.text === 'Mitte in Arbeit')).toBe(false);
  });

  it('gilt auch für die Spalten des Boards', async () => {
    await world('oldest');
    fireEvent.click(screen.getByRole('button', { name: 'Board' }));
    const open = screen.getByRole('region', { name: 'Offen' });
    await waitFor(() => expect(within(open).getAllByRole('listitem').map((li) => li.querySelector('.wl-bcard__text')?.textContent)).toEqual(['Alt offen', 'Alt fällig', 'Mitte fällig', 'Neu offen']));
    fireEvent.change(screen.getByRole('combobox', { name: 'Sortierung' }), { target: { value: 'due' } });
    expect(within(open).getAllByRole('listitem').map((li) => li.querySelector('.wl-bcard__text')?.textContent)).toEqual(['Mitte fällig', 'Alt fällig', 'Neu offen', 'Alt offen']);
  });

  it('sortTasks ist stabil innerhalb eines Dokuments', () => {
    const doc = (id: string, anchorAt: number) => ({ documentId: id, document: { anchorAt } });
    const ts = [
      { ...doc('x', 1), dueAt: null, status: 'open' as const, n: 1 },
      { ...doc('y', 2), dueAt: null, status: 'open' as const, n: 2 },
      { ...doc('x', 1), dueAt: null, status: 'open' as const, n: 3 },
    ];
    expect(sortTasks(ts, 'oldest').map((t) => t.n)).toEqual([1, 3, 2]);
    expect(sortTasks(ts, 'newest').map((t) => t.n)).toEqual([2, 1, 3]);
  });
});

describe('Übersicht der Aufgabenliste', () => {
  it('Abschnitte und Dokumente zeigen ihre Anzahl, lassen sich einklappen und bleiben es', async () => {
    const api = await world();
    const none = screen.getByRole('region', { name: 'Ohne Fälligkeit' });
    expect(within(none).getByRole('heading', { level: 2 })).toHaveTextContent('Ohne Fälligkeit 4');
    // Dokument einklappen: Aufgaben weg, Anzahl sichtbar.
    const alt = within(none).getByRole('region', { name: 'Alt' });
    fireEvent.click(within(alt).getByRole('button', { name: '„Alt“ einklappen' }));
    expect(within(alt).queryAllByRole('checkbox')).toHaveLength(0);
    expect(within(alt).getByText('2 Aufgaben')).toBeInTheDocument();
    // Abschnitt einklappen.
    fireEvent.click(within(none).getByRole('button', { name: 'Ohne Fälligkeit 4', expanded: true }));
    expect(within(none).queryByRole('region')).toBeNull();
    await waitFor(async () => expect(await api.getSetting('tasks.collapsed')).toEqual(['doc:' + (await api.listDocuments()).find((d) => d.title === 'Alt')!.id, 'due:none']));
  });

  it('eingeklappte Abschnitte sind beim nächsten Öffnen noch zu; Phasen-Chip entfällt in „Nach Phase“', async () => {
    const api = createMemoryApi(() => BASE);
    await api.setSetting('tasks.collapsed', ['phase:open']);
    await api.setSetting(TASK_SORT_SETTING, 'phase');
    const d = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.saveDocument(d, [todo('a', 'Läuft', [chip('inProgress')]), todo('b', 'Liegt')]);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    const open = await screen.findByRole('region', { name: 'Offen' });
    await waitFor(() => expect(within(open).getByRole('button', { name: 'Offen 1', expanded: false })).toBeInTheDocument());
    expect(screen.queryByRole('checkbox', { name: 'Liegt' })).toBeNull();
    const running = screen.getByRole('checkbox', { name: 'Läuft' }).closest('li')!;
    expect(running.querySelector('.wl-status')).toBeNull();
  });

  it('vergisst eingeklappte Dokumente, die keine Aufgaben mehr haben', async () => {
    const api = createMemoryApi(() => BASE);
    const d = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.saveDocument(d, [todo('a', 'Bleibt')]);
    await api.setSetting('tasks.collapsed', ['doc:weg', `doc:${d}`, 'due:none']);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    await waitFor(async () => expect(await api.getSetting('tasks.collapsed')).toEqual([`doc:${d}`, 'due:none']));
  });
});
