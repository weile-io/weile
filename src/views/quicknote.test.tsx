import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { QuickNoteStatus } from '../api/types';
import { App } from '../App';
import { acceleratorFromEvent, acceleratorLabel } from '../lib/keys';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { autoFocus?: boolean }) => <div data-testid="editor" data-autofocus={String(!!props.autoFocus)} />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const ev = (code: string, mods: Partial<Record<'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey', boolean>> = {}) => ({
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  code,
  ...mods,
});

describe('Kürzel-Hilfen', () => {
  it('acceleratorLabel', () => {
    expect(acceleratorLabel('CommandOrControl+Alt+N', false)).toBe('Strg+Alt+N');
    expect(acceleratorLabel('CommandOrControl+Alt+N', true)).toBe('⌘⌥N');
    expect(acceleratorLabel('Control+Shift+Digit1', false)).toBe('Strg+Umschalt+1');
    expect(acceleratorLabel('Control+Option+KeyJ', true)).toBe('⌃⌥J');
    expect(acceleratorLabel('Super+Space', false)).toBe('Super+Space');
    expect(acceleratorLabel('Cmd+F5', true)).toBe('⌘F5');
  });

  it('acceleratorFromEvent verlangt Strg, Alt oder ⌘ und eine echte Taste', () => {
    expect(acceleratorFromEvent(ev('KeyJ', { ctrlKey: true, altKey: true }))).toBe('Control+Alt+KeyJ');
    expect(acceleratorFromEvent(ev('Digit1', { metaKey: true, shiftKey: true }))).toBe('Super+Shift+Digit1');
    expect(acceleratorFromEvent(ev('KeyJ'))).toBeNull();
    expect(acceleratorFromEvent(ev('KeyJ', { shiftKey: true }))).toBeNull();
    expect(acceleratorFromEvent(ev('AltLeft', { altKey: true }))).toBeNull();
    expect(acceleratorFromEvent(ev('', { ctrlKey: true }))).toBeNull();
  });
});

