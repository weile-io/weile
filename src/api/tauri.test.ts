import rust from '../../src-tauri/src/lib.rs?raw';

const calls: { cmd: string; done: () => void; fail: () => void }[] = [];
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (s: string) => s,
  invoke: (cmd: string) =>
    new Promise<string>((ok, err) => {
      calls.push({ cmd, done: () => ok(cmd), fail: () => err(new Error(cmd)) });
    }),
}));
vi.mock('@tauri-apps/api/event', () => ({ emit: vi.fn(), listen: vi.fn(() => Promise.resolve(() => {})) }));

const { ORDERED_COMMANDS, tauriApi } = await import('./tauri');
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
