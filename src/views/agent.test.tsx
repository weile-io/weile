import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { AgentStatus } from '../api/types';
import { App } from '../App';
import { claudeCodeCommand, claudeDesktopConfig } from './SettingsView';
import { argsText } from '../components/AgentLog';
import { completePerson } from '../lib/people';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const TOKEN = 'a'.repeat(64);
const DESKTOP = { name: 'weile', program: '/usr/bin/weile', found: true, added: false };

function agentApi(initial: Partial<AgentStatus> = {}) {
  const api = createMemoryApi(() => BASE);
  let status: AgentStatus = {
    enabled: false,
    running: false,
    allowWrite: false,
    allowPeople: false,
    allowEdit: false,
    peopleDetails: false,
    allowTrash: false,
    allowPeopleEdit: false,
    allowFilesRead: false,
    allowFiles: false,
    importDir: null,
    port: 47321,
    defaultPort: 47321,
    url: null,
    token: null,
    claudeDesktop: DESKTOP,
    error: null,
    ...initial,
  };
  const on = (s: Partial<AgentStatus>) => {
    status = { ...status, ...s };
    return status;
  };
  api.agentStatus = async () => status;
  api.setAgentAccess = vi.fn(async (enabled: boolean) =>
    on(enabled ? { enabled, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN } : { enabled, running: false, url: null }),
  );
  api.setAgentAllowWrite = vi.fn(async (allowWrite: boolean) => on({ allowWrite }));
  api.setAgentAllowPeople = vi.fn(async (allowPeople: boolean) => on({ allowPeople }));
  api.setAgentAllowEdit = vi.fn(async (allowEdit: boolean) => on({ allowEdit }));
  api.setAgentPeopleDetails = vi.fn(async (peopleDetails: boolean) => on({ peopleDetails }));
  api.addToClaudeDesktop = vi.fn(async () => on({ claudeDesktop: { ...DESKTOP, added: true } }));
  api.renewAgentToken = vi.fn(async () => on({ token: 'b'.repeat(64) }));
  const keys = { trash: 'allowTrash', peopleEdit: 'allowPeopleEdit', filesRead: 'allowFilesRead', files: 'allowFiles' } as const;
  api.setAgentPermission = vi.fn(async (name: keyof typeof keys, allowed: boolean) => on({ [keys[name]]: allowed }));
  api.chooseAgentImportDir = vi.fn(async () => on({ importDir: '/home/x/Für Agenten' }));
  api.clearAgentImportDir = vi.fn(async () => on({ importDir: null }));
  return api;
}

function openSettings() {
  fireEvent.keyDown(window, { key: ',', ctrlKey: true });
}