describe('Schnellnotiz', () => {
  it('legt ein Dokument zum Zeitpunkt des Tastendrucks an und öffnet es mit Cursor im Editor', async () => {
    const api = createMemoryApi(() => BASE + 5000);
    render(<App api={api} now={() => BASE + 5000} />);
    await screen.findByText('Noch keine Dokumente.');
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true }); // offene Palette wird geschlossen
    act(() => api.triggerQuickNote(BASE));
    expect(await screen.findByRole('complementary', { name: 'Kontext' })).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(await screen.findByTestId('editor')).toHaveAttribute('data-autofocus', 'true');
    const [doc] = await api.listDocuments();
    expect(doc.anchorAt).toBe(BASE);
  });

  it('Browser-Vorschau: Hinweis statt Einstellung', async () => {
    const api = createMemoryApi(() => BASE);
    await expect(api.setQuickNoteShortcut('Control+J')).rejects.toThrow(/Desktop-App/);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByText(/Nur in der Desktop-App verfügbar\.$/)).toBeInTheDocument();
  });

  it('Desktop: zeigt Status, zeichnet neue Kombination auf, meldet Fehler und Hinweise', async () => {
    const api = createMemoryApi(() => BASE);
    let status: QuickNoteStatus = { shortcut: 'CommandOrControl+Alt+N', active: true, error: null, note: 'Wayland-Hinweis' };
    api.quickNoteStatus = async () => status;
    const set = vi.fn(async (s: string) => {
      status = s.includes('KeyX')
        ? { ...status, error: `„${s}“ ist nicht verfügbar: belegt` }
        : { shortcut: s, active: true, error: null, note: null };
      return status;
    });
    api.setQuickNoteShortcut = set;
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByText('aktiv')).toBeInTheDocument();
    expect(screen.getByText('Wayland-Hinweis')).toBeInTheDocument();
    expect(screen.getByText(/Strg\+Alt\+N|⌘⌥N/)).toBeInTheDocument();

    // Esc bricht nur die Aufnahme ab, verlässt die Einstellungen nicht; Fokusverlust ebenso.
    fireEvent.click(screen.getByRole('button', { name: 'Ändern …' }));
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Neue Tastenkombination drücken' }), { key: 'Escape', code: 'Escape' });
    expect(screen.getByRole('main', { name: 'Einstellungen' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Ändern …' }));
    fireEvent.blur(screen.getByRole('textbox', { name: 'Neue Tastenkombination drücken' }));
    expect(screen.queryByRole('textbox', { name: 'Neue Tastenkombination drücken' })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Ändern …' }));
    const rec = screen.getByRole('textbox', { name: 'Neue Tastenkombination drücken' });
    fireEvent.keyDown(rec, { key: 'j', code: 'KeyJ' }); // ohne Modifier: ignoriert
    expect(set).not.toHaveBeenCalled();
    fireEvent.keyDown(rec, { key: 'j', code: 'KeyJ', ctrlKey: true, altKey: true });
    await waitFor(() => expect(set).toHaveBeenCalledWith('Control+Alt+KeyJ'));
    expect(await screen.findByText(/Strg\+Alt\+J|⌃⌥J/)).toBeInTheDocument();
    expect(screen.queryByText('Wayland-Hinweis')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Ändern …' }));
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Neue Tastenkombination drücken' }), { key: 'x', code: 'KeyX', ctrlKey: true });
    expect(await screen.findByText('„Control+KeyX“ ist nicht verfügbar: belegt')).toBeInTheDocument();

    api.setQuickNoteShortcut = () => Promise.reject(new Error('kaputt'));
    fireEvent.click(screen.getByRole('button', { name: 'Ändern …' }));
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Neue Tastenkombination drücken' }), { key: 'y', code: 'KeyY', ctrlKey: true });
    expect(await screen.findByText('Error: kaputt')).toBeInTheDocument();
  });

  it('Desktop: eigenes Kürzel für „Neue Aufgabe“', async () => {
    const api = createMemoryApi(() => BASE);
    api.quickNoteStatus = async () => ({ shortcut: 'CommandOrControl+Alt+N', active: true, error: null, note: null });
    api.quickTaskStatus = async () => ({ shortcut: 'CommandOrControl+Alt+Shift+N', active: true, error: null, note: null });
    const set = vi.fn(async (s: string) => ({ shortcut: s, active: true, error: null, note: null }));
    api.setQuickTaskShortcut = set;
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const section = await screen.findByRole('region', { name: 'Neue Aufgabe' });
    fireEvent.click(within(section).getByRole('button', { name: 'Ändern …' }));
    fireEvent.keyDown(within(section).getByRole('textbox', { name: 'Neue Tastenkombination drücken' }), { key: 't', code: 'KeyT', ctrlKey: true, altKey: true });
    await waitFor(() => expect(set).toHaveBeenCalledWith('Control+Alt+KeyT'));
  });

  it('Tray oder systemweites Kürzel öffnet den Dialog „Neue Aufgabe“', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    act(() => api.triggerQuickTask(BASE));
    expect(await screen.findByRole('dialog', { name: 'Neue Aufgabe' })).toBeInTheDocument();
  });

  it('inaktiver Status und Ladefehler', async () => {
    const api = createMemoryApi(() => BASE);
    api.quickNoteStatus = async () => ({ shortcut: 'Control+Alt+N', active: false, error: 'belegt', note: null });
    const { unmount } = render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByText('nicht aktiv')).toBeInTheDocument();
    expect(screen.getByText('belegt')).toBeInTheDocument();
    unmount();

    api.quickNoteStatus = () => Promise.reject(new Error('weg'));
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByText(/Nur in der Desktop-App verfügbar\. \(Error: weg\)/)).toBeInTheDocument();
  });
});
