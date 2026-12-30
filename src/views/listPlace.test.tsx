import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { emptyPerson } from '../lib/people';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const NOW = new Date(2026, 11, 30, 12, 0).getTime();
const TZ = 'Europe/Berlin';
const back = () => fireEvent.keyDown(window, { key: '[', ctrlKey: true });
const tab = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const field = (name: string) => screen.findByRole<HTMLInputElement>('searchbox', { name });
const LINKS = 'Links suchen oder Adresse einfügen';

async function world() {
  const api = createMemoryApi(() => NOW);
  const topic = await api.createTopic(TZ, 'Verein');
  await api.createTopic(TZ, 'Projekt Halle');
  const link = (id: string, title: string, tags: string) => ({ id, type: 'bookmark', props: { url: `https://${id}.example/`, title, description: '', tags }, children: [] });
  await api.saveDocument(topic.id, [link('a', 'Alpha', 'rust'), link('b', 'Beta', 'verein'), link('c', 'Beta zwei', 'rust')]);
  for (const [firstName, company] of [['Anna', 'ACME'], ['Bert', 'ACME'], ['Berta', 'Muster']]) await api.createPerson({ ...emptyPerson(), firstName, company });
  render(<App api={api} now={() => NOW} />);
  await screen.findByRole('button', { name: 'Links' });
  return api;
}

describe('„Zurück“ in eine Liste', () => {
  it('Links: Suche und Tag sind noch da; der Reiter fängt neu an', async () => {
    await world();
    const titles = () => [...document.querySelectorAll('.wl-links__list .wl-link__title')].map((x) => x.textContent);
    tab('Links');
    fireEvent.change(await field(LINKS), { target: { value: 'beta' } });
    fireEvent.click(await screen.findByRole('button', { name: '#rust' }));
    expect(titles()).toEqual(['Beta zwei']);
    fireEvent.click(screen.getByRole('button', { name: 'Verein' }));
    await screen.findByTestId('editor');
    back();
    expect((await field(LINKS)).value).toBe('beta');
    await waitFor(() => expect(titles()).toEqual(['Beta zwei']));
    expect(screen.getByRole('button', { name: '#rust' })).toHaveAttribute('aria-pressed', 'true');
    tab('Links');
    expect((await field(LINKS)).value).toBe('');
    await waitFor(() => expect(titles()).toHaveLength(3));
  });

  it('Themen: „Zurück“ und Esc zeigen die Suche wieder; nach dem Anlegen ist das Feld leer', async () => {
    await world();
    tab('Themen');
    for (const leave of [back, () => fireEvent.keyDown(window, { key: 'Escape' })]) {
      fireEvent.change(await field('Themen suchen'), { target: { value: 'halle' } });
      fireEvent.click(await screen.findByRole('button', { name: /^Projekt Halle/ }));
      await screen.findByTestId('editor');
      await waitFor(() => expect(screen.getByRole('button', { name: 'Themen' })).toHaveAttribute('aria-current', 'page'));
      leave();
      expect((await field('Themen suchen')).value).toBe('halle');
    }
    fireEvent.change(await field('Themen suchen'), { target: { value: 'Neues' } });
    fireEvent.click(await screen.findByRole('button', { name: /Neues Thema „Neues“ anlegen/ }));
    await screen.findByTestId('editor');
    back();
    expect((await field('Themen suchen')).value).toBe('');
  });

  it('Personen: Suche und Firma sind noch da, auch wenn dort inzwischen niemand mehr ist', async () => {
    const api = await world();
    const company = () => screen.getByRole<HTMLSelectElement>('combobox', { name: 'Firma' });
    tab('Personen');
    fireEvent.change(await field('Personen suchen'), { target: { value: 'bert' } });
    await screen.findByRole('option', { name: 'Muster (1)' });
    fireEvent.change(company(), { target: { value: 'Muster' } });
    await waitFor(() => expect(document.querySelectorAll('.wl-people .wl-entry')).toHaveLength(1));
    fireEvent.click(screen.getByRole('button', { name: /^Berta/ }));
    await waitFor(() => expect(screen.queryByRole('searchbox', { name: 'Personen suchen' })).toBeNull());
    const berta = (await api.listPeople('berta'))[0];
    await api.updatePerson(berta.id, { ...emptyPerson(), firstName: 'Berta', company: 'ACME' });
    back();
    expect((await field('Personen suchen')).value).toBe('bert');
    await screen.findByRole('option', { name: 'Muster (0)' });
    expect(company().value).toBe('Muster');
    expect(await screen.findByRole('button', { name: /Neue Person „bert“ anlegen/ })).toBeInTheDocument();
    expect(document.querySelectorAll('.wl-people .wl-entry')).toHaveLength(0);
  });
});
