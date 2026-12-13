import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { ContextApi } from '../api/types';
import { App } from '../App';
import { AnchorTimePicker } from '../components/AnchorTimePicker';
import { formatLong } from '../lib/time';

// BlockNote braucht ein echtes Browser-DOM; in den Tests ersetzt eine einfache Attrappe den Editor.
vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string; initialBlocks: unknown[] }) => (
    <div data-testid="editor">
      editor:{props.documentId}:{props.initialBlocks.length}
    </div>
  ),
}));

const NOW = new Date(2026, 11, 6, 15, 10).getTime();
const now = () => NOW;

async function seeded(): Promise<{ api: ContextApi; ids: string[] }> {
  const api = createMemoryApi(now);
  const a = await api.createDocument('Europe/Berlin', new Date(2026, 11, 6, 14, 32).getTime());
  await api.setTitle(a.id, 'Architektur');
  await api.saveDocument(a.id, [
    { id: 'b1', type: 'paragraph', props: {}, content: [{ type: 'text', text: 'Hallo', styles: {} }, { type: 'tag', props: { name: 'projekt' } }], children: [] },
  ]);
  const b = await api.createDocument('Europe/Berlin', new Date(2026, 11, 2, 10).getTime());
  return { api, ids: [a.id, b.id] };
}

describe('AnchorTimePicker', () => {
  it('zeigt Vorschau, übernimmt per Enter und Schnellauswahl, bricht mit Escape ab', () => {
    const onApply = vi.fn();
    const onCancel = vi.fn();
    render(<AnchorTimePicker value={NOW} now={now} onApply={onApply} onCancel={onCancel} />);
    expect(screen.getByText(`Aktuell: ${formatLong(NOW)}`)).toBeInTheDocument();
    const input = screen.getByLabelText(/als Text eingeben/);
    fireEvent.change(input, { target: { value: 'quatsch' } });
    expect(screen.getByText('Nicht erkannt')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Übernehmen' })).toBeDisabled();
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onApply).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Gestern 15:00' }));
    expect(screen.getByText(`→ ${formatLong(new Date(2026, 11, 5, 15).getTime())}`)).toBeInTheDocument();
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onApply).toHaveBeenCalledWith(new Date(2026, 11, 5, 15).getTime());
    fireEvent.click(screen.getByRole('button', { name: 'Übernehmen' }));
    expect(onApply).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(input, { key: 'Escape' });
    fireEvent.click(screen.getByRole('button', { name: 'Abbrechen' }));
    expect(onCancel).toHaveBeenCalledTimes(2);
  });
});

