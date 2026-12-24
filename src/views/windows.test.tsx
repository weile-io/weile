import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { WeileApi } from '../api/types';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { clearLost, unsavedTexts } from '../lib/pendingSaves';
import { appMenu, docMenu } from '../test/menu';

const editorApi: { current: WeileApi | null } = { current: null };
vi.mock('../editor/Editor', () => ({
  Editor: (props: { api: WeileApi; documentId: string }) => {
    editorApi.current = props.api;
    return <div data-testid="editor">editor:{props.documentId}</div>;
  },
}));

const NOW = new Date(2026, 11, 13, 12, 0).getTime();

/** Memory-API mit nachgebauten Desktop-Fenstern. */
function desktop() {
  const api = createMemoryApi(() => NOW);
  const open = new Set<string>();
  let toMain: ((r: { view: 'doc' | 'person'; id: string; moved?: boolean }) => void) | null = null;
  let opened: ((id: string) => void) | null = null;
  Object.defineProperty(api, 'windowsSupported', { value: true });
  api.openDocWindow = vi.fn(async (id: string) => void open.add(id));
  api.focusDocWindow = vi.fn(async (id: string) => open.has(id));
  api.docWindowOpen = async (id) => open.has(id);
  api.onOpenInMain = (h) => {
    toMain = h;
    return () => (toMain = null);
  };
  api.onDocWindowOpened = (h) => {
    opened = h;
    return () => (opened = null);
  };
  /** Ein Notizfenster öffnet `id` in einem eigenen Fenster. */
  const openedElsewhere = (id: string) => {
    open.add(id);
    return act(async () => opened?.(id));
  };
  return { api, open, openedElsewhere, sendToMain: (r: { view: 'doc' | 'person'; id: string; moved?: boolean }) => act(() => toMain?.(r)) };
}

