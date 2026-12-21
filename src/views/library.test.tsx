import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { LibraryStatus } from '../api/types';
import { App } from '../App';
import { LibraryView } from './LibraryView';

vi.mock('../editor/Editor', () => ({ Editor: () => <div data-testid="editor" /> }));

const NOW = new Date(2026, 11, 13, 12, 0).getTime();

function desktop(initial: Partial<LibraryStatus> = {}) {
  const api = createMemoryApi(() => NOW);
  let status: LibraryStatus = {
    dir: '/Users/a/Library/Application Support/io.weile.desktop',
    isDefault: true,
    syncService: null,
    previous: null,
    defaultHasLibrary: false,
    host: 'mein-mac',
    ...initial,
  };
  api.libraryStatus = vi.fn(async () => status);
  api.moveLibrary = vi.fn(async () => (status = { ...status, dir: '/Volumes/Daten/Weile', isDefault: false }));
  api.openLibrary = vi.fn(async () => ({ kind: 'locked' as const, dir: '/Volumes/X/Weile', host: 'buero-pc', since: '13.12.2026, 08:00 UTC' }));
  api.confirmOpenLibrary = vi.fn(async () => ({ kind: 'opened' as const, status }));
  api.deletePreviousLibrary = vi.fn(async () => (status = { ...status, previous: null }));
  api.revealLibrary = vi.fn(async () => {});
  api.createLibraryFromBackup = vi.fn(async () => ({ kind: 'opened' as const, status: (status = { ...status, dir: '/Users/a/Weile-neu', isDefault: false }) }));
  return api;
}

describe('Speicherort (F22)', () => {
  it('Browser-Vorschau: Hinweis; Desktop: über das Menü erreichbar', async () => {
    render(<App api={createMemoryApi(() => NOW)} now={() => NOW} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Speicherort' }));
    expect(await screen.findByText('Den Speicherort gibt es nur in der Desktop-App.')).toBeInTheDocument();
  });

  it('zeigt den Ordner, warnt bei Sync-Diensten und verschiebt', async () => {
    const api = desktop({ syncService: 'Dropbox' });
    const onSwitched = vi.fn();
    render(<LibraryView api={api} onSwitched={onSwitched} />);
    expect(await screen.findByText(/Application Support/)).toBeInTheDocument();
    expect(screen.getByRole('note')).toHaveTextContent('Dieser Ordner liegt in Dropbox');
    fireEvent.click(screen.getByRole('button', { name: /zeigen$/ }));
    expect(api.revealLibrary).toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Verschieben …' }));
    await waitFor(() => expect(onSwitched).toHaveBeenCalledOnce());
  });

  it('Abbrechen im Ordnerdialog lädt nicht neu; Fehler werden gezeigt', async () => {
    const api = desktop();
    api.moveLibrary = vi.fn(async () => null);
    const onSwitched = vi.fn();
    render(<LibraryView api={api} onSwitched={onSwitched} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Verschieben …' }));
    await waitFor(() => expect(api.moveLibrary).toHaveBeenCalled());
    expect(onSwitched).not.toHaveBeenCalled();
    api.moveLibrary = vi.fn(async () => Promise.reject(new Error('nicht leer')));
    fireEvent.click(screen.getByRole('button', { name: 'Verschieben …' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('nicht leer');
  });

  it('fremde Sperre: Rückfrage, dann trotzdem öffnen', async () => {
    const api = desktop({ defaultHasLibrary: true, isDefault: false });
    const onSwitched = vi.fn();
    render(<LibraryView api={api} onSwitched={onSwitched} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Andere Bibliothek öffnen …' }));
    expect(await screen.findByRole('alertdialog')).toHaveTextContent('auf „buero-pc“ geöffnet (seit 13.12.2026, 08:00 UTC)');
    fireEvent.click(screen.getByRole('button', { name: 'Abbrechen' }));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Bibliothek im Standardordner öffnen' }));
    expect(api.openLibrary).toHaveBeenLastCalledWith(true);
    fireEvent.click(await screen.findByRole('button', { name: 'Trotzdem öffnen' }));
    await waitFor(() => expect(onSwitched).toHaveBeenCalledOnce());
  });

  it('alter Ordner nach dem Umzug: Löschen erst nach Bestätigung', async () => {
    const api = desktop({ previous: '/Users/a/alt' });
    render(<LibraryView api={api} onSwitched={() => {}} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Alten Ordner löschen …' }));
    fireEvent.click(screen.getByRole('button', { name: 'Abbrechen' }));
    expect(api.deletePreviousLibrary).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Alten Ordner löschen …' }));
    fireEvent.click(screen.getByRole('button', { name: 'Ja, alten Ordner löschen' }));
    await waitFor(() => expect(screen.queryByText(/Vom Umzug liegt noch/)).toBeNull());
    expect(api.deletePreviousLibrary).toHaveBeenCalledOnce();
  });

  it('Bibliothek aus Sicherung anlegen wechselt zur neuen Bibliothek', async () => {
    const api = desktop();
    const onSwitched = vi.fn();
    render(<LibraryView api={api} onSwitched={onSwitched} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Bibliothek aus Sicherung anlegen …' }));
    await waitFor(() => expect(onSwitched).toHaveBeenCalledOnce());
    expect(api.createLibraryFromBackup).toHaveBeenCalledOnce();
  });

  it('Bibliothek aus Sicherung: Abbrechen lädt nicht neu', async () => {
    const api = desktop();
    api.createLibraryFromBackup = vi.fn(async () => ({ kind: 'cancelled' as const }));
    const onSwitched = vi.fn();
    render(<LibraryView api={api} onSwitched={onSwitched} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Bibliothek aus Sicherung anlegen …' }));
    await waitFor(() => expect(api.createLibraryFromBackup).toHaveBeenCalledOnce());
    expect(onSwitched).not.toHaveBeenCalled();
  });
});