describe('Zugang für KI-Agenten', () => {
  it('ist in der Browser-Vorschau nicht sichtbar', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    openSettings();
    await screen.findByRole('main', { name: 'Einstellungen' });
    expect(screen.queryByRole('region', { name: 'Zugang für KI-Agenten' })).toBeNull();
    await expect(api.setAgentAccess(true)).rejects.toThrow(/Desktop-App/);
  });

  it('einschalten zeigt Adresse, verdecktes Token und den Befehl für Claude Code', async () => {
    const api = agentApi();
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const box = await screen.findByRole('checkbox', { name: /KI-Agenten dürfen/ });
    expect(box).not.toBeChecked();
    expect(screen.queryByText('http://127.0.0.1:47321/mcp')).toBeNull();

    fireEvent.click(box);
    await waitFor(() => expect(box).toBeChecked());
    expect(api.setAgentAccess).toHaveBeenCalledWith(true);
    expect(screen.getByText('http://127.0.0.1:47321/mcp')).toBeInTheDocument();
    expect(screen.queryByText(TOKEN)).toBeNull();
    const field = screen.getByLabelText(/Für Claude Code/) as HTMLInputElement;
    expect(field.value).not.toContain(TOKEN);

    fireEvent.click(screen.getByRole('button', { name: 'Anzeigen' }));
    expect(screen.getByText(TOKEN)).toBeInTheDocument();
    expect(field.value).toBe(claudeCodeCommand('http://127.0.0.1:47321/mcp', TOKEN));

    fireEvent.click(screen.getByRole('button', { name: 'Neu erzeugen' }));
    expect(await screen.findByText('b'.repeat(64))).toBeInTheDocument();
  });

  it('Konfiguration für Claude Desktop startet Weile als Brücke, auch mit Sonderzeichen im Pfad', () => {
    const p = 'C:\\Program Files\\Weile für mich\\weile.exe';
    expect(JSON.parse(claudeDesktopConfig('weile', p))).toEqual({
      mcpServers: { weile: { command: p, args: ['--mcp-stdio'] } },
    });
  });

  it('zeigt und kopiert die Konfiguration für Claude Desktop, ohne Token', async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    try {
      const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
      render(<App api={api} now={() => BASE} />);
      openSettings();
      const field = (await screen.findByLabelText(/Für Claude Desktop/)) as HTMLTextAreaElement;
      fireEvent.click(screen.getByRole('button', { name: 'Anzeigen' }));
      expect(field.value).toBe(claudeDesktopConfig('weile', '/usr/bin/weile'));
      expect(field.value).not.toContain(TOKEN);
      const copy = screen.getByRole('button', { name: 'Konfiguration für Claude Desktop kopieren' });
      fireEvent.click(copy);
      await waitFor(() => expect(copy).toHaveTextContent('Kopiert'));
      expect(writeText).toHaveBeenCalledWith(field.value);
      // Der Knopf für Claude Code bleibt, wie er war.
      expect(screen.getByRole('button', { name: 'Kopieren' })).toBeInTheDocument();
    } finally {
      Reflect.deleteProperty(navigator, 'clipboard');
    }
  });

  it('trägt Weile auf Knopfdruck in Claude Desktop ein', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    fireEvent.click(await screen.findByRole('button', { name: 'In Claude Desktop eintragen' }));
    expect(await screen.findByText(/Weile ist in Claude Desktop eingetragen/)).toBeInTheDocument();
    expect(api.addToClaudeDesktop).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('button', { name: 'In Claude Desktop eintragen' })).toBeNull();
  });

  it('zeigt den Grund, wenn das Eintragen scheitert, und lässt den Knopf stehen', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    api.addToClaudeDesktop = vi.fn(async () => Promise.reject(new Error('Datei enthält einen Fehler')));
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const button = await screen.findByRole('button', { name: 'In Claude Desktop eintragen' });
    fireEvent.click(button);
    expect(await screen.findByText(/Datei enthält einen Fehler/)).toBeInTheDocument();
    expect(button).toBeInTheDocument();
  });

  it('bietet ohne gefundenes Claude Desktop nur das Eintragen von Hand an', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN, claudeDesktop: { ...DESKTOP, found: false } });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const field = await screen.findByLabelText(/Für Claude Desktop/);
    expect(field.closest('details')).toHaveAttribute('open');
    expect(screen.queryByRole('button', { name: 'In Claude Desktop eintragen' })).toBeNull();
  });

  it('rät zum Verschieben, wenn Weile unter macOS keinen festen Pfad hat', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN, claudeDesktop: { ...DESKTOP, program: null } });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    expect(await screen.findByText(/in den Ordner „Programme“ verschieben/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/Für Claude Desktop/)).toBeNull();
  });

  it('zeigt ohne Zugang nichts für Claude Desktop', async () => {
    for (const program of ['/usr/bin/weile', null]) {
      const { unmount } = render(<App api={agentApi({ claudeDesktop: { ...DESKTOP, program } })} now={() => BASE} />);
      openSettings();
      await screen.findByRole('checkbox', { name: /KI-Agenten dürfen/ });
      expect(screen.queryByText(/Claude Desktop/)).toBeNull();
      unmount();
    }
  });

  it('Anlegen von Notizen, Anlegen von Personen und Ändern sind getrennt zu erlauben', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const write = await screen.findByRole('checkbox', { name: 'Neue Notizen und Themen anlegen erlauben' });
    const people = screen.getByRole('checkbox', { name: 'Neue Personen anlegen erlauben' });
    const edit = screen.getByRole('checkbox', { name: /Bestehende Notizen und Themen ändern/ });
    for (const box of [write, people, edit]) expect(box).not.toBeChecked();
    expect(screen.queryByText(/Agenten löschen nichts endgültig/)).toBeNull();

    fireEvent.click(edit);
    await waitFor(() => expect(edit).toBeChecked());
    expect(api.setAgentAllowEdit).toHaveBeenCalledWith(true);
    expect(screen.getByText(/Ein Dokument oder eine Person, die in Weile offen ist, ändern sie nicht/)).toBeInTheDocument();
    expect(screen.getByText(/Ein Agent folgt auch Anweisungen/)).toBeInTheDocument();
    expect(write).not.toBeChecked();
    expect(people).not.toBeChecked();

    fireEvent.click(write);
    await waitFor(() => expect(write).toBeChecked());
    expect(api.setAgentAllowWrite).toHaveBeenCalledWith(true);
    expect(api.setAgentAllowPeople).not.toHaveBeenCalled();
    fireEvent.click(people);
    await waitFor(() => expect(people).toBeChecked());
    expect(api.setAgentAllowPeople).toHaveBeenCalledWith(true);
  });

  it('Papierkorb, Personen ändern, Anhänge lesen und Dateien anhängen sind eigene Schalter, standardmäßig aus', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const trash = await screen.findByRole('checkbox', { name: 'Notizen und Themen in den Papierkorb legen erlauben' });
    const people = screen.getByRole('checkbox', { name: 'Bestehende Personen ändern erlauben' });
    const read = screen.getByRole('checkbox', { name: /Anhänge lesen lassen/ });
    const files = screen.getByRole('checkbox', { name: 'Dateien an Notizen und Themen anhängen erlauben' });
    for (const box of [trash, people, read, files]) expect(box).not.toBeChecked();
    expect(screen.queryByText(/Ordner für größere Dateien/)).toBeNull();

    for (const [box, name] of [
      [trash, 'trash'],
      [people, 'peopleEdit'],
      [read, 'filesRead'],
    ] as const) {
      fireEvent.click(box);
      await waitFor(() => expect(box).toBeChecked());
      expect(api.setAgentPermission).toHaveBeenLastCalledWith(name, true);
    }
    expect(files).not.toBeChecked();

    // Dateien anhängen: Ordner für größere Dateien wählen und wieder entfernen.
    fireEvent.click(files);
    await waitFor(() => expect(files).toBeChecked());
    expect(api.setAgentPermission).toHaveBeenLastCalledWith('files', true);
    expect(screen.getByText(/Ordner für größere Dateien/)).toHaveTextContent('keiner');
    expect(screen.getByText(/nie von anderswo auf dem Rechner/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Ordner wählen …' }));
    expect(await screen.findByText('/home/x/Für Agenten')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Keinen Ordner' }));
    await waitFor(() => expect(screen.queryByText('/home/x/Für Agenten')).toBeNull());
    expect(api.clearAgentImportDir).toHaveBeenCalled();
  });

  it('Kontaktdaten von Personen sind getrennt freizugeben und standardmäßig aus', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const details = await screen.findByRole('checkbox', { name: /Kontaktdaten von Personen/ });
    expect(details).not.toBeChecked();
    fireEvent.click(details);
    await waitFor(() => expect(details).toBeChecked());
    expect(api.setAgentPeopleDetails).toHaveBeenCalledWith(true);
    expect(api.setAgentAllowWrite).not.toHaveBeenCalled();
  });

  it('zeigt Fehler, z. B. belegten Port', async () => {
    const api = agentApi({ enabled: true, running: false, error: 'Port 47321 ist schon belegt (anderes Programm?).' });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    expect(await screen.findByText(/Port 47321 ist schon belegt/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/Für Claude Code/)).toBeNull();
  });

  it('Personenliste lädt neu, wenn ein Agent eine Person anlegt', async () => {
    const api = agentApi();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Personen' }));
    await screen.findByText(/Noch keine Personen/);
    await api.createPerson(completePerson({ firstName: "Sepp", lastName: "Huber" }));
    act(() => api.emit('documents-changed'));
    expect(await screen.findByText('Sepp Huber')).toBeInTheDocument();
  });

  it('Timeline lädt neu, wenn ein Agent ein Dokument anlegt', async () => {
    const api = agentApi();
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    const m = await api.createDocument('Europe/Berlin', BASE - 3_600_000);
    await api.setTitle(m.id, 'Vom Agenten');
    act(() => api.emit('documents-changed'));
    expect(await screen.findByText('Vom Agenten')).toBeInTheDocument();
  });
});

