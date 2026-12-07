import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { findTasks, withTaskChecked } from '../lib/blocks';
import { flushAll, trackSave } from '../lib/pendingSaves';
import { HOUR, MINUTE } from '../lib/time';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const text = (t: string) => [{ type: 'text', text: t, styles: {} }];
const todo = (id: string, t: string, checked = false, children: BlockJson[] = []): BlockJson => ({
  id,
  type: 'checkListItem',
  props: { checked, textColor: 'default' },
  content: text(t),
  children,
});
const p = (id: string, t: string, children: BlockJson[] = []): BlockJson => ({ id, type: 'paragraph', props: {}, content: text(t), children });

describe('Aufgaben-Hilfsfunktionen', () => {
  it('findet Checklisten-Blöcke in Dokument-Reihenfolge, auch verschachtelt', () => {
    const blocks = [p('a', 'Absatz', [todo('b', 'Kind')]), todo('c', 'Oben', true, [todo('d', 'Unter')])];
    expect(findTasks(blocks)).toEqual([
      { blockId: 'b', text: 'Kind', checked: false },
      { blockId: 'c', text: 'Oben', checked: true },
      { blockId: 'd', text: 'Unter', checked: false },
    ]);
  });

  it('hakt genau eine Aufgabe ab und lässt andere props stehen', () => {
    const blocks = [p('a', 'x', [todo('b', 'Kind')])];
    const next = withTaskChecked(blocks, 'b', true)!;
    expect(next[0].children[0].props).toEqual({ checked: true, textColor: 'default' });
    expect(blocks[0].children[0].props.checked).toBe(false);
    expect(withTaskChecked(blocks, 'a', true)).toBeNull();
    expect(withTaskChecked(blocks, 'fehlt', true)).toBeNull();
  });
});

describe('In-Memory-API: Aufgaben', () => {
  it('liefert offene nach Ankerzeit, erledigte nach Zeitpunkt des Abhakens', async () => {
    let t = BASE;
    const api = createMemoryApi(() => t);
    const old = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
    const neu = await api.createDocument('Europe/Berlin', BASE);
    await api.saveDocument(old.id, [todo('x', 'Erste'), todo('y', 'Zweite')]);
    await api.saveDocument(neu.id, [todo('n', 'Neu'), todo('m', 'Fertig', true)]);
    t += MINUTE;
    await api.setTaskChecked(old.id, 'y', true);

    const all = await api.listTasks(true);
    expect(all.map((x) => `${x.documentId}:${x.blockId}`)).toEqual([`${neu.id}:n`, `${old.id}:x`, `${old.id}:y`, `${neu.id}:m`]);
    expect(all[2].checkedAt).toBe(BASE + MINUTE);
    expect(all[3].checkedAt).toBe(BASE);
    expect((await api.listTasks(false)).map((x) => x.blockId)).toEqual(['n', 'x']);

    await expect(api.setTaskChecked(old.id, 'fehlt', true)).rejects.toThrow(/Nicht gefunden/);
    await api.trash(old.id);
    expect((await api.listTasks(true)).map((x) => x.blockId)).toEqual(['n', 'm']);
  });
});

describe('pendingSaves', () => {
  it('flushAll wartet auch auf laufende Speichervorgänge', async () => {
    let resolve!: () => void;
    let done = false;
    void trackSave(new Promise<void>((r) => (resolve = r))).then(() => (done = true));
    const flushed = flushAll().then(() => done);
    resolve();
    expect(await flushed).toBe(true);
  });
});

async function world() {
  const api = createMemoryApi(() => BASE);
  const plan = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
  await api.setTitle(plan.id, 'Wattturnier');
  await api.saveDocument(plan.id, [p('h', 'Offene Punkte'), todo('a', 'Preise besorgen'), todo('b', 'Spielplan drucken'), todo('c', 'Halle reservieren', true)]);
  const shop = await api.createDocument('Europe/Berlin', BASE - 1 * HOUR);
  await api.setTitle(shop.id, 'Einkauf');
  await api.saveDocument(shop.id, [todo('k', 'Kaffee')]);
  render(<App api={api} now={() => BASE + HOUR} />);
  await screen.findByRole('button', { name: /Wattturnier/ });
  return { api, plan: plan.id, shop: shop.id };
}

describe('Aufgabenansicht', () => {
  it('zeigt offene Aufgaben je Dokument, neuestes Dokument zuerst', async () => {
    await world();
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    expect(await screen.findByRole('heading', { name: 'Aufgaben' })).toBeInTheDocument();
    expect(screen.getByText('3 offen')).toBeInTheDocument();
    const groups = screen.getAllByRole('region');
    expect(groups.map((g) => g.getAttribute('aria-label'))).toEqual(['Einkauf', 'Wattturnier']);
    expect(within(groups[1]).getAllByRole('checkbox').map((c) => c.parentElement?.textContent)).toEqual([
      'Preise besorgen',
      'Spielplan drucken',
    ]);
    expect(screen.queryByText('Halle reservieren')).toBeNull();
  });

  it('abhaken ändert den Block im Dokument und bleibt durchgestrichen stehen', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    const box = await screen.findByRole('checkbox', { name: 'Preise besorgen' });
    fireEvent.click(box);
    await waitFor(() => expect(screen.getByText('2 offen')).toBeInTheDocument());
    expect(box).toBeChecked();
    expect(box.closest('li')).toHaveClass('ctx-task--done');
    const doc = await api.getDocument(plan);
    expect(doc.blocks[1].props.checked).toBe(true);
    expect(await api.history(plan)).toHaveLength(2);

    // Fehlklick sofort zurücknehmen.
    fireEvent.click(box);
    await waitFor(() => expect(screen.getByText('3 offen')).toBeInTheDocument());
    expect((await api.getDocument(plan)).blocks[1].props.checked).toBe(false);
  });

  it('klappt Erledigte auf und öffnet das Dokument per Klick', async () => {
    const { plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    const toggle = await screen.findByRole('button', { name: /Erledigt \(1\)/ });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(toggle);
    expect(screen.getByRole('checkbox', { name: 'Halle reservieren' })).toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: /Wattturnier · erledigt/ }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(`editor:${plan}`);
  });

  it('meldet Fehler beim Abhaken und lässt den Haken weg', async () => {
    const { api } = await world();
    api.setTaskChecked = () => Promise.reject(new Error('kaputt'));
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    const box = await screen.findByRole('checkbox', { name: 'Kaffee' });
    await act(async () => {
      fireEvent.click(box);
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('Aufgabe nicht geändert: Error: kaputt');
    expect(box).not.toBeChecked();
  });

  it('erklärt, wie Aufgaben entstehen, und ist über die Befehlspalette erreichbar', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.click(await screen.findByRole('option', { name: /Aufgaben anzeigen/ }));
    expect(await screen.findByText(/Keine offenen Aufgaben/)).toHaveTextContent('„Checkliste“');
    expect(screen.queryByRole('button', { name: /Erledigt/ })).toBeNull();
  });
});
