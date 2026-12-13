import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { createMemoryApi } from '../api/memory';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string; initialBlocks: unknown[] }) => (
    <div data-testid="editor">
      editor:{props.documentId}:{props.initialBlocks.length}
    </div>
  ),
}));

const NOW = new Date(2026, 11, 13, 12, 0).getTime();

function dropOn(target: Element | Window, files: File[]) {
  const dataTransfer = { types: ['Files'], files, items: files.map((f) => ({ kind: 'file', type: f.type, getAsFile: () => f })) };
  act(() => {
    fireEvent.dragOver(target, { dataTransfer });
  });
  act(() => {
    fireEvent.drop(target, { dataTransfer });
  });
}

describe('Dateien reinziehen (F23)', () => {
  it('in die Timeline: neue Notiz mit allen Dateien zum Datum der Dateien', async () => {
    const api = createMemoryApi(() => NOW);
    render(<App api={api} now={() => NOW} />);
    await screen.findByText('Noch keine Dokumente.');
    const photoDay = new Date(2025, 4, 3, 9, 30).getTime();
    const files = [
      new File(['%PDF-1.4'], 'Rechnung.pdf', { type: 'application/pdf', lastModified: new Date(2025, 5, 1).getTime() }),
      new File(['jpg'], 'Foto.jpg', { type: 'image/jpeg', lastModified: photoDay }),
    ];
    dropOn(window, files);
    expect(await screen.findByTestId('editor')).toBeInTheDocument();
    const [doc] = await api.listDocuments();
    expect(doc.anchorAt).toBe(photoDay);
    const data = await api.getDocument(doc.id);
    expect(data.blocks.map((b) => [b.type, b.props.name])).toEqual([
      ['pdf', 'Rechnung.pdf'],
      ['image', 'Foto.jpg'],
      ['paragraph', undefined],
    ]);
    expect(String(data.blocks[0].props.url)).toMatch(/^attachment:[0-9a-f]{64}$/);
    // Suche findet den Dateinamen.
    expect((await api.search('Rechnung')).length).toBe(1);
  });

  it('zeigt beim Ziehen einen Hinweis und legt bei fehlgeschlagenem Speichern nichts an', async () => {
    const api = createMemoryApi(() => NOW);
    api.addAttachment = () => Promise.reject(new Error('Platte voll'));
    render(<App api={api} now={() => NOW} />);
    await screen.findByText('Noch keine Dokumente.');
    act(() => {
      fireEvent.dragOver(window, { dataTransfer: { types: ['Files'], files: [] } });
    });
    expect(screen.getByText('Loslassen: neue Notiz mit diesen Dateien')).toBeInTheDocument();
    dropOn(window, [new File(['x'], 'a.txt', { type: 'text/plain' })]);
    expect(await screen.findByRole('alert')).toHaveTextContent('„a.txt“: Error: Platte voll');
    await waitFor(() => expect(screen.queryByText('Loslassen: neue Notiz mit diesen Dateien')).toBeNull());
    expect(await api.listDocuments()).toHaveLength(0);
  });

  it('Browser-Vorschau speichert gleichen Inhalt nur einmal', async () => {
    const api = createMemoryApi(() => NOW);
    const a = await api.addAttachment(new File(['gleich'], 'a.txt', { type: 'text/plain' }));
    const b = await api.addAttachment(new File(['gleich'], 'b.txt', { type: 'text/plain' }));
    expect(b.url).toBe(a.url);
    expect(b.attachment.name).toBe('a.txt');
    expect(api.attachmentUrl(a.url)).not.toBe(a.url);
    expect(api.attachmentUrl('https://x')).toBe('https://x');
  });
});