describe('Zugriffsprotokoll der KI-Agenten', () => {
  const ref = (id: string, kind: 'note' | 'topic' | 'person', label: string, extra = {}) => ({
    id,
    kind,
    label,
    anchorAt: kind === 'person' ? null : BASE,
    deleted: false,
    private: false,
    ...extra,
  });

  it('zeigt Aufrufe live mit Angaben und erhaltenen Dokumenten; Klick öffnet sie', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    const m = await api.createDocument('Europe/Berlin', BASE - 3_600_000);
    await api.setTitle(m.id, 'Wattturnier Planung');
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const log = await screen.findByRole('region', { name: 'Zugriffsprotokoll' });
    expect(await within(log).findByText('Noch keine Zugriffe.')).toBeInTheDocument();

    act(() =>
      api.recordAgentCall({
        at: BASE,
        tool: 'search_notes',
        args: '{"query":"watt","limit":null}',
        ok: true,
        refs: [
          ref(m.id, 'note', 'Wattturnier Planung'),
          ref('t1', 'topic', ''),
          ref('p1', 'person', 'Anna Berger'),
          ref('x1', 'note', 'Tagebuch', { private: true }),
          ref('d1', 'note', 'Alt', { deleted: true }),
        ],
      }),
    );
    act(() => api.recordAgentCall({ at: BASE + 1000, tool: 'create_note', args: '{"text":"x"}', ok: false, refs: [] }));
    const items = await within(log).findAllByRole('listitem');
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent('Notiz angelegt');
    expect(items[0]).toHaveTextContent('abgelehnt oder fehlgeschlagen');
    expect(items[1]).toHaveTextContent('Notizen durchsucht');
    expect(items[1]).toHaveTextContent('query: „watt“');
    expect(items[1]).not.toHaveTextContent('limit');
    expect(items[1]).toHaveTextContent('Erhalten (5):');
    expect(within(items[1]).getByRole('button', { name: 'Thema ohne Namen (Thema)' })).toBeInTheDocument();
    expect(within(items[1]).getByRole('button', { name: 'Anna Berger (Person)' })).toBeInTheDocument();
    expect(within(items[1]).getByRole('button', { name: 'Tagebuch (privat, nur die ID)' })).toBeInTheDocument();
    // Gelöschtes lässt sich nicht öffnen.
    expect(within(items[1]).queryByRole('button', { name: /Alt/ })).toBeNull();
    expect(items[1]).toHaveTextContent('Alt (im Papierkorb)');

    fireEvent.click(within(items[1]).getByRole('button', { name: 'Wattturnier Planung' }));
    expect(await screen.findByDisplayValue('Wattturnier Planung')).toBeInTheDocument();
  });

  it('lässt sich nach Rückfrage leeren', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    api.recordAgentCall({ at: BASE, tool: 'list_tags', args: '{}', ok: true, refs: [] });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const log = await screen.findByRole('region', { name: 'Zugriffsprotokoll' });
    expect(await within(log).findByText('Tags aufgelistet')).toBeInTheDocument();
    fireEvent.click(within(log).getByRole('button', { name: 'Protokoll leeren' }));
    fireEvent.click(within(log).getByRole('button', { name: 'Abbrechen' }));
    expect(within(log).getByText('Tags aufgelistet')).toBeInTheDocument();
    fireEvent.click(within(log).getByRole('button', { name: 'Protokoll leeren' }));
    fireEvent.click(within(log).getByRole('button', { name: 'Ja, Protokoll leeren' }));
    expect(await within(log).findByText('Noch keine Zugriffe.')).toBeInTheDocument();
    expect(await api.agentLog(10)).toEqual([]);
  });

  it('kürzt Angaben und lässt leere weg', () => {
    expect(argsText('{"query":"a","limit":null,"tag":""}')).toBe('query: „a“');
    expect(argsText('{"phase":"waiting","limit":5}')).toBe('phase: „waiting“ · limit: 5');
    expect(argsText(JSON.stringify({ text: 'x'.repeat(80) }))).toBe(`text: „${'x'.repeat(60)}…“`);
    expect(argsText('{}')).toBe('');
    expect(argsText('kein json…')).toBe('kein json…');
  });
});

