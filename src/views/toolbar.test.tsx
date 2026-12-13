import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { markFailed, markPending, markSaved, saveState } from '../lib/pendingSaves';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const NOW = new Date(2026, 11, 13, 12, 0).getTime();

async function withDoc(title: string) {
  const api = createMemoryApi(() => NOW);
  const m = await api.createDocument('Europe/Berlin', NOW);
  await api.setTitle(m.id, title);
  render(<App api={api} now={() => NOW} />);
  fireEvent.click(await screen.findByRole('button', { name: new RegExp(title) }));
  await screen.findByTestId('editor');
  return { api, id: m.id };
}

afterEach(() => {
  ['t1', 't2'].forEach(markSaved);
});

describe('Werkzeugleiste der Notiz', () => {
  it('Speicherstatus: gespeichert, ausstehend, Fehler', async () => {
    await withDoc('Status');
    const btn = () => screen.getByRole('button', { name: /Gespeichert|Speichern|Nicht gespeichert/ });
    expect(btn()).toHaveTextContent('Gespeichert');
    expect(btn()).toBeDisabled();
    act(() => markPending('t1'));
    expect(btn()).toHaveTextContent('Speichern');
    expect(btn()).toBeEnabled();
    act(() => markFailed('t2'));
    expect(btn()).toHaveTextContent('Nicht gespeichert – erneut versuchen');
    act(() => {
      markSaved('t1');
      markSaved('t2');
    });
    expect(saveState()).toBe('saved');
    expect(btn()).toHaveTextContent('Gespeichert');
  });

  it('Titel: Strg+S speichert sofort, danach „Gespeichert“', async () => {
    const { api, id } = await withDoc('Alt');
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Neu' } });
    expect(screen.getByRole('button', { name: /Speichern/ })).toBeEnabled();
    fireEvent.keyDown(window, { key: 's', ctrlKey: true });
    await waitFor(async () => expect((await api.getDocument(id)).title).toBe('Neu'));
    await waitFor(() => expect(screen.getByRole('button', { name: /Gespeichert/ })).toBeDisabled());
  });

  it('Schließen führt zur Timeline, Zurück zur vorigen Ansicht', async () => {
    await withDoc('Navi');
    fireEvent.click(screen.getByRole('button', { name: 'Schließen' }));
    expect(await screen.findByRole('button', { name: /Navi/ })).toBeInTheDocument();
    expect(screen.queryByTestId('editor')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /Navi/ }));
    await screen.findByTestId('editor');
    fireEvent.click(screen.getByRole('button', { name: 'Zurück' }));
    expect(await screen.findByRole('button', { name: /Navi/ })).toBeInTheDocument();
    expect(screen.queryByTestId('editor')).toBeNull();
  });
});