describe('Notiz in eigenem Fenster', () => {
  it('„In neuem Fenster öffnen“: Fenster auf, Hauptfenster zurück, leere Notiz wird nicht verworfen', async () => {
    const { api } = desktop();
    render(<App api={api} now={() => NOW} />);
    await screen.findByText('Noch keine Dokumente.');
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    await screen.findByTestId('editor');
    const [doc] = await api.listDocuments();
    await docMenu('In neuem Fenster öffnen');
    await waitFor(() => expect(api.openDocWindow).toHaveBeenCalledWith(doc.id));
    await waitFor(() => expect(screen.queryByTestId('editor')).toBeNull());
    // Die (noch leere) Notiz lebt im Fenster weiter.
    expect((await api.listDocuments()).map((d) => d.id)).toEqual([doc.id]);
  });

  it('eine schon im Fenster offene Notiz wird dort nach vorn geholt statt doppelt geöffnet', async () => {
    const { api, open, sendToMain } = desktop();
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Im Fenster');
    open.add(m.id);
    render(<App api={api} now={() => NOW} />);
    fireEvent.click(await screen.findByRole('button', { name: /Im Fenster/ }));
    await waitFor(() => expect(api.focusDocWindow).toHaveBeenCalledWith(m.id));
    expect(screen.queryByTestId('editor')).toBeNull();
    // Link aus einem Notizfenster auf eine andere Notiz: öffnet im Hauptfenster.
    const other = await api.createDocument('Europe/Berlin', NOW);
    sendToMain({ view: 'doc', id: other.id });
    expect(await screen.findByTestId('editor')).toHaveTextContent(other.id);
    // „Im Hauptfenster öffnen“ aus dem Fenster der Notiz selbst: hier zeigen, nicht zum Fenster springen.
    sendToMain({ view: 'doc', id: m.id, moved: true });
    await waitFor(() => expect(screen.getByTestId('editor')).toHaveTextContent(m.id));
  });

  describe('Zurück und Vorwärts', () => {
    const key = (k: string) => fireEvent.keyDown(window, { key: k, ctrlKey: true });
    const settled = () => act(async () => void (await new Promise((r) => setTimeout(r, 20))));

    it('zeigen eine Notiz nicht, die ihr eigenes Fenster hat', async () => {
      const { api } = desktop();
      const m = await api.createDocument('Europe/Berlin', NOW);
      await api.setTitle(m.id, 'Einkauf');
      render(<App api={api} now={() => NOW} />);
      fireEvent.click(await screen.findByRole('button', { name: /Einkauf/ }));
      fireEvent.click(await screen.findByRole('button', { name: 'In neuem Fenster öffnen' }));
      await waitFor(() => expect(screen.queryByTestId('editor')).toBeNull());
      // Dahinter kommt nichts mehr: Das Fenster der Notiz kommt nach vorn.
      key(']');
      await waitFor(() => expect(api.focusDocWindow).toHaveBeenLastCalledWith(m.id));
      await settled();
      expect(screen.queryByTestId('editor')).toBeNull();
      expect(screen.getByRole('button', { name: /Einkauf/ })).toBeInTheDocument();
    });

    it('überspringen sie, auch bei schnellem Drücken, und zeigen sie wieder, wenn das Fenster zu ist', async () => {
      const { api, open, sendToMain } = desktop();
      const ids: string[] = [];
      for (const title of ['Eins', 'Zwei', 'Drei']) {
        const m = await api.createDocument('Europe/Berlin', NOW);
        await api.setTitle(m.id, title);
        ids.push(m.id);
      }
      render(<App api={api} now={() => NOW} />);
      await screen.findByRole('button', { name: /Eins/ });
      for (const id of ids) {
        sendToMain({ view: 'doc', id, moved: true });
        await waitFor(() => expect(screen.getByTestId('editor')).toHaveTextContent(id));
      }
      open.add(ids[1]);
      vi.mocked(api.focusDocWindow).mockClear();
      key('[');
      await waitFor(() => expect(screen.getByTestId('editor')).toHaveTextContent(ids[0]));
      key(']');
      await waitFor(() => expect(screen.getByTestId('editor')).toHaveTextContent(ids[2]));
      key('[');
      key('[');
      await waitFor(() => expect(screen.queryByTestId('editor')).toBeNull());
      expect(api.focusDocWindow).not.toHaveBeenCalled();
      open.clear();
      key(']');
      key(']');
      await waitFor(() => expect(screen.getByTestId('editor')).toHaveTextContent(ids[1]));
    });

    it('zeigen eine zweite Notiz nicht daneben, wenn sie ihr eigenes Fenster hat', async () => {
      const { api, open } = desktop();
      const [a, b] = [await api.createDocument('Europe/Berlin', NOW), await api.createDocument('Europe/Berlin', NOW)];
      await api.setTitle(a.id, 'Links');
      await api.setTitle(b.id, 'Rechts');
      render(<App api={api} now={() => NOW} />);
      fireEvent.click(await screen.findByRole('button', { name: /Links/ }));
      const near = await screen.findByRole('complementary', { name: 'Kontext' });
      fireEvent.click((await within(near).findAllByRole('button', { name: /Rechts/ }))[0], { metaKey: true });
      await waitFor(() => expect(screen.getAllByTestId('editor')).toHaveLength(2));
      key('[');
      await waitFor(() => expect(screen.getAllByTestId('editor')).toHaveLength(1));
      open.add(b.id);
      key(']');
      await settled();
      expect(screen.getAllByTestId('editor').map((e) => e.textContent)).toEqual([`editor:${a.id}`]);
    });
  });

  describe('Was sein eigenes Fenster bekommt, steht im Hauptfenster nirgends mehr', () => {
    const key = (k: string) => fireEvent.keyDown(window, { key: k, ctrlKey: true });
    const settled = () => act(async () => void (await new Promise((r) => setTimeout(r, 20))));
    const shown = () => screen.queryAllByTestId('editor').map((e) => e.textContent!.replace('editor:', ''));
    afterEach(() => clearLost());
    const inWindow = async () => fireEvent.click((await screen.findAllByRole('button', { name: 'In neuem Fenster öffnen' }))[0]);

    async function main(...titles: string[]) {
      const d = desktop();
      const ids: string[] = [];
      for (const title of titles) {
        const m = await d.api.createDocument('Europe/Berlin', NOW);
        await d.api.setTitle(m.id, title);
        ids.push(m.id);
      }
      render(<App api={d.api} now={() => NOW} />);
      await screen.findByRole('button', { name: new RegExp(titles[0]) });
      const show = async (id: string) => {
        d.sendToMain({ view: 'doc', id, moved: true });
        await waitFor(() => expect(shown()).toEqual([id]));
      };
      const beside = async (title: string) => {
        const near = await screen.findByRole('complementary', { name: 'Kontext' });
        fireEvent.click((await within(near).findAllByRole('button', { name: new RegExp(title) }))[0], { metaKey: true });
        await waitFor(() => expect(shown()).toHaveLength(2));
      };
      return { ...d, ids, show, beside };
    }

    it('auch wenn sie davor allein offen war und nun eine zweite daneben steht', async () => {
      const { api, ids, show, beside } = await main('Links', 'Rechts');
      await show(ids[0]);
      await beside('Rechts');
      await inWindow();
      await waitFor(() => expect(api.openDocWindow).toHaveBeenCalledWith(ids[0]));
      await settled();
      expect(shown()).toEqual([]);
      expect(screen.getByRole('button', { name: /Links/ })).toBeInTheDocument();
    });

    it('auch wenn sie zweimal hintereinander im Verlauf steht', async () => {
      const { api, ids, sendToMain, show } = await main('Eins', 'Zwei');
      await show(ids[1]);
      await show(ids[0]);
      sendToMain({ view: 'doc', id: ids[0], moved: true });
      await settled();
      await inWindow();
      await waitFor(() => expect(api.openDocWindow).toHaveBeenCalledWith(ids[0]));
      await waitFor(() => expect(shown()).toEqual([ids[1]]));
    });

    it('auch nicht die davor, die schon ihr eigenes Fenster hat', async () => {
      const { api, ids, show } = await main('Eins', 'Zwei');
      await show(ids[0]);
      await show(ids[1]);
      key('[');
      await waitFor(() => expect(shown()).toEqual([ids[0]]));
      await inWindow();
      await waitFor(() => expect(shown()).toEqual([]));
      key(']');
      await waitFor(() => expect(shown()).toEqual([ids[1]]));
      await inWindow();
      await waitFor(() => expect(api.openDocWindow).toHaveBeenLastCalledWith(ids[1]));
      await settled();
      expect(shown()).toEqual([]);
      expect(screen.getByRole('button', { name: /Zwei/ })).toBeInTheDocument();
    });

    it('auch wenn ein Notizfenster sie öffnet: als Hauptansicht und daneben', async () => {
      const { ids, show, beside, openedElsewhere } = await main('Links', 'Rechts');
      await show(ids[0]);
      await beside('Rechts');
      await openedElsewhere('eine-andere');
      await settled();
      expect(shown()).toEqual(ids);
      await openedElsewhere(ids[1]);
      await waitFor(() => expect(shown()).toEqual([ids[0]]));
      await openedElsewhere(ids[0]);
      await waitFor(() => expect(shown()).toEqual([]));
    });

    it('auch dann verwirft das Hauptfenster keine leere Notiz und verliert keinen Text', async () => {
      const { api, openedElsewhere } = desktop();
      render(<App api={api} now={() => NOW} />);
      await screen.findByText('Noch keine Dokumente.');
      fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
      await screen.findByTestId('editor');
      const [empty] = await api.listDocuments();
      await openedElsewhere(empty.id);
      await waitFor(() => expect(shown()).toEqual([]));
      await settled();
      expect((await api.listDocuments()).map((d) => d.id)).toEqual([empty.id]);

      fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
      await screen.findByTestId('editor');
      const id = shown()[0];
      fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Eben getippt' } });
      await openedElsewhere(id);
      await waitFor(() => expect(shown()).toEqual([]));
      expect((await api.getDocument(id)).title).toBe('Eben getippt');
    });

    it('was sich nicht speichern ließ, bleibt zum Kopieren', async () => {
      const { api, ids, show, openedElsewhere } = await main('Eins');
      await show(ids[0]);
      api.setTitle = () => Promise.reject(new Error('gesperrt'));
      fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Geht nicht' } });
      await openedElsewhere(ids[0]);
      await waitFor(() => expect(shown()).toEqual([]));
      await waitFor(() => expect(unsavedTexts().map((x) => x.title)).toEqual(['Geht nicht']));
    });

    it('aus der Liste der Themen kommt ihr Fenster nach vorn', async () => {
      const { api, open } = desktop();
      const m = await api.createTopic('Europe/Berlin', 'Garten');
      open.add(m.id);
      render(<App api={api} now={() => NOW} />);
      fireEvent.click(await screen.findByRole('button', { name: 'Themen' }));
      fireEvent.click((await screen.findAllByRole('button', { name: /Garten/ }))[0]);
      await waitFor(() => expect(api.focusDocWindow).toHaveBeenCalledWith(m.id));
      await settled();
      expect(shown()).toEqual([]);
    });
  });

  it('Browser-Vorschau: kein Menüpunkt für Fenster', async () => {
    const api = createMemoryApi(() => NOW);
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Notiz');
    render(<App api={api} now={() => NOW} />);
    fireEvent.click(await screen.findByRole('button', { name: /Notiz/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen für dieses Dokument' }));
    expect(screen.queryByRole('menuitem', { name: 'In neuem Fenster öffnen' })).toBeNull();
    void appMenu; // (Helfer wird hier nicht gebraucht)
  });
});

describe('DocWindow', () => {
  function setup() {
    const api: WeileApi = createMemoryApi(() => NOW);
    api.setWindowTitle = vi.fn(async () => {});
    api.showInMain = vi.fn(async () => {});
    let closing: (() => Promise<boolean>) | null = null;
    const onClose = vi.fn();
    const onCloseRequested = (h: () => Promise<boolean>) => {
      closing = h;
      return () => (closing = null);
    };
    return { api, onClose, onCloseRequested, close: () => closing!() };
  }

  it('Titel als Fenstertitel, „Im Hauptfenster öffnen“', async () => {
    const { api, onClose, onCloseRequested } = setup();
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Protokoll');
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={onClose} onCloseRequested={onCloseRequested} />);
    await waitFor(() => expect(api.setWindowTitle).toHaveBeenLastCalledWith('Protokoll – Weile'));
    fireEvent.change(await screen.findByLabelText('Titel'), { target: { value: 'Protokoll Vorstand' } });
    fireEvent.blur(screen.getByLabelText('Titel'));
    await waitFor(() => expect(api.setWindowTitle).toHaveBeenLastCalledWith('Protokoll Vorstand – Weile'));
    fireEvent.click(screen.getByRole('button', { name: 'Im Hauptfenster öffnen' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(api.showInMain).toHaveBeenCalledWith({ view: 'doc', id: m.id, moved: true });
  });

  it('der Fenstertitel folgt, wenn die Notiz woanders umbenannt wird', async () => {
    const { api, onClose } = setup();
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Protokoll');
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={onClose} />);
    await waitFor(() => expect(api.setWindowTitle).toHaveBeenLastCalledWith('Protokoll – Weile'));
    act(() => (api as ReturnType<typeof createMemoryApi>).testing.foreignTitle(m.id, 'Beschluss'));
    await waitFor(() => expect(api.setWindowTitle).toHaveBeenLastCalledWith('Beschluss – Weile'));
  });

  it('reicht den Ausgangsstand beim Speichern weiter', async () => {
    const { api, onClose } = setup();
    const m = await api.createDocument('Europe/Berlin', NOW);
    const { heads } = await api.getDocument(m.id);
    const save = vi.spyOn(api, 'saveDocument');
    const setTitle = vi.spyOn(api, 'setTitle');
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={onClose} />);
    await screen.findByTestId('editor');
    const base = { meta: heads.meta, edited: [], removed: [], structure: null };
    const title = { before: '', heads: heads.meta };
    await act(async () => {
      await editorApi.current!.saveDocument(m.id, [], base);
      await editorApi.current!.setTitle(m.id, 'Neu', title);
    });
    expect(save).toHaveBeenCalledWith(m.id, [], base);
    expect(setTitle).toHaveBeenCalledWith(m.id, 'Neu', title);
  });

  it('„Im Hauptfenster öffnen“ verwirft auch eine leere Notiz nicht', async () => {
    const { api, onClose, onCloseRequested, close } = setup();
    const empty = await api.createDocument('Europe/Berlin', NOW);
    render(<DocWindow api={api} id={empty.id} onClose={onClose} onCloseRequested={onCloseRequested} />);
    await screen.findByTestId('editor');
    fireEvent.click(screen.getByRole('button', { name: 'Im Hauptfenster öffnen' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    await close(); // das Fenster schließt sich danach
    expect((await api.listDocuments()).map((d) => d.id)).toEqual([empty.id]);
  });

  it('Schließen ohne Eingabe verwirft die leere Notiz; mit Inhalt bleibt sie', async () => {
    const { api, onClose, onCloseRequested, close } = setup();
    const empty = await api.createDocument('Europe/Berlin', NOW);
    const { unmount } = render(<DocWindow api={api} id={empty.id} onClose={onClose} onCloseRequested={onCloseRequested} />);
    await screen.findByTestId('editor');
    await close();
    expect(await api.listDocuments()).toHaveLength(0);
    unmount();

    const full = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(full.id, 'Bleibt');
    render(<DocWindow api={api} id={full.id} onClose={onClose} onCloseRequested={onCloseRequested} />);
    await screen.findByTestId('editor');
    await close();
    expect((await api.listDocuments()).map((d) => d.title)).toEqual(['Bleibt']);
  });
});

describe('Beenden mit offenem Notizfenster', () => {
  async function shown() {
    const api = createMemoryApi(() => NOW);
    const m = await api.createDocument('Europe/Berlin', NOW);
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={vi.fn()} />);
    await screen.findByTestId('editor');
    return { api, id: m.id };
  }

  it('speichert Getipptes und antwortet erst danach', async () => {
    const { api, id } = await shown();
    const order: string[] = [];
    const setTitle = api.setTitle;
    api.setTitle = async (...args) => {
      const r = await setTitle(...args);
      order.push('gespeichert');
      return r;
    };
    api.quitReady = async (unsaved) => void order.push(`fertig:${unsaved}`);
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Eben getippt' } });
    act(() => api.emit('quit-requested'));
    await waitFor(() => expect(order).toEqual(['gespeichert', 'fertig:false']));
    expect((await api.getDocument(id)).title).toBe('Eben getippt');
  });

  it('meldet, wenn Text ungespeichert blieb', async () => {
    const { api } = await shown();
    api.setTitle = () => Promise.reject(new Error('gesperrt'));
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Geht nicht' } });
    act(() => api.emit('quit-requested'));
    await waitFor(() => expect(api.calls).toEqual(['quitReady:unsaved']));
  });

  it('Strg/⌘+Q beendet auch von hier, Strg+Alt+Q (@ auf manchen Tastaturen) nicht', async () => {
    const { api } = await shown();
    fireEvent.keyDown(window, { key: 'q', ctrlKey: true, altKey: true });
    fireEvent.keyDown(window, { key: 'q', ctrlKey: true });
    fireEvent.keyDown(window, { key: 'q', metaKey: true });
    await waitFor(() => expect(api.calls).toEqual(['requestQuit', 'requestQuit']));
  });
});

describe('Symbol und Rechtsklick', () => {
  it('Symbol im Notizkopf öffnet das Fenster', async () => {
    const { api } = desktop();
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Mit Symbol');
    render(<App api={api} now={() => NOW} />);
    fireEvent.click(await screen.findByRole('button', { name: /Mit Symbol/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'In neuem Fenster öffnen' }));
    await waitFor(() => expect(api.openDocWindow).toHaveBeenCalledWith(m.id));
    await waitFor(() => expect(screen.queryByTestId('editor')).toBeNull());
  });

  it('Rechtsklick auf einen Timeline-Eintrag: Menü; Fenster öffnet, Timeline bleibt', async () => {
    const { api } = desktop();
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Rechtsklick');
    render(<App api={api} now={() => NOW} />);
    const entry = await screen.findByRole('button', { name: /Rechtsklick/ });
    fireEvent.contextMenu(entry, { clientX: 50, clientY: 60 });
    const menu = screen.getByRole('menu', { name: 'Kontextmenü' });
    expect(screen.getAllByRole('menuitem').map((i) => i.textContent)).toEqual(['Öffnen', 'In neuem Fenster öffnen']);
    expect(screen.getByRole('menuitem', { name: 'Öffnen' })).toHaveFocus();
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    fireEvent.keyDown(screen.getByRole('menuitem', { name: 'In neuem Fenster öffnen' }), { key: 'Enter' });
    fireEvent.click(screen.getByRole('menuitem', { name: 'In neuem Fenster öffnen' }));
    await waitFor(() => expect(api.openDocWindow).toHaveBeenCalledWith(m.id));
    expect(screen.queryByRole('menu', { name: 'Kontextmenü' })).toBeNull();
    expect(screen.getByRole('button', { name: /Rechtsklick/ })).toBeInTheDocument(); // Timeline bleibt
  });

  it('Rechtsklick-Menü schließt mit Esc und Klick daneben; im Browser kein eigenes Menü', async () => {
    const { api } = desktop();
    const m = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(m.id, 'Schließen');
    const { unmount } = render(<App api={api} now={() => NOW} />);
    const entry = await screen.findByRole('button', { name: /Schließen/ });
    fireEvent.contextMenu(entry);
    fireEvent.keyDown(screen.getByRole('menu', { name: 'Kontextmenü' }), { key: 'Escape' });
    expect(screen.queryByRole('menu', { name: 'Kontextmenü' })).toBeNull();
    fireEvent.contextMenu(entry);
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('menu', { name: 'Kontextmenü' })).toBeNull();
    unmount();

    const browser = createMemoryApi(() => NOW);
    const b = await browser.createDocument('Europe/Berlin', NOW);
    await browser.setTitle(b.id, 'Vorschau');
    render(<App api={browser} now={() => NOW} />);
    fireEvent.contextMenu(await screen.findByRole('button', { name: /Vorschau/ }));
    expect(screen.queryByRole('menu', { name: 'Kontextmenü' })).toBeNull();
  });
});
