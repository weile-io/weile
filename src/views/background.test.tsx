import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BackgroundStatus } from '../api/types';
import { App } from '../App';
import { flushAll, registerFlusher } from '../lib/pendingSaves';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

function desktopApi(initial: BackgroundStatus = { enabled: true, asked: false }) {
  const api = createMemoryApi(() => BASE);
  let status = initial;
  api.backgroundStatus = async () => status;
  api.setRunInBackground = vi.fn(async (enabled: boolean) => {
    status = { enabled, asked: true };
    return status;
  });
  return api;
}

describe('pendingSaves', () => {
  it('wartet auf alle angemeldeten Speicherfunktionen, auch wenn eine fehlschlägt', async () => {
    const done: string[] = [];
    const offA = registerFlusher(async () => {
      await Promise.resolve();
      done.push('a');
    });
    const offB = registerFlusher(() => {
      throw new Error('kaputt');
    });
    const offC = registerFlusher(() => void done.push('c'));
    await flushAll();
    expect(done.sort()).toEqual(['a', 'c']);
    offA();
    offB();
    offC();
    await flushAll();
    expect(done).toHaveLength(2);
  });
});

describe('Hintergrund und Beenden', () => {
  it('erstes Schließen: Frage, Antworten gehen ans Backend, Esc bricht ab', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');

    act(() => api.emit('background-ask'));
    const dialog = await screen.findByRole('alertdialog', { name: 'Im Hintergrund weiterlaufen?' });
    expect(screen.getByRole('button', { name: 'Im Hintergrund weiterlaufen' })).toHaveFocus();
    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(api.calls).toEqual(['answerClose:cancel']);

    act(() => api.emit('background-ask'));
    fireEvent.click(await screen.findByRole('button', { name: 'Beenden' }));
    act(() => api.emit('background-ask'));
    fireEvent.click(await screen.findByRole('button', { name: 'Im Hintergrund weiterlaufen' }));
    expect(api.calls).toEqual(['answerClose:cancel', 'answerClose:quit', 'answerClose:background']);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('versteckt das Backend das Fenster, verschwindet eine offene Frage', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    act(() => api.emit('background-ask'));
    await screen.findByRole('alertdialog');
    act(() => api.emit('window-hidden'));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('Beenden: erst alles speichern, dann quitReady', async () => {
    const api = desktopApi({ enabled: true, asked: true });
    const order: string[] = [];
    const quit = api.quitReady;
    api.quitReady = async (...answer) => {
      order.push('quit');
      return quit(...answer);
    };
    const off = registerFlusher(async () => {
      await new Promise((r) => setTimeout(r, 5));
      order.push('flush');
    });
    render(<App api={api} now={() => BASE} />);
    act(() => api.emit('quit-requested'));
    await waitFor(() => expect(order).toEqual(['flush', 'quit']));
    off();
  });

  it('Beenden speichert einen noch nicht gespeicherten Titel', async () => {
    const api = desktopApi({ enabled: true, asked: true });
    const order: string[] = [];
    const setTitle = api.setTitle;
    api.setTitle = async (id, t) => {
      order.push(`title:${t}`);
      return setTitle(id, t);
    };
    api.quitReady = async () => void order.push('quit');
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    act(() => api.triggerQuickNote(BASE)); // legt ein Dokument an und öffnet es
    fireEvent.change(await screen.findByPlaceholderText('Titel (optional)'), { target: { value: 'Neu' } });
    act(() => api.emit('quit-requested'));
    await waitFor(() => expect(order).toEqual(['title:Neu', 'quit']));
    const [doc] = await api.listDocuments();
    expect(doc.title).toBe('Neu');
  });

  it('Beenden wartet auf eine Aufgabe, die gerade angelegt wird; Schnellnotiz und Links öffnen nichts mehr', async () => {
    const api = desktopApi({ enabled: true, asked: true });
    const create = api.createDocument;
    let go = () => {};
    api.createDocument = async (...args) => {
      await new Promise<void>((r) => (go = r));
      return create(...args);
    };
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    act(() => api.triggerQuickTask(BASE));
    const text = await screen.findByRole('textbox', { name: 'Aufgabe' });
    fireEvent.change(text, { target: { value: 'Steuer' } });
    fireEvent.submit(text.closest('form')!);
    await act(async () => api.emit('quit-requested'));
    const made = vi.spyOn(api, 'createDocument');
    act(() => api.triggerQuickNote(BASE));
    act(() => api.emit('open-tasks'));
    await new Promise((r) => setTimeout(r, 50));
    expect(made).not.toHaveBeenCalled();
    expect(api.calls).toEqual([]);
    go();
    await waitFor(() => expect(api.calls).toEqual(['quitReady:saved']));
    expect((await api.listDocuments()).map((d) => d.openTasks)).toEqual([1]);
  });

  it('Strg/⌘+Q und Palettenbefehl fordern das Beenden an (nur Desktop)', async () => {
    const api = desktopApi({ enabled: true, asked: true });
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    const entry = await screen.findByText('Weile beenden');
    // Erst wenn der Desktop-Status geladen ist, greift auch das Kürzel.
    fireEvent.click(entry);
    await waitFor(() => expect(api.calls).toEqual(['requestQuit']));
    fireEvent.keyDown(window, { key: 'q', ctrlKey: true });
    await waitFor(() => expect(api.calls).toEqual(['requestQuit', 'requestQuit']));
  });

  it('Browser-Vorschau: kein Beenden, keine Einstellung, Strg+Q bleibt unberührt', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    expect(fireEvent.keyDown(window, { key: 'q', ctrlKey: true })).toBe(true); // nicht verhindert
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    await screen.findByRole('dialog');
    expect(screen.queryByText('Weile beenden')).toBeNull();
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    await screen.findByText(/Nur in der Desktop-App verfügbar/);
    expect(screen.queryByRole('region', { name: 'Im Hintergrund' })).toBeNull();
    expect(api.calls).toEqual([]);
  });

  it('Einstellung in der Übersicht ändert das Verhalten beim Schließen', async () => {
    const api = desktopApi({ enabled: true, asked: true });
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const box = await screen.findByRole('checkbox', { name: /im Hintergrund weiterlaufen/ });
    expect(box).toBeChecked();
    fireEvent.click(box);
    await waitFor(() => expect(box).not.toBeChecked());
    expect(api.setRunInBackground).toHaveBeenCalledWith(false);
  });

  it('Fehler beim Speichern der Einstellung wird angezeigt', async () => {
    const api = desktopApi({ enabled: true, asked: true });
    api.setRunInBackground = async () => {
      throw new Error('Datenbank gesperrt');
    };
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    fireEvent.click(await screen.findByRole('checkbox', { name: /im Hintergrund weiterlaufen/ }));
    expect(await screen.findByText(/Datenbank gesperrt/)).toBeInTheDocument();
  });

  it('In-Memory-API: Desktop-Funktionen sind Attrappen', async () => {
    const api = createMemoryApi(() => BASE);
    await expect(api.setRunInBackground(true)).rejects.toThrow(/Desktop-App/);
    await expect(api.answerClose('quit')).resolves.toEqual({ enabled: false, asked: true });
    await expect(api.answerClose('cancel')).resolves.toEqual({ enabled: true, asked: false });
  });
});
