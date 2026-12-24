import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { QuitWindow } from '../api/types';
import { App } from '../App';
import { CalendarSettings } from '../components/CalendarSettings';
import { DuePicker } from '../components/DuePicker';
import { DocWindow } from '../DocWindow';
import { clearLost, keepLost, markSaved, openTexts, retryAll } from '../lib/pendingSaves';
import { emptyPerson } from '../lib/people';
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
  const retried: boolean[] = [];
  api.quitReady = async (unsaved, texts, retrying, round) => {
    answers.push([unsaved, texts, round]);
    retried.push(retrying);
  };
  const quit = (round = 0) => act(async () => api.emit('quit-requested', String(round)));
  const ask = (windows: QuitWindow[], round = 0, n = 1) => act(async () => api.emit('quit-question', JSON.stringify({ round, ask: n, asker: 'main', windows })));
  const cancel = () => act(async () => api.emit('quit-cancelled'));
  return { api, answers, retried, quit, ask, cancel };
}
/** Antwortet erst am Ende des Tests. */
const hung: (() => void)[] = [];
/** Notizen, deren Titel am Ende des Tests vielleicht noch als nicht gespeichert gilt. */
const notes: string[] = [];
const hang = () => new Promise<never>((_, no) => hung.push(() => no(new Error('zu spät'))));
const win = (texts = [EINKAUF], over: Partial<QuitWindow> = {}): QuitWindow => ({ main: true, title: '', answered: true, texts, retrying: true, ...over });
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
    await ask([win(), win([{ title: '', text: 'ohne\nTitel' }]), win([], { main: false, title: 'Reise', answered: false, retrying: false }), win([], { answered: true })]);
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

  it('kopiert und dann abgebrochen: Was nur noch hier steht, zählt danach nicht mehr; anderes schon', async () => {
    const { api, answers, quit, ask, cancel } = setup();
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async () => {} } });
    render(<App api={api} now={() => NOW} />);
    keepLost(EINKAUF, 'a');
    await quit();
    await ask([win([EINKAUF], { retrying: false })]);
    expect(dialog()).toHaveTextContent('geht das verloren.');
    expect(dialog()).not.toHaveTextContent('versucht weiter');
    fireEvent.click(button('Text kopieren'));
    await screen.findByText('Kopiert.');
    keepLost({ title: 'Brief', text: 'neu' }, 'b');
    fireEvent.click(button('Abbrechen'));
    await cancel();
    await quit(1);
    await waitFor(() => expect(answers.at(-1)).toEqual([true, [{ title: 'Brief', text: 'neu' }], 1]));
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

it('scheitert es danach wieder, steht die Meldung nicht jedes Mal neu da', async () => {
  const { api, quit, cancel } = setup();
  const m = await api.createDocument('Europe/Berlin', NOW);
  notes.push(m.id);
  render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={vi.fn()} />);
  await screen.findByTestId('editor');
  vi.useFakeTimers();
  const setTitle = vi.spyOn(api, 'setTitle').mockRejectedValue(new Error('gesperrt'));
  const type = (value: string) => fireEvent.change(screen.getByLabelText('Titel'), { target: { value } });
  type('Später');
  await quit();
  await act(() => vi.advanceTimersByTimeAsync(10));
  await cancel();
  const banner = () => screen.queryByText(/^Titel nicht gespeichert/);
  expect(banner()).toBeInTheDocument();
  fireEvent.click(within(banner()!.closest<HTMLElement>('.wl-error')!).getByRole('button', { name: 'Schließen' }));
  const tried = setTitle.mock.calls.length;
  await act(() => vi.advanceTimersByTimeAsync(RETRY_LATER_MS * 3 + 100));
  expect(setTitle.mock.calls.length).toBe(tried + 3);
  expect(banner()).toBeNull();
  // Eine neue Eingabe, die scheitert, meldet sich wieder.
  type('Später!');
  await act(() => vi.advanceTimersByTimeAsync(1000));
  expect(banner()).toBeInTheDocument();
});