describe('Änderungen durch KI-Agenten', () => {
  it('ein offenes Dokument ist angemeldet, bis es zu ist und fertig gespeichert hat', async () => {
    const api = agentApi();
    const m = await api.createDocument('Europe/Berlin', BASE - 3_600_000);
    await api.setTitle(m.id, 'Planung');
    const order: string[] = [];
    const opened = api.documentOpened.bind(api);
    const load = api.getDocument.bind(api);
    api.documentOpened = async (id) => {
      order.push(`opened:${id === m.id}`);
      return opened(id);
    };
    api.getDocument = async (id) => {
      if (id === m.id) order.push('load');
      return load(id);
    };
    // Das Speichern des Titels beim Schließen bleibt hängen, bis wir es freigeben.
    let release: () => void = () => {};
    const setTitle = api.setTitle.bind(api);
    api.setTitle = (id, title) =>
      new Promise((resolve, reject) => {
        release = () => void setTitle(id, title).then(resolve, reject);
      });

    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Planung/ }));
    const title = await screen.findByDisplayValue('Planung');
    expect(order.slice(0, 2)).toEqual(['opened:true', 'load']);
    expect(api.openDocuments.get(m.id)).toBe(1);

    fireEvent.change(title, { target: { value: 'Planung neu' } });
    fireEvent.click(screen.getByRole('button', { name: 'Schließen' }));
    await screen.findByRole('button', { name: /Planung/ }); // wieder in der Timeline
    await new Promise((r) => setTimeout(r, 20));
    expect(api.openDocuments.get(m.id)).toBe(1); // Titel noch nicht gespeichert
    release();
    await waitFor(() => expect(api.openDocuments.has(m.id)).toBe(false));
    expect((await load(m.id)).title).toBe('Planung neu');
  });

  it('markiert Dokumente, die ein Agent angelegt oder geändert hat', async () => {
    const api = agentApi();
    const m = await api.createDocument('Europe/Berlin', BASE - 3_600_000);
    await api.setTitle(m.id, 'Vom Agenten');
    const load = api.getDocument.bind(api);
    api.getDocument = async (id) => ({ ...(await load(id)), agentCreated: true, agentChangedAt: BASE + 2 * 3_600_000 });
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Vom Agenten/ }));
    await screen.findByDisplayValue('Vom Agenten');
    const mark = screen.getByText('KI').parentElement!;
    expect(mark).toHaveAttribute('title', expect.stringMatching(/^Von einem KI-Agenten angelegt\. Zuletzt von einem KI-Agenten geändert: /));
    expect(mark).toHaveTextContent(/Von einem KI-Agenten angelegt\./);
  });
});

describe('Offene Personen sind für Agenten gesperrt', () => {
  it('die Personenseite meldet die Person an und nach dem letzten Speichern ab', async () => {
    const api = createMemoryApi(() => BASE);
    const anna = await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger' }));
    const opened = vi.spyOn(api, 'documentOpened');
    const closed = vi.spyOn(api, 'documentClosed');
    const update = vi.spyOn(api, 'updatePerson');
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Personen' }));
    fireEvent.click(await screen.findByText('Anna Berger'));
    const first = await screen.findByDisplayValue('Anna');
    expect(opened).toHaveBeenCalledWith(anna.id);
    expect(closed).not.toHaveBeenCalled();
    // Eine Eingabe, dann weg: erst speichern, dann abmelden.
    fireEvent.change(first, { target: { value: 'Annemarie' } });
    fireEvent.click(screen.getByRole('button', { name: 'Timeline' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(anna.id));
    expect(update).toHaveBeenCalled();
    expect(update.mock.invocationCallOrder[0]).toBeLessThan(closed.mock.invocationCallOrder[0]);
    expect((await api.getPerson(anna.id)).firstName).toBe('Annemarie');
  });
});
