import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { blockText, findTasks, replaceStatus, statusChipOf, statusParts, taskStatus, withTaskChecked, withTaskStatus } from '../lib/blocks';
import { TASK_STATUSES } from '../lib/taskStatus';
import { HOUR } from '../lib/time';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string; focusBlockId?: string }) => (
    <div data-testid="editor">
      editor:{props.documentId}
      {props.focusBlockId && `:${props.focusBlockId}`}
    </div>
  ),
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const text = (t: string) => [{ type: 'text', text: t, styles: {} }];
const chip = (value: string) => ({ type: 'status', props: { value } });
const todo = (id: string, t: string, checked = false, extra: unknown[] = []): BlockJson => ({
  id,
  type: 'checkListItem',
  props: { checked, textColor: 'default' },
  content: [...text(t), ...extra],
  children: [],
});

describe('Phase einer Aufgabe', () => {
  it('folgt aus Haken und Chip; ein unpassender Chip zählt nicht', () => {
    expect(taskStatus(false, null)).toBe('open');
    expect(taskStatus(false, 'inProgress')).toBe('inProgress');
    expect(taskStatus(false, 'pending')).toBe('pending');
    expect(taskStatus(false, 'archived')).toBe('open');
    expect(taskStatus(true, null)).toBe('closed');
    expect(taskStatus(true, 'pending')).toBe('closed');
    expect(taskStatus(true, 'archived')).toBe('archived');
    for (const s of TASK_STATUSES) {
      const { checked, chip } = statusParts(s);
      expect(taskStatus(checked, chip)).toBe(s);
    }
  });

  it('liest den ersten gültigen Chip und lässt ihn aus dem Text', () => {
    expect(statusChipOf([chip('quatsch'), chip('pending'), chip('inProgress')])).toBe('pending');
    expect(statusChipOf(undefined)).toBeNull();
    const [t] = findTasks([todo('a', 'Bericht ', false, [chip('inProgress')])]);
    expect(t).toMatchObject({ text: 'Bericht', status: 'inProgress', checked: false });
  });

  it('ersetzt den Chip am Ende und lässt die Fälligkeit stehen', () => {
    const due = { type: 'due', props: { at: 5, allDay: true, tz: 'UTC' } };
    const next = replaceStatus([...text('Bericht '), chip('pending'), ...text(' '), due], 'inProgress');
    expect(next.map((i) => (i as { type: string }).type)).toEqual(['text', 'text', 'due', 'text', 'status']);
    expect(replaceStatus(next, null)).toHaveLength(3);
  });

  it('setzt Haken und Chip zusammen; Abhaken nimmt den Chip mit', () => {
    const blocks = [todo('a', 'Bericht')];
    const archived = withTaskStatus(blocks, 'a', 'archived')!;
    expect(archived[0].props.checked).toBe(true);
    expect(statusChipOf(archived[0].content)).toBe('archived');
    const pending = withTaskStatus(blocks, 'a', 'pending')!;
    expect(findTasks(pending)[0].status).toBe('pending');
    const closed = withTaskChecked(pending, 'a', true)!;
    expect(statusChipOf(closed[0].content)).toBeNull();
    expect(withTaskStatus(blocks, 'fehlt', 'closed')).toBeNull();
  });

  it('erscheint im lesbaren Text (Historie) als Bezeichnung', () => {
    expect(blockText(todo('a', 'Bericht ', false, [chip('pending')]), String, String)).toBe('Bericht [Wartet]');
  });
});

async function world() {
  const api = createMemoryApi(() => BASE);
  const plan = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
  await api.setTitle(plan.id, 'Wattturnier');
  await api.saveDocument(plan.id, [
    todo('a', 'Preise besorgen'),
    todo('b', 'Spielplan drucken', false, [chip('inProgress')]),
    todo('c', 'Antwort Verein', false, [chip('pending')]),
    todo('d', 'Halle reservieren', true),
    todo('e', 'Alte Sache', true, [chip('archived')]),
  ]);
  render(<App api={api} now={() => BASE + HOUR} />);
  await screen.findByRole('button', { name: /Wattturnier/ });
  fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
  await screen.findByRole('heading', { name: 'Aufgaben' });
  return { api, plan: plan.id };
}

const column = (name: string) => screen.getByRole('region', { name });
const cards = (name: string) => within(column(name)).queryAllByRole('listitem').map((li) => li.querySelector('.wl-bcard__text')?.textContent);

/** Minimales DataTransfer für jsdom. */
function dataTransfer() {
  const data = new Map<string, string>();
  return {
    setData: (k: string, v: string) => data.set(k, v),
    getData: (k: string) => data.get(k) ?? '',
    get types() {
      return [...data.keys()];
    },
    effectAllowed: 'all',
    dropEffect: 'none',
  };
}

