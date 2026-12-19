import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { dueOf, findTasks, replaceDue, withTaskChecked, withTaskDue } from '../lib/blocks';
import { flushAll, trackSave } from '../lib/pendingSaves';
import { TICK_MS } from '../lib/clock';
import { HOUR, MINUTE } from '../lib/time';
import { emptyPerson } from '../lib/people';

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

describe('Aufgabe ohne Notiz anlegen', () => {
  it('legt eine kleine Notiz zum jetzigen Zeitpunkt mit nur dieser Aufgabe an', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Aufgaben' }));
    const field = await screen.findByRole('textbox', { name: 'Neue Aufgabe' });
    fireEvent.change(field, { target: { value: 'Milch kaufen #Einkauf' } });
    fireEvent.submit(field.closest('form')!);
    // Die Kopfzeile wiederholt den Text nicht, sie nennt nur „Notiz“ und den Zeitpunkt.
    expect(await screen.findAllByText(/Milch kaufen/)).toHaveLength(1);
    expect(screen.getByRole('region', { name: 'Notiz' })).toBeInTheDocument();
    await waitFor(() => expect((field as HTMLInputElement).value).toBe(''));
    const tasks = await api.listTasks(false);
    expect(tasks).toHaveLength(1);
    const meta = tasks[0].document;
    expect(meta.anchorAt).toBe(BASE);
    expect(meta.tags).toEqual(['einkauf']);
    const doc = await api.getDocument(meta.id);
    expect(doc.blocks).toHaveLength(1);
    expect(doc.blocks[0].type).toBe('checkListItem');
  });
});
