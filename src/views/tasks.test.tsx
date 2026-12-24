import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { dueOf, findTasks, replaceDue, withTaskChecked, withTaskDue } from '../lib/blocks';
import { flushAll, trackSave } from '../lib/pendingSaves';
import { TICK_MS } from '../lib/clock';
import { HOUR, MINUTE } from '../lib/time';
import { emptyPerson } from '../lib/people';
import { appMenu } from '../test/menu';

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
      { blockId: 'b', text: 'Kind', checked: false, dueAt: null, dueAllDay: false, status: 'open' },
      { blockId: 'c', text: 'Oben', checked: true, dueAt: null, dueAllDay: false, status: 'closed' },
      { blockId: 'd', text: 'Unter', checked: false, dueAt: null, dueAllDay: false, status: 'open' },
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

const dueEl = (at: number, allDay = true) => ({ type: 'due', props: { at, allDay, tz: 'Europe/Berlin' } });

describe('Fälligkeit in Blöcken', () => {
  it('nimmt die früheste gültige Fälligkeit', () => {
    expect(dueOf([dueEl(5000), dueEl(3000, false), dueEl(0)])).toEqual({ at: 3000, allDay: false });
    expect(dueOf([{ type: 'text', text: 'x' }])).toBeNull();
    expect(dueOf(undefined)).toBeNull();
    const [t] = findTasks([{ ...todo('a', 'Preise '), content: [...text('Preise '), dueEl(BASE)] }]);
    expect(t).toMatchObject({ text: 'Preise', dueAt: BASE, dueAllDay: true });
  });

  it('ersetzt bzw. entfernt die Fälligkeit am Ende des Inhalts', () => {
    const tz = 'Europe/Berlin';
    expect(replaceDue([...text('Halle  '), dueEl(1)], { at: 9, allDay: false, tz })).toEqual([
      ...text('Halle'),
      { type: 'text', text: ' ', styles: {} },
      { type: 'due', props: { at: 9, allDay: false, tz } },
    ]);
    expect(replaceDue([...text('Halle '), dueEl(1), { type: 'text', text: ' ', styles: {} }], null)).toEqual(text('Halle'));
    expect(replaceDue(undefined, { at: 9, allDay: true, tz })).toEqual([{ type: 'due', props: { at: 9, allDay: true, tz } }]);
    expect(withTaskDue([p('x', 'kein Task')], 'x', null)).toBeNull();
    expect(withTaskDue([p('x', 'y', [todo('t', 'Kind')])], 't', { at: 9, allDay: true, tz })![0].children[0].content).toHaveLength(3);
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

    await api.setTaskDue(old.id, 'x', { at: BASE + HOUR, allDay: false, tz: 'Europe/Berlin' });
    expect((await api.listTasks(false)).find((x) => x.blockId === 'x')).toMatchObject({ dueAt: BASE + HOUR, dueAllDay: false });
    await expect(api.setTaskDue(old.id, 'x', { at: 0, allDay: true, tz: 'Europe/Berlin' })).rejects.toThrow(/Ungültig/);
    await expect(api.setTaskDue(old.id, 'fehlt', null)).rejects.toThrow(/Nicht gefunden/);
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

  it('zeigt verlinkte Dokumente und erwähnte Personen im Aufgabentext und in der Überschrift', async () => {
    const api = createMemoryApi(() => BASE);
    const topic = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.setTitle(topic, 'Vereinsheim');
    const anna = await api.createPerson({ ...emptyPerson(), firstName: 'Anna', lastName: 'Berger' });
    const doc = (await api.createDocument('Europe/Berlin', BASE)).id;
    const linked = [{ type: 'text', text: 'Schlüssel für ', styles: {} }, { type: 'docLink', props: { documentId: topic } }, { type: 'text', text: ' bei ', styles: {} }, { type: 'personMention', props: { personId: anna.id } }];
    await api.saveDocument(doc, [
      { id: 'h', type: 'paragraph', props: {}, content: linked, children: [] },
      { id: 't', type: 'checkListItem', props: { checked: false }, content: linked, children: [] },
    ]);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    const group = await screen.findByRole('region', { name: 'Schlüssel für @Vereinsheim bei @Anna Berger Schlüssel für @V…' });
    expect(within(group).getByRole('checkbox').parentElement?.textContent).toBe('Schlüssel für @Vereinsheim bei @Anna Berger');
  });

  it('Link auf eine Notiz ohne Titel erscheint mit ihrem Zeitpunkt', async () => {
    const api = createMemoryApi(() => BASE);
    // 13:00 UTC = 14:00 in Berlin; gezeigt wird die Zeit in der Zone der Notiz.
    const target = (await api.createDocument('Europe/Berlin', Date.UTC(2026, 11, 6, 13, 0))).id;
    const doc = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.saveDocument(doc, [{ id: 't', type: 'checkListItem', props: { checked: false }, content: [{ type: 'text', text: 'Nachbereiten ', styles: {} }, { type: 'docLink', props: { documentId: target } }], children: [] }]);
    expect((await api.listTasks(false)).map((t) => t.text)).toEqual(['Nachbereiten @2026-12-06 14:00']);
  });

  it('abhaken ändert den Block im Dokument und bleibt durchgestrichen stehen', async () => {
    const { api, plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    const box = await screen.findByRole('checkbox', { name: 'Preise besorgen' });
    fireEvent.click(box);
    await waitFor(() => expect(screen.getByText('2 offen')).toBeInTheDocument());
    expect(box).toBeChecked();
    expect(box.closest('li')).toHaveClass('wl-task--done');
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

describe('Aufgaben und Papierkorb folgen dem anderen Gerät', () => {
  const open = async () => {
    const w = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    const box = await screen.findByRole('checkbox', { name: 'Preise besorgen' });
    const blocks = async () => (await w.api.getDocument(w.plan)).blocks;
    const there = async (change: (blocks: BlockJson[]) => BlockJson[]) => {
      const next = change(await blocks());
      await act(async () => w.api.testing.foreignEdit(w.plan, next, 'Mac'));
    };
    return { ...w, box, there };
  };
  const names = () => screen.getAllByRole('checkbox').map((c) => c.getAttribute('aria-label'));

  it('übernimmt Haken, Text und Neues, ohne dass etwas springt', async () => {
    const { box, there } = await open();
    const before = names();
    box.focus();
    await there((blocks) => blocks.map((b) => (b.content && JSON.stringify(b.content).includes('Preise') ? withTaskChecked([b], b.id, true)![0] : b)));
    await waitFor(() => expect(box).toBeChecked());
    expect(names()).toEqual(before);
    expect(box).toHaveFocus();
    expect(screen.getByText('2 offen')).toBeInTheDocument();
    await there((blocks) => [...blocks, todo('neu', 'Pokale bestellen')]);
    expect(await screen.findByRole('checkbox', { name: 'Pokale bestellen' })).toBeInTheDocument();
    await there((blocks) => blocks.filter((b) => b.id !== 'neu'));
    await waitFor(() => expect(screen.queryByRole('checkbox', { name: 'Pokale bestellen' })).toBeNull());
  });

  it('wartet, solange hier eine Fälligkeit gewählt oder etwas gespeichert wird', async () => {
    const { api, box, there } = await open();
    fireEvent.click(screen.getByRole('button', { name: 'Fälligkeit setzen für „Preise besorgen“' }));
    await there((blocks) => [...blocks, todo('neu', 'Pokale bestellen')]);
    expect(screen.queryByRole('checkbox', { name: 'Pokale bestellen' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Fälligkeit setzen für „Preise besorgen“' }));
    expect(await screen.findByRole('checkbox', { name: 'Pokale bestellen' })).toBeInTheDocument();
    // Ein Stand von vor dem Abhaken nimmt den Haken nicht wieder weg.
    const list = api.listTasks;
    let answer = () => {};
    api.listTasks = async (...args) => {
      const old = await list(...args);
      await new Promise<void>((done) => (answer = done));
      return old;
    };
    await there((blocks) => [...blocks, todo('neu2', 'Urkunden drucken')]);
    fireEvent.click(box);
    await waitFor(() => expect(screen.getByText('3 offen')).toBeInTheDocument());
    api.listTasks = list;
    await act(async () => answer());
    expect(await screen.findByRole('checkbox', { name: 'Urkunden drucken' })).toBeInTheDocument();
    expect(box).toBeChecked();
  });

  it('der Papierkorb zeigt, was drüben gelöscht oder zurückgeholt wurde', async () => {
    const { api, plan } = await world();
    await api.trash(plan);
    await appMenu('Papierkorb');
    expect(await screen.findByText('Wattturnier')).toBeInTheDocument();
    const { blocks } = await api.getDocument(plan);
    await act(async () => api.testing.foreignEdit(plan, blocks, 'Mac'));
    expect(await screen.findByText('Der Papierkorb ist leer.')).toBeInTheDocument();
  });
});

describe('Aufgabenansicht: Fälligkeit', () => {
  // BASE + HOUR (Ansicht) = Sonntag, 6.12.2026, 15:00
  async function dueWorld() {
    const api = createMemoryApi(() => BASE);
    const d = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
    await api.setTitle(d.id, 'Wattturnier');
    const day = (n: number) => new Date(2026, 11, 6 + n).getTime();
    await api.saveDocument(d.id, [
      { ...todo('a', 'Später '), content: [...text('Später '), dueEl(day(5))] },
      { ...todo('b', 'Alt '), content: [...text('Alt '), dueEl(day(-1))] },
      { ...todo('c', 'Heute '), content: [...text('Heute '), dueEl(day(0))] },
      todo('d', 'Ohne'),
    ]);
    render(<App api={api} now={() => BASE + HOUR} />);
    await screen.findByRole('button', { name: /Wattturnier/ });
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    await screen.findByRole('heading', { name: 'Aufgaben' });
    return { api, doc: d.id, day };
  }

  it('gliedert in Überfällig, Heute, Demnächst und Ohne Fälligkeit', async () => {
    await dueWorld();
    const names = (label: string) =>
      within(screen.getByRole('region', { name: label }))
        .getAllByRole('checkbox')
        .map((c) => c.parentElement?.textContent);
    expect(names('Überfällig')).toEqual(['Alt']);
    expect(names('Heute')).toEqual(['Heute']);
    expect(names('Demnächst')).toEqual(['Später']);
    expect(screen.getByRole('heading', { name: 'Ohne Fälligkeit 1' })).toBeInTheDocument();
    expect(names('Wattturnier')).toEqual(['Ohne']);
    expect(screen.getByRole('button', { name: 'Fällig gestern – ändern' })).toHaveClass('wl-due--overdue');
  });

  it('setzt, ändert und entfernt die Fälligkeit aus der Liste', async () => {
    const { api, doc, day } = await dueWorld();
    fireEvent.click(screen.getByRole('button', { name: 'Fälligkeit setzen für „Ohne“' }));
    const dialog = screen.getByRole('dialog', { name: 'Fälligkeit' });
    expect(within(dialog).queryByRole('button', { name: 'Entfernen' })).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Morgen' }));
    await waitFor(() => expect(screen.getAllByRole('checkbox', { name: 'Ohne' })[0].closest('section')).toHaveAttribute('aria-label', 'Demnächst'));
    expect((await api.listTasks(false)).find((t) => t.blockId === 'd')).toMatchObject({ dueAt: day(1), dueAllDay: true });

    // Per Text mit Uhrzeit ändern.
    fireEvent.click(screen.getByRole('button', { name: 'Fällig morgen – ändern' }));
    const input = screen.getByLabelText(/als Text eingeben/);
    fireEvent.change(input, { target: { value: 'quatsch' } });
    expect(screen.getByText('Nicht erkannt')).toBeInTheDocument();
    fireEvent.change(input, { target: { value: 'heute 18 uhr' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Fällig heute 18:00 – ändern' })).toBeInTheDocument());

    // Entfernen.
    fireEvent.click(screen.getByRole('button', { name: 'Fällig heute 18:00 – ändern' }));
    fireEvent.click(screen.getByRole('button', { name: 'Entfernen' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Fälligkeit setzen für „Ohne“' })).toBeInTheDocument());
    const content = (await api.getDocument(doc)).blocks[3].content as { type: string }[];
    expect(content.map((c) => c.type)).toEqual(['text']);
  });

  it('nach Mitternacht rutscht „Heute“ ohne Neuladen nach „Überfällig“', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const api = createMemoryApi(() => BASE);
      const d = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
      await api.setTitle(d.id, 'Wattturnier');
      await api.saveDocument(d.id, [{ ...todo('c', 'Heute '), content: [...text('Heute '), dueEl(new Date(2026, 11, 6).getTime())] }]);
      let t = BASE + HOUR;
      render(<App api={api} now={() => t} />);
      const badge = await screen.findByRole('img', { name: '1 offene Aufgabe, nächste fällig heute' });
      expect(badge).toHaveClass('wl-taskbadge--today');
      fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
      await screen.findByRole('heading', { name: 'Aufgaben' });
      expect(screen.getByRole('region', { name: 'Heute' })).toBeInTheDocument();

      t = new Date(2026, 11, 7, 0, 5).getTime(); // App bleibt über Mitternacht offen
      act(() => vi.advanceTimersByTime(TICK_MS));
      expect(screen.getByRole('region', { name: 'Überfällig' })).toBeInTheDocument();
      expect(screen.queryByRole('region', { name: 'Heute' })).toBeNull();
      expect(screen.getByRole('button', { name: 'Fällig gestern – ändern' })).toHaveClass('wl-due--overdue');
    } finally {
      vi.useRealTimers();
    }
  });

  it('Escape schließt den Wähler ohne Änderung; Fehler werden gemeldet', async () => {
    const { api } = await dueWorld();
    fireEvent.click(screen.getByRole('button', { name: 'Fälligkeit setzen für „Ohne“' }));
    fireEvent.keyDown(screen.getByLabelText(/als Text eingeben/), { key: 'Escape' });
    expect(screen.queryByRole('dialog', { name: 'Fälligkeit' })).toBeNull();

    api.setTaskDue = () => Promise.reject(new Error('kaputt'));
    fireEvent.click(screen.getByRole('button', { name: 'Fälligkeit setzen für „Ohne“' }));
    fireEvent.click(within(screen.getByRole('dialog', { name: 'Fälligkeit' })).getByRole('button', { name: 'Heute' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Fälligkeit nicht geändert: Error: kaputt');
  });
});

describe('F15: Aufgaben an Dokumentkarten und Sprung zum Block', () => {
  it('Timeline zeigt Zahl offener Aufgaben und nächste Fälligkeit, rot wenn überfällig', async () => {
    const api = createMemoryApi(() => BASE);
    const a = await api.createDocument('Europe/Berlin', BASE - HOUR);
    await api.setTitle(a.id, 'Mit Aufgaben');
    const yesterday = new Date(2026, 11, 5).getTime();
    await api.saveDocument(a.id, [
      { ...todo('x', 'Alt '), content: [...text('Alt '), dueEl(yesterday)] },
      todo('y', 'Ohne'),
      todo('z', 'Fertig', true),
    ]);
    const b = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
    await api.setTitle(b.id, 'Nur offen');
    await api.saveDocument(b.id, [todo('k', 'Kaffee')]);
    const c = await api.createDocument('Europe/Berlin', BASE - 3 * HOUR);
    await api.setTitle(c.id, 'Keine');
    render(<App api={api} now={() => BASE + HOUR} />);
    const badgeA = await screen.findByRole('img', { name: '2 offene Aufgaben, nächste fällig gestern' });
    expect(badgeA).toHaveClass('wl-taskbadge--overdue');
    expect(badgeA).toHaveTextContent('☐ 2 · gestern');
    expect(screen.getByRole('img', { name: '1 offene Aufgabe' })).toHaveTextContent('☐ 1');
    expect(within(screen.getByRole('button', { name: /Keine/ })).queryByRole('img')).toBeNull();
  });

  it('Seitenleiste zeigt das Abzeichen an Karten zeitlich naher Dokumente', async () => {
    const api = createMemoryApi(() => BASE);
    const a = await api.createDocument('Europe/Berlin', BASE);
    await api.setTitle(a.id, 'Hier');
    const b = await api.createDocument('Europe/Berlin', BASE - HOUR);
    await api.setTitle(b.id, 'Nachbar');
    await api.saveDocument(b.id, [todo('k', 'Kaffee')]);
    render(<App api={api} now={() => BASE + HOUR} />);
    fireEvent.click(await screen.findByRole('button', { name: /Hier/ }));
    const sidebar = await screen.findByRole('complementary', { name: 'Kontext' });
    expect(await within(sidebar).findByRole('img', { name: '1 offene Aufgabe' })).toBeInTheDocument();
  });

  it('Klick auf den Aufgabentext öffnet das Dokument und springt zur Aufgabe', async () => {
    const { plan } = await world();
    fireEvent.click(screen.getByRole('button', { name: 'Aufgaben' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Spielplan drucken' }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(`editor:${plan}:b`);
  });
});

describe('Neue Aufgabe (Dialog)', () => {
  const dialog = () => screen.findByRole('dialog', { name: 'Neue Aufgabe' });
  const textField = (d: HTMLElement) => within(d).getByRole('textbox', { name: 'Aufgabe' });

  it('legt aus der Aufgabenansicht eine kleine Notiz mit nur dieser Aufgabe an', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    fireEvent.click(await screen.findByRole('button', { name: '+ Aufgabe' }));
    const d = await dialog();
    fireEvent.change(textField(d), { target: { value: 'Milch kaufen #Einkauf' } });
    fireEvent.submit(textField(d).closest('form')!);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // Die Liste lädt neu; die Kopfzeile wiederholt den Text nicht, sie nennt nur „Notiz“.
    expect(await screen.findAllByText(/Milch kaufen/)).toHaveLength(1);
    expect(screen.getByRole('region', { name: 'Notiz' })).toBeInTheDocument();
    expect(screen.getByText('Aufgabe angelegt.')).toBeInTheDocument();
    const tasks = await api.listTasks(false);
    expect(tasks).toHaveLength(1);
    const meta = tasks[0].document;
    expect(meta.anchorAt).toBe(BASE);
    expect(meta.tags).toEqual(['einkauf']);
    const doc = await api.getDocument(meta.id);
    expect(doc.blocks).toHaveLength(1);
    expect(doc.blocks[0].type).toBe('checkListItem');
  });

  it('erkennt die Fälligkeit am Ende; verworfen bleibt sie Text', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    fireEvent.keyDown(window, { key: 'N', ctrlKey: true, shiftKey: true });
    const d = await dialog();
    fireEvent.change(textField(d), { target: { value: 'Steuer abgeben bis morgen 10 Uhr' } });
    expect(within(d).getByText(/aus „bis morgen 10 Uhr“/)).toBeInTheDocument();
    fireEvent.click(within(d).getByRole('button', { name: 'Anlegen' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    let [task] = await api.listTasks(false);
    expect(task.text).toBe('Steuer abgeben');
    expect(task.dueAt).toBe(BASE + 20 * HOUR); // morgen 10:00
    expect(task.dueAllDay).toBe(false);

    fireEvent.keyDown(window, { key: 'N', ctrlKey: true, shiftKey: true });
    const d2 = await dialog();
    fireEvent.change(textField(d2), { target: { value: 'Guten Morgen sagen heute' } });
    fireEvent.click(within(d2).getByRole('button', { name: '„heute“ als Text behalten' }));
    expect(within(d2).queryByText(/aus „heute“/)).toBeNull();
    fireEvent.click(within(d2).getByRole('button', { name: 'Anlegen' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    [task] = (await api.listTasks(false)).filter((x) => x.text.startsWith('Guten'));
    expect(task.text).toBe('Guten Morgen sagen heute');
    expect(task.dueAt).toBeNull();
  });

  it('Befehlspalette: „Aufgabe: …“ öffnet den Dialog mit dem Text; hängt an eine gewählte Notiz an', async () => {
    const api = createMemoryApi(() => BASE);
    const target = await api.createDocument('Europe/Berlin', BASE - HOUR);
    await api.setTitle(target.id, 'Projekt Garten');
    await api.saveDocument(target.id, [p('x', 'Beete planen')]);
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Projekt Garten');
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.change(await screen.findByRole('combobox'), { target: { value: 'Aufgabe: Erde kaufen' } });
    fireEvent.click(await screen.findByText('Neue Aufgabe: Erde kaufen'));
    const d = await dialog();
    expect(textField(d)).toHaveValue('Erde kaufen');
    fireEvent.click(within(d).getByRole('button', { name: 'Notiz wählen …' }));
    fireEvent.change(within(d).getByRole('textbox', { name: 'Notiz oder Thema suchen' }), { target: { value: 'Garten' } });
    fireEvent.click(await within(d).findByRole('button', { name: /Projekt Garten/ }));
    fireEvent.click(within(d).getByRole('button', { name: 'Anlegen' }));
    expect(await screen.findByText('Aufgabe an „Projekt Garten“ angehängt.')).toBeInTheDocument();
    const doc = await api.getDocument(target.id);
    expect(doc.blocks.map((b) => b.type)).toEqual(['paragraph', 'checkListItem']);
    expect(await api.listDocuments()).toHaveLength(1);
  });

  it('hängt auch an eine geöffnete Notiz an; ein alter Editor-Stand überschreibt die Aufgabe nicht', async () => {
    const api = createMemoryApi(() => BASE);
    const target = await api.createDocument('Europe/Berlin', BASE - HOUR);
    await api.setTitle(target.id, 'Offen');
    await api.saveDocument(target.id, [p('x', 'Vorher')]);
    api.openDocuments.set(target.id, 1);
    const seen: string[][] = [];
    api.onBlocksAppended(({ id, blocks }) => id === target.id && seen.push(blocks.map((b) => b.id)));
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Offen');
    act(() => api.triggerQuickTask(BASE - 5 * MINUTE));
    const d = await dialog();
    fireEvent.change(textField(d), { target: { value: 'Etwas' } });
    fireEvent.click(within(d).getByRole('button', { name: 'Notiz wählen …' }));
    fireEvent.click(await within(d).findByRole('button', { name: /Offen/ }));
    fireEvent.click(within(d).getByRole('button', { name: 'Anlegen' }));
    expect(await screen.findByText('Aufgabe an „Offen“ angehängt.')).toBeInTheDocument();
    // Der offene Editor bekommt die Aufgabe gemeldet …
    expect(seen).toHaveLength(1);
    const [taskId] = seen[0];
    // … und speichert er vorher noch seinen alten Stand, bleibt sie trotzdem.
    await api.saveDocument(target.id, [p('x', 'Vorher geändert')]);
    expect((await api.getDocument(target.id)).blocks.map((b) => b.id)).toEqual(['x', taskId]);
    // Hat er sie einmal gespeichert, gilt wieder sein Stand – auch Löschen.
    await api.saveDocument(target.id, [p('x', 'Vorher geändert'), (await api.getDocument(target.id)).blocks[1]]);
    await api.saveDocument(target.id, [p('x', 'Ohne Aufgabe')]);
    expect((await api.getDocument(target.id)).blocks.map((b) => b.id)).toEqual(['x']);
  });
});

describe('Aufgabe ändern, während ihre Notiz in einem Editor offen ist', () => {
  it('meldet die Änderung; ein alter Editor-Stand dreht sie nicht zurück, getippter Text bleibt', async () => {
    const api = createMemoryApi(() => BASE);
    const doc = await api.createDocument('Europe/Berlin', BASE);
    await api.saveDocument(doc.id, [todo('t', 'Milch')]);
    api.openDocuments.set(doc.id, 1);
    const seen: unknown[] = [];
    api.onTaskEdited((e) => seen.push(e));
    await api.setTaskChecked(doc.id, 't', true);
    expect(seen).toEqual([{ id: doc.id, blockId: 't', edit: { kind: 'status', status: 'closed' } }]);
    // Der Editor hatte inzwischen getippt, aber den Haken noch nicht übernommen.
    await api.saveDocument(doc.id, [todo('t', 'Milch und Brot')]);
    let [task] = await api.listTasks(true);
    expect([task.text, task.checked]).toEqual(['Milch und Brot', true]);
    // Übernommen und gespeichert: ab jetzt gilt der Editor, auch wenn man den Haken wieder löst.
    await api.saveDocument(doc.id, [todo('t', 'Milch und Brot', true)]);
    await api.saveDocument(doc.id, [todo('t', 'Milch und Brot', false)]);
    [task] = await api.listTasks(true);
    expect(task.checked).toBe(false);
  });

  it('ist die Notiz nicht offen, wird nichts gemeldet und nichts nachgetragen', async () => {
    const api = createMemoryApi(() => BASE);
    const doc = await api.createDocument('Europe/Berlin', BASE);
    await api.saveDocument(doc.id, [todo('t', 'Milch')]);
    const seen: unknown[] = [];
    api.onTaskEdited((e) => seen.push(e));
    await api.setTaskChecked(doc.id, 't', true);
    await api.saveDocument(doc.id, [todo('t', 'Milch')]);
    expect(seen).toEqual([]);
    const [task] = await api.listTasks(true);
    expect(task.checked).toBe(false);
  });
});
