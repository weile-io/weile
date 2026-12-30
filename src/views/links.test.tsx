import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { App } from '../App';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string; focusBlockId?: string }) => (
    <div data-testid="editor">
      editor:{props.documentId}:{props.focusBlockId}
    </div>
  ),
}));

const TZ = 'Europe/Berlin';
const web = (id: string, url: string, title: string, tags = '', description = ''): BlockJson => ({ id, type: 'bookmark', props: { url, title, description, tags }, children: [] });

async function open(filled = true) {
  let now = new Date(2026, 11, 30, 12, 0).getTime();
  const api = createMemoryApi(() => now);
  let topic = '';
  if (filled) {
    topic = (await api.createTopic(TZ, 'Verein')).id;
    await api.saveDocument(topic, [web('l1', 'https://watten.example/regeln', 'Wattregeln', 'verein', 'Wer gewinnt')]);
    now += 60_000;
    await api.appendBlocks(topic, [web('l2', 'https://b.example/', 'Beta', 'verein,rust')]);
    now += 60_000;
  }
  render(<App api={api} now={() => now} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Links' }));
  const field = await screen.findByRole('searchbox', { name: 'Links suchen oder Adresse einfügen' });
  const titles = () => [...document.querySelectorAll('.wl-links__list .wl-link__title')].map((x) => x.textContent);
  const paste = (text: string) => fireEvent.paste(field, { clipboardData: { getData: () => text } });
  return { api, topic, field, titles, paste };
}

describe('Reiter „Links“', () => {
  it('zeigt alle, neueste zuerst; sucht in Titel, Beschreibung, Adresse und Tag; Tags filtern', async () => {
    const { field, titles } = await open();
    await waitFor(() => expect(titles()).toEqual(['Beta', 'Wattregeln']));
    for (const [query, found] of [['gewinnt', 'Wattregeln'], ['b.example', 'Beta'], ['#rust', 'Beta']]) {
      fireEvent.change(field, { target: { value: query } });
      expect(titles(), query).toEqual([found]);
    }
    fireEvent.change(field, { target: { value: '' } });
    const filter = within(screen.getByRole('group', { name: 'Nach Tag filtern' }));
    expect(filter.getAllByRole('button').map((b) => b.textContent)).toEqual(['#rust', '#verein']);
    fireEvent.click(filter.getByRole('button', { name: '#rust' }));
    expect(titles()).toEqual(['Beta']);
    fireEvent.click(filter.getByRole('button', { name: '#rust' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Nur Links mit #verein zeigen' })[0]);
    expect(titles()).toEqual(['Beta', 'Wattregeln']);
    expect(filter.getByRole('button', { name: '#verein' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('eingefügte Adresse: gleich gespeichert, in „Linksammlung“, nicht in der Timeline; Titel folgt', async () => {
    const { api, titles, paste } = await open(false);
    let give = (_: string) => {};
    api.pages.set('https://a.example/x', new Promise((r) => (give = r)));
    paste('https://a.example/x');
    await waitFor(() => expect(titles()).toEqual(['a.example']));
    expect(screen.getByText('wird abgerufen …')).toBeInTheDocument();
    await act(async () => give('<title>Alpha</title>'));
    await waitFor(() => expect(titles()).toEqual(['Alpha']));
    expect((await api.listTopics()).map((x) => x.title)).toEqual(['Linksammlung']);
    expect(await api.listDocuments()).toEqual([]);
    // Dieselbe noch einmal: kein zweiter Link.
    paste('https://A.example/x');
    expect(await screen.findByText('Dieser Link ist schon gespeichert.')).toBeInTheDocument();
    expect(titles()).toEqual(['Alpha']);
    expect(await api.listLinks()).toHaveLength(1);
  });

  it('nicht abrufbar: sagt es und lässt selbst eintragen', async () => {
    const { titles, field, api } = await open(false);
    fireEvent.change(field, { target: { value: 'chefkoch.example' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    expect(await screen.findByText(/Titel nicht abrufbar/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'selbst eintragen' }));
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Rezepte' } });
    fireEvent.change(screen.getByLabelText('Tags'), { target: { value: 'küche privat' } });
    expect(screen.getByText(/für Agenten die ganze Notiz verborgen/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Fertig' }));
    await waitFor(() => expect(titles()).toEqual(['Rezepte']));
    expect((await api.listLinks())[0]).toMatchObject({ url: 'https://chefkoch.example', title: 'Rezepte', tags: ['küche', 'privat'] });
  });

  it('schlägt vorhandene Tags vor', async () => {
    const { api } = await open();
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen für „Wattregeln“' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Bearbeiten' }));
    fireEvent.change(screen.getByLabelText('Tags'), { target: { value: 'verein, ru' } });
    fireEvent.click(within(await screen.findByRole('group', { name: 'Vorhandene Tags' })).getByRole('button', { name: '#rust' }));
    fireEvent.click(screen.getByRole('button', { name: 'Fertig' }));
    await waitFor(async () => expect((await api.listLinks()).find((l) => l.blockId === 'l1')!.tags).toEqual(['verein', 'rust']));
  });

  it('löscht erst nach Rückfrage; der Name der Notiz führt zur Stelle; öffnen geht an den Browser', async () => {
    const { api, topic, titles } = await open();
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen für „Beta“' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Löschen' }));
    expect(await api.listLinks()).toHaveLength(2);
    fireEvent.click(within(screen.getByRole('group', { name: 'Link löschen' })).getByRole('button', { name: 'Löschen' }));
    await waitFor(() => expect(titles()).toEqual(['Wattregeln']));
    fireEvent.click(screen.getByRole('button', { name: '„Wattregeln“ im Browser öffnen' }));
    expect(api.calls).toContain('openLink:https://watten.example/regeln');
    fireEvent.click(screen.getByRole('button', { name: 'Verein' }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(`editor:${topic}:l1`);
  });
});
