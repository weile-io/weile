import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { GRAPH_SETTING } from './GraphView';
import { LOCAL_GRAPH_SETTING } from '../components/LocalGraph';
import { completePerson } from '../lib/people';
import { HOUR } from '../lib/time';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const text = (t: string) => ({ type: 'text', text: t, styles: {} });
const p = (id: string, ...content: unknown[]): BlockJson => ({ id, type: 'paragraph', props: {}, content, children: [] });
const link = (documentId: string) => ({ type: 'docLink', props: { documentId } });
const tag = (name: string) => ({ type: 'tag', props: { name } });
const mention = (personId: string) => ({ type: 'personMention', props: { personId } });

async function world() {
  const api = createMemoryApi(() => BASE);
  const anna = await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger' }));
  const topic = await api.createTopic('Europe/Berlin', 'Wattturnier');
  const plan = await api.createDocument('Europe/Berlin', BASE - 2 * HOUR);
  await api.setTitle(plan.id, 'Planung');
  await api.saveDocument(plan.id, [p('a', text('Siehe '), link(topic.id), text(' '), tag('verein'), text(' mit '), mention(anna.id))]);
  const call = await api.createDocument('Europe/Berlin', BASE - HOUR);
  await api.setTitle(call.id, 'Telefonat');
  await api.saveDocument(call.id, [p('b', text('Kurz '), tag('verein'))]);
  const alone = await api.createDocument('Europe/Berlin', BASE - 3 * HOUR);
  await api.setTitle(alone.id, 'Einkauf');
  return { api, anna: anna.id, topic: topic.id, plan: plan.id, call: call.id, alone: alone.id };
}

const canvas = () => screen.getByRole('img', { name: /^Graph:/ });

describe('Graphansicht', () => {
  it('Reiter „Graph“ zeigt alle Notizen, Themen, Tags und Personen; Filter werden gespeichert', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Graph' }));
    expect(await screen.findByRole('main', { name: 'Graph' })).toBeInTheDocument();
    // 4 Dokumente, #verein, Anna; Planung→Thema, 2× #verein, Planung→Anna
    await waitFor(() => expect(canvas()).toHaveAccessibleName('Graph: 6 Punkte, 4 Verbindungen'));
    expect(screen.getByRole('button', { name: 'Graph' })).toHaveAttribute('aria-current', 'page');

    fireEvent.click(screen.getByRole('checkbox', { name: 'Tags' }));
    expect(canvas()).toHaveAccessibleName('Graph: 5 Punkte, 2 Verbindungen');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Ohne Verbindung' }));
    expect(canvas()).toHaveAccessibleName('Graph: 3 Punkte, 2 Verbindungen');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Zeitachse' }));
    await waitFor(async () =>
      expect(await api.getSetting(GRAPH_SETTING)).toEqual({ tags: false, people: true, topics: true, orphans: false, timeAxis: true }),
    );
  });

  it('gespeicherte Filter gelten beim nächsten Öffnen', async () => {
    const { api } = await world();
    await api.setSetting(GRAPH_SETTING, { people: false, topics: false });
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Graph' }));
    await waitFor(() => expect(canvas()).toHaveAccessibleName('Graph: 4 Punkte, 2 Verbindungen'));
    expect(screen.getByRole('checkbox', { name: 'Personen' })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Tags' })).toBeChecked();
  });

  it('Suche listet Treffer; ein Klick öffnet Notiz oder Person, ein Tag hebt seine Notizen hervor', async () => {
    const { api, plan } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Graph' }));
    await waitFor(() => canvas());
    const search = screen.getByRole('searchbox', { name: 'Im Graphen suchen' });

    fireEvent.change(search, { target: { value: '#ver' } });
    const results = screen.getByRole('region', { name: 'Treffer' });
    expect(within(results).getByText('1 Treffer')).toBeInTheDocument();
    fireEvent.click(within(results).getByRole('button', { name: /#verein/ }));
    expect(screen.getByText(/Hervorgehoben: #verein und seine Verbindungen/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Aufheben' }));
    expect(screen.queryByText(/Hervorgehoben:/)).toBeNull();

    fireEvent.change(search, { target: { value: 'plan' } });
    fireEvent.click(within(screen.getByRole('region', { name: 'Treffer' })).getByRole('button', { name: /Planung/ }));
    expect(await screen.findByTestId('editor')).toHaveTextContent(`editor:${plan}`);
  });

  it('Person aus der Suche öffnet die Person', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Graph' }));
    await waitFor(() => canvas());
    fireEvent.change(screen.getByRole('searchbox', { name: 'Im Graphen suchen' }), { target: { value: 'anna' } });
    fireEvent.click(within(screen.getByRole('region', { name: 'Treffer' })).getByRole('button', { name: /Anna Berger/ }));
    expect(await screen.findByDisplayValue('Anna')).toBeInTheDocument();
  });

  it('leere Bibliothek: „Noch nichts zu zeigen.“; erreichbar über die Befehlspalette', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.change(await screen.findByRole('combobox'), { target: { value: 'Graph' } });
    fireEvent.click(await screen.findByRole('option', { name: /Graph öffnen/ }));
    expect(await screen.findByText('Noch nichts zu zeigen.')).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: /^Graph:/ })).toBeNull();
  });
});

