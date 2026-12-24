// Scheitert die Anzeige einer Notiz, bleibt der Rest der App da.
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { setLang } from '../i18n';

const broken = new Set<string>();
vi.mock('../editor/Editor', () => ({
  Editor: ({ documentId }: { documentId: string }) => {
    if (broken.has(documentId)) throw new RangeError('Invalid content for node table');
    return <div data-testid="editor">editor:{documentId}</div>;
  },
}));

const NOW = new Date(2026, 11, 6, 14, 0).getTime();
const message = /Diese Notiz lässt sich gerade nicht anzeigen/;
beforeEach(() => void vi.spyOn(console, 'error').mockImplementation(() => {}));
afterEach(() => {
  broken.clear();
  setLang('de');
  vi.restoreAllMocks();
});

async function world() {
  const api = createMemoryApi(() => NOW);
  const make = async (title: string) => {
    const { id } = await api.createDocument('Europe/Berlin', NOW);
    await api.setTitle(id, title);
    return id;
  };
  return { api, bad: await make('Protokoll'), good: await make('Angebot') };
}
const open = async (name: RegExp) => fireEvent.click(await screen.findByRole('button', { name }));

describe('Notiz, deren Anzeige scheitert', () => {
  it('Hinweis statt leerem Fenster; schließen und eine andere öffnen geht', async () => {
    const { api, bad, good } = await world();
    broken.add(bad);
    render(<App api={api} now={() => NOW} />);
    await open(/Protokoll/);
    expect(await screen.findByRole('alert')).toHaveTextContent(message);
    fireEvent.click(screen.getByRole('button', { name: 'Notiz schließen' }));
    await open(/Angebot/);
    expect(await screen.findByTestId('editor')).toHaveTextContent(good);
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('erneut versuchen zeigt sie, sobald es geht', async () => {
    const { api, bad } = await world();
    broken.add(bad);
    render(<App api={api} now={() => NOW} />);
    await open(/Protokoll/);
    fireEvent.click(await screen.findByRole('button', { name: 'Erneut versuchen' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(message);
    broken.clear();
    fireEvent.click(screen.getByRole('button', { name: 'Erneut versuchen' }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(bad);
  });

  it('daneben: Die andere Notiz bleibt offen, und was darin gerade getippt wurde, wird gespeichert', async () => {
    const { api, bad, good } = await world();
    render(<App api={api} now={() => NOW} />);
    await open(/Angebot/);
    await screen.findByTestId('editor');
    const title = screen.getByLabelText('Titel');
    broken.add(bad);
    fireEvent.change(title, { target: { value: 'Angebot v2' } });
    const sidebar = await screen.findByRole('complementary', { name: 'Kontext' });
    fireEvent.click((await within(sidebar).findAllByRole('button', { name: /Protokoll/ }))[0], { metaKey: true });
    const side = () => screen.getByRole('region', { name: 'Zweites Dokument' });
    await waitFor(() => expect(within(side()).getByRole('alert')).toHaveTextContent(message));
    expect(screen.getByLabelText('Titel')).toHaveValue('Angebot v2');
    expect(screen.getByTestId('editor')).toHaveTextContent(good);
    await waitFor(async () => expect((await api.getDocument(good)).title).toBe('Angebot v2'), { timeout: 3000 });
    fireEvent.click(within(side()).getByRole('button', { name: 'Notiz schließen' }));
    expect(screen.queryByRole('region', { name: 'Zweites Dokument' })).toBeNull();
    expect(screen.getByTestId('editor')).toHaveTextContent(good);
  });

  it('im eigenen Fenster, auf Englisch', async () => {
    const { api, bad } = await world();
    broken.add(bad);
    setLang('en');
    const close = vi.fn();
    render(<DocWindow api={api} id={bad} now={() => NOW} onClose={close} />);
    expect(await screen.findByRole('alert')).toHaveTextContent('This note cannot be shown right now. Nothing has been deleted');
    expect(screen.getByRole('button', { name: 'Open in main window' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close note' }));
    expect(close).toHaveBeenCalledOnce();
  });
});