describe('Aufgaben als Board', () => {
  it('Liste zeigt die Phase als Chip; Umschalter wechselt zum Board und merkt sich die Wahl', async () => {
    const { api } = await world();
    expect(screen.getByRole('button', { name: 'Liste' })).toHaveAttribute('aria-pressed', 'true');
    const row = screen.getByRole('checkbox', { name: 'Spielplan drucken' }).closest('li')!;
    expect(within(row).getByText('In Arbeit')).toHaveClass('wl-status--inProgress');
    expect(screen.queryByText('Alte Sache')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Board' }));
    expect(screen.getByRole('button', { name: 'Board' })).toHaveAttribute('aria-pressed', 'true');
    expect(cards('Offen')).toEqual(['Preise besorgen']);
    expect(cards('In Arbeit')).toEqual(['Spielplan drucken']);
    expect(cards('Wartet')).toEqual(['Antwort Verein']);
    expect(cards('Erledigt')).toEqual(['Halle reservieren']);
    await waitFor(async () => expect(await api.getSetting('tasks.layout')).toBe('board'));
  });

  it('öffnet beim nächsten Mal wieder als Board', async () => {
    const api = createMemoryApi(() => BASE);
    await api.setSetting('tasks.layout', 'board');
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Board' })).toHaveAttribute('aria-pressed', 'true'));
    expect(screen.getByRole('region', { name: 'Offen' })).toBeInTheDocument();
  });

  it('Ziehen in eine andere Spalte ändert die Phase im Dokument (mit Historie)', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Board' }));
    const card = within(column('Offen')).getByRole('listitem');
    const dt = dataTransfer();
    fireEvent.dragStart(card, { dataTransfer: dt });
    fireEvent.dragOver(column('Wartet'), { dataTransfer: dt });
    expect(column('Wartet')).toHaveClass('wl-board__col--drop');
    await act(async () => {
      fireEvent.drop(column('Wartet'), { dataTransfer: dt });
    });
    // Innerhalb einer Spalte gilt die Reihenfolge im Dokument.
    await waitFor(() => expect(cards('Wartet')).toEqual(['Preise besorgen', 'Antwort Verein']));
    expect(cards('Offen')).toEqual([]);
    const block = (await api.getDocument(plan)).blocks[0];
    expect(block.props.checked).toBe(false);
    expect(statusChipOf(block.content)).toBe('pending');
    expect((await api.history(plan)).length).toBe(2);

    // Nach „Erledigt“: abgehakt, oben in der Spalte.
    const dt2 = dataTransfer();
    fireEvent.dragStart(within(column('Wartet')).getAllByRole('listitem')[0], { dataTransfer: dt2 });
    await act(async () => {
      fireEvent.drop(column('Erledigt'), { dataTransfer: dt2 });
    });
    await waitFor(() => expect(cards('Erledigt')).toEqual(['Preise besorgen', 'Halle reservieren']));
    expect((await api.getDocument(plan)).blocks[0].props.checked).toBe(true);
  });

  it('fremde Drag-Daten (z. B. Text) werden ignoriert', async () => {
    await world();
    fireEvent.click(screen.getByRole('button', { name: 'Board' }));
    const dt = dataTransfer();
    dt.setData('text/plain', 'irgendwas');
    fireEvent.dragOver(column('Wartet'), { dataTransfer: dt });
    expect(column('Wartet')).not.toHaveClass('wl-board__col--drop');
    fireEvent.drop(column('Wartet'), { dataTransfer: dt });
    expect(cards('Wartet')).toEqual(['Antwort Verein']);
  });

  it('Menü einer Karte ändert die Phase ohne Maus-Ziehen', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Board' }));
    fireEvent.click(screen.getByRole('button', { name: 'Status von „Spielplan drucken“ ändern' }));
    const items = screen.getAllByRole('menuitem').map((m) => m.textContent);
    expect(items).toEqual(['Nach „Offen“', 'Nach „Wartet“', 'Nach „Erledigt“', 'Archivieren']);
    await act(async () => {
      fireEvent.click(screen.getByRole('menuitem', { name: 'Nach „Offen“' }));
    });
    await waitFor(() => expect(cards('Offen')).toEqual(['Preise besorgen', 'Spielplan drucken']));
    expect(statusChipOf((await api.getDocument(plan)).blocks[1].content)).toBeNull();
  });

  it('archiviert Erledigte von Hand und stellt sie aus dem Archiv wieder her', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Board' }));
    await act(async () => {
      fireEvent.click(within(column('Erledigt')).getByRole('button', { name: 'Alle archivieren' }));
    });
    await waitFor(() => expect(cards('Erledigt')).toEqual([]));
    expect(within(column('Erledigt')).queryByRole('button', { name: 'Alle archivieren' })).toBeNull();
    expect((await api.listArchivedTasks()).map((t) => t.text)).toEqual(['Halle reservieren', 'Alte Sache']);

    const archive = screen.getByRole('button', { name: /Archiv/ });
    expect(archive).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(archive);
    await screen.findByRole('button', { name: /Archiv \(2\)/ });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '„Alte Sache“ wiederherstellen' }));
    });
    await waitFor(() => expect(cards('Erledigt')).toEqual(['Alte Sache']));
    expect(screen.getByRole('button', { name: /Archiv \(1\)/ })).toBeInTheDocument();
    const block = (await api.getDocument(plan)).blocks[4];
    expect(block.props.checked).toBe(true);
    expect(statusChipOf(block.content)).toBeNull();
  });

  it('Archiv ist leer erklärt; Fehler beim Ändern werden gemeldet', async () => {
    const api = createMemoryApi(() => BASE);
    const d = await api.createDocument('Europe/Berlin', BASE);
    await api.saveDocument(d.id, [todo('a', 'Kaffee')]);
    api.setTaskStatus = () => Promise.reject(new Error('kaputt'));
    await api.setSetting('tasks.layout', 'board');
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Status von „Kaffee“ ändern' }));
    await act(async () => {
      fireEvent.click(screen.getByRole('menuitem', { name: 'Nach „Wartet“' }));
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('Aufgabe nicht geändert: Error: kaputt');
    expect(cards('Offen')).toEqual(['Kaffee']);
    fireEvent.click(screen.getByRole('button', { name: /Archiv/ }));
    expect(await screen.findByText(/Noch nichts archiviert/)).toBeInTheDocument();
  });
});