describe('Lokaler Graph in der Seitenleiste', () => {
  async function openDoc(title: RegExp, expand = true) {
    const w = await world();
    const graph = vi.spyOn(w.api, 'graph');
    render(<App api={w.api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: title }));
    const side = await screen.findByRole('complementary', { name: 'Kontext' });
    if (expand) fireEvent.click(await within(side).findByRole('button', { name: 'Graph' }));
    return { ...w, side, graph };
  }
  const openPlan = () => openDoc(/Planung/);

  it('ist zunächst zugeklappt und lädt nichts; erst Einblenden lädt und zeichnet', async () => {
    const { api, side, graph } = await openDoc(/Planung/, false);
    const toggle = await within(side).findByRole('button', { name: 'Graph' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(within(side).queryByRole('img', { name: /^Lokaler Graph:/ })).toBeNull();
    expect(within(side).queryByRole('combobox', { name: 'Tiefe' })).toBeNull();
    expect(graph).not.toHaveBeenCalled();

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    expect(await within(side).findByRole('img', { name: /^Lokaler Graph:/ })).toBeInTheDocument();
    expect(graph).toHaveBeenCalledTimes(1);
    await waitFor(async () => expect(await api.getSetting(LOCAL_GRAPH_SETTING)).toMatchObject({ open: true }));

    fireEvent.click(toggle);
    expect(within(side).queryByRole('img', { name: /^Lokaler Graph:/ })).toBeNull();
    await waitFor(async () => expect(await api.getSetting(LOCAL_GRAPH_SETTING)).toMatchObject({ open: false }));
  });

  it('eingeblendet bleibt es beim nächsten Öffnen eingeblendet', async () => {
    const w = await world();
    await w.api.setSetting(LOCAL_GRAPH_SETTING, { open: true });
    render(<App api={w.api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Planung/ }));
    const side = await screen.findByRole('complementary', { name: 'Kontext' });
    expect(await within(side).findByRole('img', { name: /^Lokaler Graph:/ })).toBeInTheDocument();
    expect(within(side).getByRole('button', { name: 'Graph' })).toHaveAttribute('aria-expanded', 'true');
  });

  it('zeigt das Dokument mit direkten Nachbarn; zwei Schritte erreichen Notizen über den Tag', async () => {
    const { api, side } = await openPlan();
    const local = await within(side).findByRole('img', { name: /^Lokaler Graph:/ });
    // Planung, Thema, #verein, Anna
    expect(local).toHaveAccessibleName('Lokaler Graph: 4 Punkte, 3 Verbindungen');
    fireEvent.change(within(side).getByRole('combobox', { name: 'Tiefe' }), { target: { value: '2' } });
    expect(within(side).getByRole('img', { name: /^Lokaler Graph:/ })).toHaveAccessibleName('Lokaler Graph: 5 Punkte, 4 Verbindungen');
    await waitFor(async () => expect(await api.getSetting(LOCAL_GRAPH_SETTING)).toMatchObject({ open: true, depth: 2 }));
  });

  it('ohne Verbindungen ein Hinweis statt Graph', async () => {
    const { side } = await openDoc(/Einkauf/);
    expect(await within(side).findByText('Noch keine Verbindungen. Mit @ verlinken oder einen #Tag setzen.')).toBeInTheDocument();
    expect(within(side).queryByRole('img', { name: /^Lokaler Graph:/ })).toBeNull();
  });

  it('„Im großen Graphen zeigen“ öffnet die Graphansicht mit dem Dokument hervorgehoben', async () => {
    const { side } = await openPlan();
    fireEvent.click(await within(side).findByRole('button', { name: 'Im großen Graphen zeigen' }));
    expect(await screen.findByRole('main', { name: 'Graph' })).toBeInTheDocument();
    expect(await screen.findByText(/Hervorgehoben: Planung und seine Verbindungen/)).toBeInTheDocument();
  });
});
