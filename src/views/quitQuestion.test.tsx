import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { QuitWindow } from '../api/types';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { clearLost, keepLost, markSaved } from '../lib/pendingSaves';
import { ANSWER_MS, RETRY_LATER_MS, RETRY_MS } from '../lib/quit';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));
const drawn = vi.hoisted(() => ({ timeline: 0 }));
vi.mock('./TimelineView', () => ({
  TimelineView: () => {
    drawn.timeline++;
    return <p>Timeline</p>;
  },
}));

const NOW = new Date(2026, 11, 24, 14, 0).getTime();
const EINKAUF = { title: 'Einkauf', text: 'Milch und Brot' };

function setup() {
  const api = createMemoryApi(() => NOW);
  api.backgroundStatus = async () => ({ enabled: true, asked: true });
  const answers: [boolean, { title: string; text: string }[], number][] = [];
  api.quitReady = async (...a) => void answers.push(a);
  const quit = (round = 0) => act(async () => api.emit('quit-requested', String(round)));
  const ask = (windows: QuitWindow[], round = 0, n = 1) => act(async () => api.emit('quit-question', JSON.stringify({ round, ask: n, asker: 'main', windows })));
  const cancel = () => act(async () => api.emit('quit-cancelled'));
  return { api, answers, quit, ask, cancel };
}
/** Antwortet erst am Ende des Tests. */
const hung: (() => void)[] = [];
/** Notizen, deren Titel am Ende des Tests vielleicht noch als nicht gespeichert gilt. */
const notes: string[] = [];
const hang = () => new Promise<never>((_, no) => hung.push(() => no(new Error('zu spät'))));
const win = (texts = [EINKAUF], over: Partial<QuitWindow> = {}): QuitWindow => ({ main: true, title: '', answered: true, texts, ...over });
const dialog = () => screen.getByRole('alertdialog');
const press = (el: Element, key: string) => fireEvent.keyDown(el, { key });
const button = (name: string) => within(dialog()).getByRole('button', { name });

afterEach(async () => {
  vi.useRealTimers();
  cleanup();
  hung.splice(0).forEach((end) => end());
  await act(async () => {});
  notes.splice(0).forEach((id) => markSaved(`title:${id}`));
  clearLost();
});

