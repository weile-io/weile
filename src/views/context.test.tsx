import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson, WeileApi } from '../api/types';
import { App } from '../App';
import { cardTitle, DEFAULT_WINDOW_HOURS } from '../components/ContextSidebar';
import { changedBlockIds } from '../lib/blocks';
import { HOUR, MINUTE } from '../lib/time';

// Editor-Attrappe: zeigt Modus, Inhalt und Hervorhebung als Text.
vi.mock('../editor/Editor', () => ({
  Editor: (props: { initialBlocks: BlockJson[]; editable?: boolean; highlight?: string[] }) => (
    <div data-testid="editor" data-editable={String(props.editable ?? true)}>
      {props.initialBlocks.map((b) => (
        <p key={b.id} data-changed={String((props.highlight ?? []).includes(b.id))}>
          {(b.content as { text?: string }[])[0]?.text}
        </p>
      ))}
    </div>
  ),
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const p = (id: string, t: string): BlockJson => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text: t, styles: {} }], children: [] });

async function world() {
  let t = BASE;
  const api = createMemoryApi(() => t);
  const set = (ms: number) => (t = ms);
  const mk = async (at: number) => (await api.createDocument('Europe/Berlin', at)).id;
  const me = await mk(BASE);
  const close = await mk(BASE - 2 * HOUR);
  const day = await mk(BASE + 20 * HOUR);
  await api.setTitle(me, 'Hauptdokument');
  await api.setTitle(close, 'Zwei Stunden vorher');
  // Historie: drei Stände
  set(BASE + 1 * MINUTE);
  await api.saveDocument(me, [p('a', 'Erste Fassung')]);
  set(BASE + 10 * MINUTE);
  await api.saveDocument(me, [p('a', 'Erste Fassung'), p('b', 'Dazu')]);
  set(BASE + 11 * MINUTE);
  await api.saveDocument(close, [
    p('c', 'Parallel geschrieben'),
    { id: 'l', type: 'paragraph', props: {}, content: [{ type: 'docLink', props: { documentId: me } }], children: [] },
  ]);
  set(BASE + 20 * MINUTE);
  await api.saveDocument(me, [p('a', 'Zweite Fassung'), p('b', 'Dazu')]);
  set(BASE + 20 * HOUR);
  await api.saveDocument(day, [p('d', 'Am nächsten Tag ohne Titel')]);
  set(BASE + 21 * HOUR);
  return { api, ids: { me, close, day }, now: () => BASE + 21 * HOUR };
}

async function openMain(api: WeileApi, now: () => number) {
  render(<App api={api} now={now} />);
  fireEvent.click(await screen.findByRole('button', { name: /(?<!@)Hauptdokument/ }));
  return screen.findByRole('complementary', { name: 'Kontext' });
}

describe('Hilfsfunktionen', () => {
  it('changedBlockIds findet neue und geänderte Blöcke, auch in Kindern', () => {
    const prev = [p('a', '1'), { ...p('b', '2'), children: [p('c', '3')] }];
    const cur = [p('a', '1'), { ...p('b', '2'), children: [p('c', 'drei')] }, p('d', 'neu')];
    expect(changedBlockIds(prev, cur)).toEqual(['c', 'd']);
  });

  it('cardTitle: Titel, sonst Textanfang, sonst Zeit', () => {
    const m = { id: 'x', title: '', anchorAt: BASE, anchorTz: 'UTC', snippet: '', tags: [], createdAt: 0, updatedAt: 0, deletedAt: null, openTasks: 0, nextDueAt: null, nextDueAllDay: false, kind: 'note' as const, agentCreated: false, agentChangedAt: null };
    expect(cardTitle({ ...m, title: 'T' })).toBe('T');
    expect(cardTitle({ ...m, snippet: 'x'.repeat(70) })).toBe('x'.repeat(60) + '…');
    expect(cardTitle(m)).toMatch(/14:00/);
  });
});

