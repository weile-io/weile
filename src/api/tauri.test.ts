import { emptyPerson } from '../lib/people';
import rust from '../../src-tauri/src/lib.rs?raw';

const calls: { cmd: string; args: unknown; headers: Record<string, string>; done: () => void; fail: (e?: unknown) => void }[] = [];
// Antwort auf `library_generation`; `null`: Die Bibliothek ist noch nicht offen.
let library: number | null = null;
let asked = 0;
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (s: string) => s,
  invoke: (cmd: string, args: unknown, options?: { headers: Record<string, string> }) => {
    if (cmd === 'library_generation') {
      asked++;
      return library === null ? Promise.reject(new Error('state not managed')) : Promise.resolve(library);
    }
    return new Promise<string>((ok, err) => {
      calls.push({ cmd, args, headers: options!.headers, done: () => ok(cmd), fail: (e = new Error(cmd)) => err(e) });
    });
  },
}));
vi.mock('@tauri-apps/api/event', () => ({ emit: vi.fn(), listen: vi.fn(() => Promise.resolve(() => {})) }));

const { ApiError, ORDERED_COMMANDS, tauriApi } = await import('./tauri');
const tick = () => new Promise((r) => setTimeout(r, 0));

describe('Tauri-Commands im Thread-Pool', () => {
  it('die Liste entspricht genau den `#[tauri::command(async)]` ohne `async fn` in lib.rs', () => {
    const names = [...rust.matchAll(/#\[tauri::command\(async\)\]\s*\n\s*(?:pub\s+)?fn (\w+)/g)].map((m) => m[1]);
    expect(names.length).toBeGreaterThan(40);
    expect(new Set(names)).toEqual(ORDERED_COMMANDS);
  });

  it('Datenbank-Commands laufen nacheinander in Aufrufreihenfolge', async () => {
    calls.length = 0;
    const first = tauriApi.saveDocument('a', []);
    const second = tauriApi.saveDocument('a', []);
    await tick();
    // Das zweite Speichern startet erst, wenn das erste fertig ist.
    expect(calls.map((c) => c.cmd)).toEqual(['save_document']);
    calls[0].done();
    await first;
    await tick();
    expect(calls.map((c) => c.cmd)).toEqual(['save_document', 'save_document']);
    calls[1].done();
    await second;
  });

  it('ein Fehler hält die Warteschlange nicht an', async () => {
    calls.length = 0;
    const failing = tauriApi.getDocument('x');
    const next = tauriApi.getDocument('y');
    await tick();
    expect(calls).toHaveLength(1);
    calls[0].fail();
    await expect(failing).rejects.toThrow('get_document');
    await tick();
    expect(calls).toHaveLength(2);
    calls[1].done();
    await next;
  });
});

describe('Laden für den Editor', () => {
  it('sagt dem Backend, ob ein Editor den Stand zeigt', async () => {
    for (const [opts, forEditor] of [[undefined, false], [{ forEditor: true }, true]] as const) {
      calls.length = 0;
      const p = tauriApi.getDocument('x', opts);
      await tick();
      calls[0].done();
      await p;
      expect(calls[0].args).toEqual({ id: 'x', forEditor });
    }
  });
});

describe('Welche Bibliothek das Fenster zeigt', () => {
  const run = async (start: () => Promise<unknown>) => {
    calls.length = 0;
    const p = start();
    await tick();
    calls[0].done();
    await p;
    return calls[0].headers;
  };

  it('geht mit jedem Befehl mit und ändert sich bis zum Neuladen nicht', async () => {
    // Beim Start ist die Bibliothek womöglich noch nicht offen: ohne, und beim nächsten Mal wieder fragen.
    library = null;
    expect((await run(() => tauriApi.language()))['x-library']).toBeUndefined();
    library = 7;
    const before = asked;
    expect((await run(() => tauriApi.createDocument('Europe/Berlin')))['x-library']).toBe('7');
    library = 8;
    expect((await run(() => tauriApi.saveDocument('a', [])))['x-library']).toBe('7');
    expect(asked).toBe(before + 1);
    expect(await tauriApi.libraryGeneration()).toBe(7);
  });

  it('auch mit eigenen Kopfzeilen (Anhänge)', async () => {
    const file = { name: 'ä.txt', type: 'text/plain', arrayBuffer: () => Promise.resolve(new ArrayBuffer(1)) };
    const headers = await run(() => tauriApi.addAttachment(file as unknown as File));
    expect(headers['x-library']).toBe('7');
    expect(headers['x-name']).toBe('%C3%A4.txt');
  });

  it('Fehler mit Art behalten sie und zeigen ihren Text', async () => {
    calls.length = 0;
    const saving = tauriApi.saveDocument('a', []);
    const caught = saving.catch((e: unknown) => e);
    await tick();
    calls[0].fail({ kind: 'library_replaced', message: 'Bitte neu laden.', stillPaired: null });
    const e = await caught;
    expect(e).toBeInstanceOf(ApiError);
    expect((e as InstanceType<typeof ApiError>).kind).toBe('library_replaced');
    expect(String(e)).toBe('Bitte neu laden.');
  });
});

describe('Kopfzeilen', () => {
  it('überstehen auch den Ersatzweg von Tauri, der sie als JSON schickt', async () => {
    calls.length = 0;
    const p = tauriApi.saveDocument('a', []);
    await tick();
    expect(JSON.parse(JSON.stringify(calls[0].headers))['x-library']).toBe('7');
    calls[0].done();
    await p;
  });
});

describe('Ausgangsstand', () => {
  it('geht unverändert mit und fehlt sonst', async () => {
    const args = async (start: () => Promise<unknown>) => {
      calls.length = 0;
      const p = start();
      await tick();
      calls[0].done();
      await p;
      return calls[0].args;
    };
    const base = { meta: 'm', edited: [], removed: [], structure: null };
    expect(await args(() => tauriApi.saveDocument('a', [], base))).toEqual({ id: 'a', blocks: [], base });
    expect(await args(() => tauriApi.saveDocument('a', []))).toEqual({ id: 'a', blocks: [], base: null });
    const title = { before: 'x', heads: 'm' };
    expect(await args(() => tauriApi.setTitle('a', 't', title))).toEqual({ id: 'a', title: 't', base: title });
    const person = { before: emptyPerson(), heads: 'm' };
    expect(await args(() => tauriApi.updatePerson('p', emptyPerson(), person))).toEqual({ id: 'p', data: emptyPerson(), base: person });
  });
});