describe('App', () => {
  it('zeigt einen leeren Zustand und legt das erste Dokument an', async () => {
    const api = createMemoryApi(now);
    render(<App api={api} now={now} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Erstes Dokument anlegen' }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(/editor:doc-0001:0/);
    expect(screen.getByRole('button', { name: /Sonntag, 6. Dezember 2026 · 15:10/ })).toBeInTheDocument();
  });

  it('Timeline: Tage, Lücken, Tags; Öffnen und zurück', async () => {
    const { api, ids } = await seeded();
    render(<App api={api} now={now} />);
    expect(await screen.findByText(/^Heute · /)).toBeInTheDocument();
    expect(screen.getByText('3 Tage ohne Einträge')).toBeInTheDocument();
    expect(screen.getByText('#projekt')).toBeInTheDocument();
    expect(screen.getByText('Hallo')).toBeInTheDocument(); // Tag steht als Chip daneben, nicht im Text
    fireEvent.click(screen.getByRole('button', { name: /Architektur/ }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(`editor:${ids[0]}:1`);
    expect(screen.getByDisplayValue('Architektur')).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(await screen.findByText(/^Heute · /)).toBeInTheDocument();
    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    expect(await screen.findByTestId('editor')).toBeInTheDocument();
    fireEvent.keyDown(window, { key: ']', metaKey: true });
    expect(await screen.findByText(/^Heute · /)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /^10:00\s?Leer/ })); // ohne Titel und Text
    await screen.findByTestId('editor');
    fireEvent.click(screen.getByRole('button', { name: 'Timeline' }));
    expect(await screen.findByText(/^Heute · /)).toBeInTheDocument();
  });

  it('Strg+N legt ein Dokument an; Klick auf die Zeitachse mit passender Ankerzeit', async () => {
    const { api } = await seeded();
    render(<App api={api} now={now} />);
    await screen.findByText(/^Heute · /);
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    await screen.findByTestId('editor');
    expect((await api.listDocuments()).length).toBe(3);
    fireEvent.keyDown(window, { key: 'Escape' });
    // Ohne Eingabe verlassen: die leere Notiz verschwindet wieder.
    await waitFor(async () => expect((await api.listDocuments()).length).toBe(2));
    const axis = await screen.findByRole('button', { name: /Zeitachse/ });
    axis.getBoundingClientRect = () => ({ top: 0, height: 100, left: 0, width: 64, right: 64, bottom: 100, x: 0, y: 0, toJSON: () => ({}) });
    fireEvent.click(axis, { clientY: 100 });
    await screen.findByTestId('editor');
    const docs = await api.listDocuments();
    expect(docs.length).toBe(3);
    expect(Math.min(...docs.map((d) => d.anchorAt))).toBe(new Date(2026, 10, 29).getTime());
  });

  it('leere neue Notiz verschwindet beim Verlassen, auch aus „Zurück“; mit Titel bleibt sie', async () => {
    const { api } = await seeded();
    render(<App api={api} now={now} />);
    await screen.findByText(/^Heute · /);
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    await screen.findByTestId('editor');
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(async () => expect((await api.listDocuments()).length).toBe(2));
    // „Zurück“ führt nicht in die verworfene Notiz.
    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    await screen.findByText(/^Heute · /);
    expect(screen.queryByTestId('editor')).toBeNull();

    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    await screen.findByTestId('editor');
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Idee' } });
    fireEvent.keyDown(window, { key: 'Escape' });
    await screen.findByText(/^Heute · /);
    await waitFor(async () => expect((await api.listDocuments()).map((d) => d.title)).toContain('Idee'));
  });

  it('Dokument: Titel wird entprellt gespeichert, Ankerzeit geändert', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { api, ids } = await seeded();
    render(<App api={api} now={now} />);
    fireEvent.click(await screen.findByRole('button', { name: /Architektur/ }));
    const title = await screen.findByDisplayValue('Architektur');
    fireEvent.change(title, { target: { value: 'Architektur v2' } });
    expect((await api.getDocument(ids[0])).title).toBe('Architektur');
    await act(async () => {
      vi.advanceTimersByTime(600);
    });
    await waitFor(async () => expect((await api.getDocument(ids[0])).title).toBe('Architektur v2'));
    fireEvent.click(screen.getByRole('button', { name: /Sonntag, 6\. Dezember 2026 · 14:32/ }));
    fireEvent.change(screen.getByLabelText(/als Text eingeben/), { target: { value: 'heute 9:00' } });
    fireEvent.click(screen.getByRole('button', { name: 'Übernehmen' }));
    expect(await screen.findByRole('button', { name: /Sonntag, 6\. Dezember 2026 · 09:00/ })).toBeInTheDocument();
    expect((await api.getDocument(ids[0])).anchorAt).toBe(new Date(2026, 11, 6, 9).getTime());
    vi.useRealTimers();
  });

  it('zeigt Fehler an und lässt sie schließen', async () => {
    const api = createMemoryApi(now);
    api.listDocuments = () => Promise.reject(new Error('kaputt'));
    render(<App api={api} now={now} />);
    expect(await screen.findByRole('alert')).toHaveTextContent('Timeline konnte nicht geladen werden: Error: kaputt');
    fireEvent.click(screen.getByRole('button', { name: 'Schließen' }));
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