it.each(['Notiz', 'Person'])('hängt ein stiller neuer Versuch, meldet sich etwas anderes trotzdem: %s', async (other) => {
  const { api } = setup();
  const a = await api.createDocument('Europe/Berlin', NOW);
  const b = await api.createDocument('Europe/Berlin', NOW);
  const p = await api.createPerson({ ...emptyPerson(), firstName: 'Ada' });
  notes.push(a.id, b.id);
  const first = render(<DocWindow api={api} id={a.id} now={() => NOW} onClose={vi.fn()} />);
  await within(first.container).findByTestId('editor');
  let open: Parameters<typeof api.onOpenInMain>[0] = () => {};
  api.onOpenInMain = (h) => {
    open = h;
    return () => {};
  };
  const second = render(other === 'Notiz' ? <DocWindow api={api} id={b.id} now={() => NOW} onClose={vi.fn()} /> : <App api={api} now={() => NOW} />);
  if (other === 'Person') act(() => open({ view: 'person', id: p.id }));
  const field = await within(second.container).findByLabelText(other === 'Notiz' ? 'Titel' : 'Vorname');
  vi.useFakeTimers();
  api.setTitle = (id) => (id === a.id ? hang() : Promise.reject(new Error('gesperrt')));
  api.updatePerson = () => Promise.reject(new Error('gesperrt'));
  fireEvent.change(within(first.container).getByLabelText('Titel'), { target: { value: 'Hängt' } });
  let retry = Promise.resolve();
  await act(async () => void (retry = retryAll()));
  fireEvent.change(field, { target: { value: 'Neu' } });
  await act(() => vi.advanceTimersByTimeAsync(1000));
  const banner = () => within(second.container).queryByText(/nicht gespeichert: /);
  expect(banner()).toBeInTheDocument();
  // Derselbe Fehler im nächsten stillen Versuch meldet sich nicht noch einmal, eine neue Eingabe schon.
  api.setTitle = () => Promise.reject(new Error('gesperrt'));
  hung.splice(0).forEach((end) => end());
  await act(() => retry);
  fireEvent.click(within(banner()!.closest<HTMLElement>('.wl-error')!).getByRole('button', { name: 'Schließen' }));
  await act(() => retryAll());
  expect(banner()).toBeNull();
  fireEvent.change(field, { target: { value: 'Noch neuer' } });
  await act(() => vi.advanceTimersByTimeAsync(1000));
  expect(banner()).toBeInTheDocument();
});

it('hört ein Fenster erst nach dem Abbrechen von einem Versuch, bleibt es nicht gesperrt', async () => {
  const { api, answers, quit } = setup();
  render(<App api={api} now={() => NOW} />);
  await act(async () => api.emit('quit-cancelled', '1'));
  await quit(0);
  expect([screen.queryByText('Weile wird beendet …'), answers]).toEqual([null, []]);
  await quit(1);
  await waitFor(() => expect(answers).toEqual([[false, [], 1]]));
  await act(async () => api.emit('quit-cancelled', '1')); // betrifft diesen Versuch nicht
  expect(screen.getByText('Weile wird beendet …')).toBeInTheDocument();
});