describe('Frage vor dem Beenden', () => {
  it('nennt, was nicht gespeichert ist, auch in anderen Fenstern; der Fokus steht auf „Abbrechen“', async () => {
    const { api, quit, ask } = setup();
    render(<App api={api} now={() => NOW} />);
    await quit();
    await ask([win(), win([{ title: '', text: 'ohne\nTitel' }]), win([], { main: false, title: 'Reise', answered: false }), win([], { answered: true })]);
    expect(dialog()).toHaveAccessibleName('Nicht alles ist gespeichert');
    expect(dialog()).toHaveTextContent('Einkauf Milch und Brot');
    expect(dialog()).toHaveTextContent('Notiz ohne Titel ohne Titel');
    expect(dialog()).toHaveTextContent('Das Fenster „Reise“ antwortet nicht.');
    expect(dialog()).toHaveTextContent('Das Hauptfenster speichert noch, oder es ging nicht.');
    expect(button('Abbrechen')).toHaveFocus();
    expect(document.querySelector('.wl-app')).toHaveAttribute('inert');
    expect(dialog().closest('[inert]')).toBeNull();
    expect(screen.queryByText('Weile wird beendet …')).toBeNull();
    expect(api.calls).toEqual(['quitQuestionShown:1']);
  });

  it('geht mit der Tastatur; außerhalb holt jede Taste nur den Fokus zurück', async () => {
    const { api, quit, ask } = setup();
    render(<App api={api} now={() => NOW} />);
    await quit();
    await ask([win()]);
    press(button('Abbrechen'), 'Tab');
    expect(button('Text kopieren')).toHaveFocus();
    fireEvent.keyDown(button('Text kopieren'), { key: 'Tab', shiftKey: true });
    expect(button('Abbrechen')).toHaveFocus();
    act(() => button('Abbrechen').blur());
    expect(press(document.body, 'Enter')).toBe(false);
    expect(button('Abbrechen')).toHaveFocus();
    expect(api.calls).toEqual(['quitQuestionShown:1']);
    press(button('Abbrechen'), 'Escape');
    expect(api.calls).toEqual(['quitQuestionShown:1', 'cancelQuit']);
    fireEvent.click(button('Trotzdem beenden'));
    expect(api.calls.at(-1)).toBe('quitAnyway');
  });

  it('„Text kopieren“ kopiert alles und lässt die Frage stehen', async () => {
    const { api, quit, ask } = setup();
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    render(<App api={api} now={() => NOW} />);
    await quit();
    await ask([win(), win([{ title: 'Brief', text: 'Liebe Anna' }])]);
    fireEvent.click(button('Text kopieren'));
    await screen.findByText('Kopiert.');
    expect(writeText).toHaveBeenCalledWith('Einkauf\n\nMilch und Brot\n\n---\n\nBrief\n\nLiebe Anna');
    expect(dialog()).toBeInTheDocument();
  });

  it('gelingt das Speichern, während gefragt wird, steht es da; geht es doch wieder schief, auch', async () => {
    const { api, quit, ask } = setup();
    render(<App api={api} now={() => NOW} />);
    await quit();
    await ask([win()]);
    await ask([]);
    expect(dialog()).toHaveAccessibleName('Jetzt ist alles gespeichert');
    expect(dialog()).not.toHaveTextContent('verloren.');
    expect(screen.queryByRole('button', { name: 'Trotzdem beenden' })).toBeNull();
    expect(button('Abbrechen')).toHaveFocus();
    fireEvent.click(button('Beenden'));
    expect(api.calls).toEqual(['quitQuestionShown:1', 'quitAnyway']);
    await ask([win()]);
    expect(button('Trotzdem beenden')).toBeInTheDocument();
  });

  it('fragt ein anderes Fenster oder gehört die Frage zu einem früheren Versuch, steht hier keine', async () => {
    const { api, quit, ask, cancel } = setup();
    render(<App api={api} now={() => NOW} />);
    await quit(3);
    await ask([win()], 2);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await ask([win()], 3);
    await act(async () => api.emit('quit-question'));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await cancel();
    await ask([win()], 3);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
});

describe('Beenden abgebrochen', () => {
  it('alles geht wie vorher: Fokus, Eingaben, Speichern, und das nächste Beenden antwortet neu', async () => {
    const { api, answers, quit, ask, cancel } = setup();
    const setTitle = api.setTitle;
    api.setTitle = () => Promise.reject(new Error('gesperrt'));
    render(<App api={api} now={() => NOW} />);
    act(() => api.triggerQuickNote(NOW));
    const title = await screen.findByPlaceholderText('Titel (optional)');
    act(() => title.focus());
    fireEvent.change(title, { target: { value: 'Geht nicht' } });
    await quit(0);
    await waitFor(() => expect(answers).toEqual([[true, [{ title: 'Geht nicht', text: '' }], 0]]));
    expect(title).not.toHaveFocus();
    await ask([win([{ title: 'Geht nicht', text: '' }])]);
    await cancel();
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(screen.queryByText('Weile wird beendet …')).toBeNull();
    expect(document.querySelector('.wl-app')).not.toHaveAttribute('inert');
    await waitFor(() => expect(title).toHaveFocus());
    for (const type of ['keydown', 'beforeinput', 'paste', 'cut', 'drop']) {
      const event = new Event(type, { bubbles: true, cancelable: true });
      title.dispatchEvent(event);
      expect([type, event.defaultPrevented]).toEqual([type, false]);
    }
    api.setTitle = setTitle;
    fireEvent.change(title, { target: { value: 'Geht wieder' } });
    await quit(1);
    await waitFor(() => expect(answers.at(-1)).toEqual([false, [], 1]));
    expect((await api.listDocuments()).map((d) => d.title)).toEqual(['Geht wieder']);
  });

  it('was währenddessen aus einem Notizfenster kam, öffnet sich danach', async () => {
    const { api, quit, cancel } = setup();
    let open: Parameters<typeof api.onOpenInMain>[0] = () => {};
    api.onOpenInMain = (h) => {
      open = h;
      return () => {};
    };
    const m = await api.createDocument('Europe/Berlin', NOW);
    render(<App api={api} now={() => NOW} />);
    await quit();
    act(() => open({ view: 'doc', id: m.id }));
    expect(screen.queryByTestId('editor')).toBeNull();
    await cancel();
    await screen.findByTestId('editor');
  });
});

it('nach „Abbrechen“ wird weiter versucht zu speichern, auch wenn niemand mehr tippt', async () => {
  const { api, quit, cancel } = setup();
  const setTitle = api.setTitle;
  const m = await api.createDocument('Europe/Berlin', NOW);
  notes.push(m.id);
  render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={vi.fn()} />);
  await screen.findByTestId('editor');
  vi.useFakeTimers();
  api.setTitle = () => Promise.reject(new Error('gesperrt'));
  fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Später' } });
  await quit();
  await cancel();
  await act(() => vi.advanceTimersByTimeAsync(RETRY_LATER_MS + 100));
  api.setTitle = setTitle;
  await act(() => vi.advanceTimersByTimeAsync(RETRY_LATER_MS));
  expect((await api.getDocument(m.id)).title).toBe('Später');
});

describe('Was beim Beenden zählt', () => {
  it('Text, den eine verlassene Notiz nicht speichern konnte, wird weiter versucht und gemeldet, sobald sich etwas ändert', async () => {
    const { api, answers, quit } = setup();
    render(<App api={api} now={() => NOW} />);
    keepLost(EINKAUF, 'a');
    vi.useFakeTimers();
    await quit();
    await act(() => vi.advanceTimersByTimeAsync(RETRY_MS * 2.5));
    expect(answers).toEqual([[true, [EINKAUF], 0]]);
    clearLost();
    await act(() => vi.advanceTimersByTimeAsync(RETRY_MS));
    expect(answers).toEqual([[true, [EINKAUF], 0], [false, [], 0]]);
  });

  it('antwortet das Speichern nicht, meldet das Fenster trotzdem, was offen ist', async () => {
    const { api, answers, quit } = setup();
    api.setTitle = hang;
    const m = await api.createDocument('Europe/Berlin', NOW);
    notes.push(m.id);
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={vi.fn()} />);
    await screen.findByTestId('editor');
    vi.useFakeTimers();
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Hängt' } });
    await quit();
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_MS - 100));
    expect(answers).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(answers).toEqual([[true, [{ title: 'Hängt', text: '' }], 0]]);
  });
});

it('Beenden zeichnet die Ansicht nicht neu', async () => {
  const { api, answers, quit } = setup();
  render(<App api={api} now={() => NOW} />);
  await screen.findByText('Timeline', { selector: 'p' });
  await act(() => new Promise((r) => setTimeout(r, 50)));
  const before = drawn.timeline;
  await quit();
  await waitFor(() => expect(document.querySelector('.wl-app')).toHaveAttribute('inert'));
  expect(answers).toHaveLength(1);
  expect(drawn.timeline).toBe(before);
});