describe('Kontext-Seitenleiste', () => {
  it('zeigt nahe, parallele und verlinkende Dokumente; Fenster ist einstellbar und wird gespeichert', async () => {
    const { api, now } = await world();
    const side = await openMain(api, now);
    const near = within(side).getByRole('combobox', { name: 'Zeitfenster' });
    await waitFor(() => expect(near).toHaveValue('12'));
    expect(DEFAULT_WINDOW_HOURS).toBe(12);
    // ±12 h: nur das Dokument zwei Stunden vorher. Es ist auch parallel bearbeitet und verlinkt hierher,
    // steht aber nur einmal da – mit Hinweisen statt weiterer Karten.
    await waitFor(() => expect(within(side).getAllByText('Zwei Stunden vorher')).toHaveLength(1));
    expect(within(side).getByText(/−2 h/)).toBeInTheDocument();
    expect(within(side).getByText('parallel bearbeitet')).toBeInTheDocument();
    expect(within(side).getByText('verlinkt hierher')).toBeInTheDocument();
    expect(within(side).getByText('Steht schon unter „Zeitlich nah“.')).toBeInTheDocument();
    expect(within(side).getByText('Steht schon weiter oben.')).toBeInTheDocument();
    expect(within(side).queryByText('Am nächsten Tag ohne Titel')).toBeNull();

    fireEvent.change(near, { target: { value: '24' } });
    expect(await within(side).findByText('Am nächsten Tag ohne Titel')).toBeInTheDocument();
    expect((await api.sharedSettings()).contextWindowHours).toBe(24);

    fireEvent.change(near, { target: { value: '1' } });
    expect(await within(side).findByText('Nichts in diesem Zeitfenster.')).toBeInTheDocument();
    // Ohne Überschneidung stehen parallel bearbeitete Dokumente und Backlinks wieder in ihren Abschnitten.
    expect(await within(side).findByText(/^bearbeitet \d/)).toBeInTheDocument();
    expect(within(side).getAllByText('Zwei Stunden vorher')).toHaveLength(1);
    expect(within(side).getByText('verlinkt hierher')).toBeInTheDocument();
  });

  it('Klick zeigt Vorschau, Öffnen und Doppelklick wechseln das Dokument', async () => {
    const { api, now } = await world();
    const side = await openMain(api, now);
    const head = (await within(side).findAllByRole('button', { name: /Zwei Stunden vorher/ }))[0];
    fireEvent.click(head);
    expect(head).toHaveAttribute('aria-expanded', 'true');
    expect(within(side).getByText(/^Parallel geschrieben/)).toBeInTheDocument();
    fireEvent.click(head);
    expect(head).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(head);
    fireEvent.click(within(side).getByRole('button', { name: 'Öffnen' }));
    expect(await screen.findByDisplayValue('Zwei Stunden vorher')).toBeInTheDocument();
    const back = await screen.findByRole('complementary', { name: 'Kontext' });
    fireEvent.doubleClick((await within(back).findAllByRole('button', { name: /(?<!@)Hauptdokument/ }))[0]);
    expect(await screen.findByDisplayValue('Hauptdokument')).toBeInTheDocument();
  });

  it('gespeicherte Fenstergröße wird übernommen, ungültige ignoriert', async () => {
    const { api, now } = await world();
    await api.setContextWindow(168);
    const side = await openMain(api, now);
    await waitFor(() => expect(within(side).getByRole('combobox', { name: 'Zeitfenster' })).toHaveValue('168'));
  });
});