describe('Was beim Beenden zählt', () => {
  it('Text, den eine verlassene Notiz nicht speichern konnte, wird weiter versucht und gemeldet, sobald sich etwas ändert', async () => {
    const { api, answers, retried, quit } = setup();
    render(<App api={api} now={() => NOW} />);
    keepLost(EINKAUF, 'a');
    vi.useFakeTimers();
    await quit();
    await act(() => vi.advanceTimersByTimeAsync(RETRY_MS * 2.5));
    expect(answers).toEqual([[true, [EINKAUF], 0]]);
    expect(retried).toEqual([false]); // speichern lässt es sich nirgends mehr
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

  it('auch der offene Dialog „Neue Aufgabe“, aber nur mit Text', async () => {
    const { api, answers, quit, cancel } = setup();
    render(<App api={api} now={() => NOW} />);
    act(() => api.triggerQuickTask(NOW));
    const text = await screen.findByRole('textbox', { name: 'Aufgabe' });
    await quit(0);
    await waitFor(() => expect(answers).toEqual([[false, [], 0]]));
    await cancel();
    fireEvent.change(text, { target: { value: 'Steuer abgeben' } });
    await quit(1);
    await waitFor(() => expect(answers.at(-1)).toEqual([true, [{ title: 'Neue Aufgabe', text: 'Steuer abgeben' }], 1]));
    await cancel();
    expect(text).toHaveValue('Steuer abgeben');
  });

  it('auch ein halb getippter Geburtstag', async () => {
    const { api, answers, quit } = setup();
    const p = await api.createPerson({ ...(await import('../lib/people')).emptyPerson(), firstName: 'Anna' });
    let open: Parameters<typeof api.onOpenInMain>[0] = () => {};
    api.onOpenInMain = (h) => {
      open = h;
      return () => {};
    };
    render(<App api={api} now={() => NOW} />);
    act(() => open({ view: 'person', id: p.id }));
    fireEvent.change(await screen.findByLabelText('Geburtstag'), { target: { value: '12.3' } });
    await quit();
    await waitFor(() => expect(answers).toEqual([[true, [{ title: 'Anna', text: 'Geburtstag: 12.3' }], 0]]));
  });

  it('auch eine getippte Fälligkeit und ein noch nicht hinzugefügter Kalender, solange sie dastehen', async () => {
    const due = render(<DuePicker value={null} now={() => NOW} onApply={vi.fn()} onRemove={vi.fn()} onCancel={vi.fn()} />);
    expect(openTexts()).toEqual([]);
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'morgen 1' } });
    expect(openTexts()).toEqual([{ title: 'Fälligkeit', text: 'morgen 1' }]);
    due.unmount();
    render(<CalendarSettings api={setup().api} />);
    await act(async () => {});
    fireEvent.change(screen.getByPlaceholderText(/^https/), { target: { value: 'https://example.org/k.ics' } });
    expect(openTexts()).toEqual([{ title: 'Neuer Kalender', text: 'https://example.org/k.ics' }]);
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

describe('Notizfenster schließen', () => {
  async function shown() {
    const s = setup();
    const m = await s.api.createDocument('Europe/Berlin', NOW);
    notes.push(m.id);
    let handler: (() => Promise<boolean>) | null = null;
    const closed = vi.fn();
    const close = async () => {
      if (await handler!()) closed();
    };
    const onClose = vi.fn(() => void close());
    render(
      <DocWindow
        api={s.api}
        id={m.id}
        now={() => NOW}
        onClose={onClose}
        onCloseRequested={(h) => {
          handler = h;
          return () => void (handler = null);
        }}
      />,
    );
    await screen.findByTestId('editor');
    return { ...s, id: m.id, close: () => act(close), start: close, closed };
  }
  const type = (value: string) => fireEvent.change(screen.getByLabelText('Titel'), { target: { value } });

  it('mit Text, der sich nicht speichern lässt: Es fragt und bleibt nach „Abbrechen“ offen', async () => {
    const { api, id, close, closed } = await shown();
    const setTitle = api.setTitle;
    api.setTitle = () => Promise.reject(new Error('gesperrt'));
    type('Geht nicht');
    await close();
    expect(closed).not.toHaveBeenCalled();
    expect(dialog()).toHaveTextContent('Geht nicht');
    expect(dialog()).toHaveTextContent('Schließt du das Fenster jetzt, geht das verloren.');
    expect(button('Abbrechen')).toHaveFocus();
    fireEvent.click(button('Abbrechen'));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(document.querySelector('.wl-app')).not.toHaveAttribute('inert');
    // Geht es wieder, schließt es ohne Frage.
    api.setTitle = setTitle;
    await close();
    expect(closed).toHaveBeenCalledOnce();
    expect((await api.getDocument(id)).title).toBe('Geht nicht');
  });

  it('„Trotzdem schließen“ schließt, auch wenn das Speichern nie antwortet', async () => {
    const { api, start, closed } = await shown();
    api.setTitle = hang;
    api.discardIfEmpty = hang;
    vi.useFakeTimers();
    type('Hängt');
    void start();
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_MS + 100));
    expect(dialog()).toHaveTextContent('Hängt');
    fireEvent.click(button('Trotzdem schließen'));
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(closed).toHaveBeenCalledOnce();
  });

  it('gelingt es, während gefragt wird, steht es da', async () => {
    const { api, close, closed } = await shown();
    const setTitle = api.setTitle;
    api.setTitle = () => Promise.reject(new Error('gesperrt'));
    type('Später');
    await close();
    api.setTitle = setTitle;
    await waitFor(() => expect(dialog()).toHaveAccessibleName('Jetzt ist alles gespeichert'), { timeout: RETRY_MS + 1000 });
    fireEvent.click(button('Schließen'));
    await waitFor(() => expect(closed).toHaveBeenCalledOnce());
  });

  it('während des Beendens fragt nur das Beenden; Schließen heißt dann „Abbrechen“', async () => {
    const { api, close, closed, quit, ask } = await shown();
    api.setTitle = () => Promise.reject(new Error('gesperrt'));
    type('Geht nicht');
    await close();
    expect(button('Trotzdem schließen')).toBeInTheDocument();
    await quit();
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await close();
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await ask([win()]);
    expect(button('Trotzdem beenden')).toBeInTheDocument();
    await close();
    expect(api.calls).toContain('cancelQuit');
    expect(closed).not.toHaveBeenCalled();
  });
});
