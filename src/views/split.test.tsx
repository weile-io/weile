import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { docLinkStore } from '../editor/docLinkStore';
import { HOUR } from '../lib/time';
import { TITLE_SAVE_DELAY_MS } from './DocumentView';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const p = (id: string, t: string): BlockJson => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text: t, styles: {} }], children: [] });

async function world() {
  const api = createMemoryApi(() => BASE);
  const mk = async (title: string, at: number, body: string) => {
    const m = await api.createDocument('Europe/Berlin', at);
    await api.setTitle(m.id, title);
    await api.saveDocument(m.id, [p(`${m.id}-p`, body)]);
    return m.id;
  };
  const main = await mk('Protokoll', BASE, 'Besprechung');
  const other = await mk('Angebot', BASE - 2 * HOUR, 'Zahlen');
  const third = await mk('Notiz', BASE - 3 * HOUR, 'Später');
  return { api, ids: { main, other, third } };
}

const editors = () => screen.getAllByTestId('editor').map((e) => e.textContent);
const sidePane = () => screen.getByRole('region', { name: 'Zweites Dokument' });

async function openMainWithSide() {
  const w = await world();
  render(<App api={w.api} now={() => BASE} />);
  fireEvent.click(await screen.findByRole('button', { name: /Protokoll/ }));
  const sidebar = await screen.findByRole('complementary', { name: 'Kontext' });
  fireEvent.click((await within(sidebar).findAllByRole('button', { name: /Angebot/ }))[0]);
  fireEvent.click(within(sidebar).getByRole('button', { name: 'Daneben öffnen' }));
  await screen.findByRole('region', { name: 'Zweites Dokument' });
  await waitFor(() => expect(editors()).toEqual([`editor:${w.ids.main}`, `editor:${w.ids.other}`]));
  return w;
}

describe('Dokumente nebeneinander (F3)', () => {
  it('öffnet ein Dokument aus der Kontext-Seitenleiste daneben; beide Titel sind eigene Felder', async () => {
    await openMainWithSide();
    // Die Seitenleiste weicht dem zweiten Dokument.
    expect(screen.queryByRole('complementary', { name: 'Kontext' })).toBeNull();
    const titles = screen.getAllByLabelText('Titel');
    expect(titles.map((t) => (t as HTMLInputElement).value)).toEqual(['Protokoll', 'Angebot']);
    expect(titles[0].id).not.toBe(titles[1].id);
    // Im zweiten Dokument kein Menü mit „In den Papierkorb“, dafür Schließen/Tauschen.
    const menu = 'Weitere Aktionen für dieses Dokument';
    expect(within(sidePane()).queryByRole('button', { name: menu })).toBeNull();
    expect(within(sidePane()).getByRole('button', { name: 'Historie' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: menu })).toHaveLength(1);
  });

  it('Strg/⌘+Klick auf einen Eintrag öffnet ihn direkt daneben', async () => {
    const { api, ids } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Protokoll/ }));
    const sidebar = await screen.findByRole('complementary', { name: 'Kontext' });
    fireEvent.click((await within(sidebar).findAllByRole('button', { name: /Notiz/ }))[0], { metaKey: true });
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.main}`, `editor:${ids.third}`]));
  });

  it('Titel im zweiten Dokument wird für dieses gespeichert', async () => {
    const { api, ids } = await openMainWithSide();
    const input = within(sidePane()).getByLabelText('Titel');
    fireEvent.change(input, { target: { value: 'Angebot v2' } });
    await act(() => new Promise((r) => setTimeout(r, TITLE_SAVE_DELAY_MS + 50)));
    expect((await api.getDocument(ids.other)).title).toBe('Angebot v2');
    expect((await api.getDocument(ids.main)).title).toBe('Protokoll');
  });

  it('Tauschen, allein öffnen, schließen, Zurück', async () => {
    const { ids } = await openMainWithSide();
    fireEvent.click(within(sidePane()).getByRole('button', { name: 'Seiten tauschen' }));
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.other}`, `editor:${ids.main}`]));

    fireEvent.click(within(sidePane()).getByRole('button', { name: 'Zweites Dokument schließen' }));
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.other}`]));
    expect(await screen.findByRole('complementary', { name: 'Kontext' })).toBeInTheDocument();

    // Zurück stellt die geteilte Ansicht wieder her (eigener Verlaufseintrag).
    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.other}`, `editor:${ids.main}`]));

    fireEvent.click(within(sidePane()).getByRole('button', { name: /Allein öffnen/ }));
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.main}`]));
    expect(screen.queryByRole('region', { name: 'Zweites Dokument' })).toBeNull();
  });

  it('Hauptdokument wechseln behält das zweite; wird das zweite selbst geöffnet, verschwindet es', async () => {
    const { ids } = await openMainWithSide();
    act(() => docLinkStore.open(ids.third)); // z. B. Klick auf einen Dokument-Link
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.third}`, `editor:${ids.other}`]));
    act(() => docLinkStore.open(ids.other));
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.other}`]));
    // Esc → Timeline: Aufteilung ist weg.
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(await screen.findByRole('button', { name: /Protokoll/ })).toBeInTheDocument();
    expect(screen.queryByTestId('editor')).toBeNull();
  });

  it('Befehlspalette: Mod+Enter öffnet daneben, nie dasselbe Dokument zweimal', async () => {
    const { api, ids } = await world();
    render(<App api={api} now={() => BASE} />);
    // Auf der Timeline gibt es kein „daneben“: Mod+Enter öffnet normal, ohne Hinweis.
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    let input = await screen.findByRole('combobox', { name: 'Suchen oder Befehl' });
    expect(screen.queryByText(/öffnet ein Dokument neben dem aktuellen/)).toBeNull();
    fireEvent.change(input, { target: { value: 'Protokoll' } });
    await screen.findByRole('option', { name: /Protokoll/ });
    fireEvent.keyDown(input, { key: 'Enter', ctrlKey: true });
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.main}`]));

    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    input = await screen.findByRole('combobox', { name: 'Suchen oder Befehl' });
    expect(await screen.findByText(/öffnet ein Dokument neben dem aktuellen/)).toBeInTheDocument();
    fireEvent.change(input, { target: { value: 'Notiz' } });
    await screen.findByRole('option', { name: /Notiz/ });
    fireEvent.keyDown(input, { key: 'Enter', ctrlKey: true });
    await waitFor(() => expect(editors()).toEqual([`editor:${ids.main}`, `editor:${ids.third}`]));

    // Das Hauptdokument selbst daneben öffnen: nichts passiert.
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    input = await screen.findByRole('combobox', { name: 'Suchen oder Befehl' });
    fireEvent.change(input, { target: { value: 'Protokoll' } });
    await screen.findByRole('option', { name: /Protokoll/ });
    fireEvent.keyDown(input, { key: 'Enter', metaKey: true });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Befehlspalette' })).toBeNull());
    expect(editors()).toEqual([`editor:${ids.main}`, `editor:${ids.third}`]);
  });
});