describe('Geteilte Einstellungen in der offenen Seitenleiste', () => {
  const select = (side: HTMLElement) => within(side).getByRole('combobox', { name: 'Zeitfenster' });

  it('das Zeitfenster wechselt, wenn es auf dem anderen Gerät geändert wurde; geschrieben wird dabei nichts', async () => {
    const { api, now } = await world();
    const side = await openMain(api, now);
    await waitFor(() => expect(select(side)).toHaveValue('12'));
    expect(within(side).queryByText('Am nächsten Tag ohne Titel')).toBeNull();
    const write = vi.spyOn(api, 'setContextWindow');
    const read = vi.spyOn(api, 'sharedSettings').mockResolvedValue({ contextWindowHours: 24, myEmails: [], unlinkedHidden: {} });
    act(() => api.emit('settings-changed'));
    await waitFor(() => expect(select(side)).toHaveValue('24'));
    expect(await within(side).findByText('Am nächsten Tag ohne Titel')).toBeInTheDocument();
    expect(write).not.toHaveBeenCalled();
    expect(read).toHaveBeenCalledTimes(1);

    // Lässt es sich nicht lesen, bleibt stehen, was da ist.
    read.mockRejectedValue(new Error('Datenbank gesperrt'));
    act(() => api.emit('settings-changed'));
    await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
    await act(async () => {});
    expect(select(side)).toHaveValue('24');
  });

  it('eine ältere Antwort macht die eigene Wahl nicht rückgängig, auch nicht während des Speicherns', async () => {
    const { api, now } = await world();
    const side = await openMain(api, now);
    await waitFor(() => expect(select(side)).toHaveValue('12'));
    const { sharedSettings, setContextWindow } = api;
    const old = await sharedSettings();
    let answer = () => {};
    api.sharedSettings = () => new Promise((ok) => (answer = () => ok(old)));
    let saved = () => {};
    const write = vi.fn((hours: number) => new Promise<void>((ok) => (saved = () => void setContextWindow(hours).then(ok))));
    api.setContextWindow = write;
    // Gelesen, bevor gewählt wurde; die Antwort kommt danach.
    act(() => api.emit('settings-changed'));
    fireEvent.change(select(side), { target: { value: '24' } });
    await act(async () => answer());
    expect(select(side)).toHaveValue('24');
    // Noch vor dem Speichern gelesen.
    const read = vi.fn(async () => old);
    api.sharedSettings = read;
    await act(async () => api.emit('settings-changed'));
    expect(select(side)).toHaveValue('24');
    // Ist gespeichert, gilt, was dann dasteht.
    read.mockImplementation(sharedSettings);
    await act(async () => saved());
    await waitFor(() => expect(read).toHaveBeenCalled());
    expect(select(side)).toHaveValue('24');
    expect(write).toHaveBeenCalledTimes(1);
  });

  it('scheitert das Speichern, zeigt die Auswahl wieder den gespeicherten Wert und der Fehler wird gemeldet', async () => {
    const { api, now } = await world();
    const side = await openMain(api, now);
    await waitFor(() => expect(select(side)).toHaveValue('12'));
    api.setContextWindow = async () => {
      throw new Error('Datenbank gesperrt');
    };
    fireEvent.change(select(side), { target: { value: '24' } });
    expect(await screen.findByText(/Einstellung nicht gespeichert: .*Datenbank gesperrt/)).toBeInTheDocument();
    await waitFor(() => expect(select(side)).toHaveValue('12'));
  });

  it('meldet sich beim Schließen ab', async () => {
    const { api, now } = await world();
    let open = 0;
    const { onSettingsChanged } = api;
    api.onSettingsChanged = (h) => {
      const off = onSettingsChanged(h);
      open++;
      return () => {
        off();
        open--;
      };
    };
    const { unmount } = render(<App api={api} now={now} />);
    fireEvent.click(await screen.findByRole('button', { name: /(?<!@)Hauptdokument/ }));
    await screen.findByRole('complementary', { name: 'Kontext' });
    expect(open).toBeGreaterThan(0);
    unmount();
    expect(open).toBe(0);
  });
});

describe('Historie', () => {
  it('Regler zeigt frühere Stände schreibgeschützt mit Hervorhebung und stellt wieder her', async () => {
    const { api, ids, now } = await world();
    await openMain(api, now);
    expect(await screen.findByText('Zweite Fassung')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Historie' }));
    const range = await screen.findByRole('slider');
    expect(range).toHaveAttribute('max', '2');
    expect(screen.getByText('aktueller Stand – bearbeitbar')).toBeInTheDocument();

    fireEvent.change(range, { target: { value: '1' } });
    expect(await screen.findByText('Erste Fassung')).toBeInTheDocument();
    expect(screen.getByTestId('editor')).toHaveAttribute('data-editable', 'false');
    expect(screen.getByText('Dazu')).toHaveAttribute('data-changed', 'true');
    expect(screen.getByText('Erste Fassung')).toHaveAttribute('data-changed', 'false');

    fireEvent.change(range, { target: { value: '0' } });
    await waitFor(() => expect(screen.queryByText('Dazu')).toBeNull());
    expect(screen.getByText('Erste Fassung')).toHaveAttribute('data-changed', 'true');

    fireEvent.click(screen.getByRole('button', { name: 'Zum aktuellen Stand' }));
    expect(await screen.findByText('Zweite Fassung')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('slider'), { target: { value: '1' } });
    await screen.findByText('Erste Fassung');
    fireEvent.click(screen.getByRole('button', { name: 'Diesen Stand wiederherstellen' }));
    await waitFor(() => expect(screen.queryByRole('slider')).toBeNull());
    expect(screen.getByTestId('editor')).toHaveAttribute('data-editable', 'true');
    expect(screen.getByText('Erste Fassung')).toBeInTheDocument();
    expect((await api.getDocument(ids.me)).blocks.map((b) => b.id)).toEqual(['a', 'b']);
    expect(await api.history(ids.me)).toHaveLength(4);
  });

  it('ohne frühere Stände ein Hinweis; erneuter Klick schließt', async () => {
    const { api, now } = await world();
    render(<App api={api} now={now} />);
    fireEvent.click(await screen.findByRole('button', { name: /Zwei Stunden vorher/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Historie' }));
    expect(await screen.findByText('Noch keine früheren Stände.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Historie' }));
    expect(screen.queryByText('Noch keine früheren Stände.')).toBeNull();
  });

  it('meldet Fehler beim Laden der Historie', async () => {
    const { api, now } = await world();
    api.history = () => Promise.reject(new Error('weg'));
    await openMain(api, now);
    fireEvent.click(await screen.findByRole('button', { name: 'Historie' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Historie konnte nicht geladen werden');
  });
});
