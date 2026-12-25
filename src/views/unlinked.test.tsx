import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson, WeileApi } from '../api/types';
import { App } from '../App';
import type { EditBlock } from '../editor/Editor';
import { emptyPerson } from '../lib/people';

// Editor-Attrappe mit der Brücke `editRef`: formt den Block um und speichert wie der echte Editor.
vi.mock('../editor/Editor', () => ({
  Editor: (props: { api: WeileApi; documentId: string; initialBlocks: BlockJson[]; onSaved?: () => void; editRef?: { current: EditBlock | null } }) => {
    if (props.editRef) {
      props.editRef.current = async (blockId, transform) => {
        const blocks = structuredClone(props.initialBlocks);
        const b = blocks.find((x) => x.id === blockId);
        const content = b && transform(b.content);
        if (!b || content === null) return false;
        b.content = content;
        await props.api.saveDocument(props.documentId, blocks);
        props.initialBlocks.splice(0, props.initialBlocks.length, ...blocks);
        props.onSaved?.();
        return true;
      };
    }
    return <div data-testid="editor" />;
  },
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const para = (id: string, ...content: unknown[]): BlockJson => ({ id, type: 'paragraph', props: {}, content, children: [] });
const txt = (text: string) => ({ type: 'text', text, styles: {} });

async function world() {
  const api = createMemoryApi(() => BASE);
  const anna = await api.createPerson({ ...emptyPerson(), firstName: 'Anna', lastName: 'Berger' });
  const max = await api.createPerson({ ...emptyPerson(), firstName: 'Max', lastName: 'Huber' });
  const doc = (await api.createDocument('Europe/Berlin', BASE)).id;
  await api.setTitle(doc, 'Besprechung');
  await api.saveDocument(doc, [para('1', txt('Mit Anna Berger und Max Huber gesprochen. Anna übernimmt.'))]);
  return { api, anna, max, doc };
}

async function openDoc(api: WeileApi) {
  render(<App api={api} now={() => BASE} />);
  fireEvent.click(await screen.findByRole('button', { name: /Besprechung/ }));
  return screen.findByRole('complementary', { name: 'Kontext' });
}

describe('Nicht verlinkte Erwähnungen', () => {
  it('schlägt Namen im Text vor; „Verknüpfen“ macht die erste Stelle zur Erwähnung', async () => {
    const { api, anna, doc } = await world();
    const side = await openDoc(api);
    expect(await within(side).findByText('Im Text, aber nicht verknüpft')).toBeInTheDocument();
    const card = within(side).getByText('Anna Berger').closest('li')!;
    expect(within(card).getByText('„Anna Berger“ · 2× im Text')).toBeInTheDocument();
    expect(within(side).getByText('Max Huber')).toBeInTheDocument();

    fireEvent.click(within(card).getByRole('button', { name: 'Verknüpfen' }));
    await waitFor(async () => expect((await api.documentPeople(doc)).map((m) => m.person.id)).toEqual([anna.id]));
    const saved = (await api.getDocument(doc)).blocks[0].content as { type: string; text?: string }[];
    expect(saved.map((i) => i.type)).toEqual(['text', 'personMention', 'text']);
    expect(saved[0].text).toBe('Mit ');
    // Anna steht jetzt bei den erwähnten Personen, nicht mehr bei den Vorschlägen.
    await waitFor(() => expect(within(side).getAllByRole('button', { name: 'Verknüpfen' })).toHaveLength(1));
    expect(within(side).getByRole('button', { name: /^Anna Berger/ })).toBeInTheDocument();
  });

  it('„Ausblenden“ merkt sich die Person je Dokument', async () => {
    const { api, max, doc } = await world();
    const side = await openDoc(api);
    const card = (await within(side).findByText('Max Huber')).closest('li')!;
    fireEvent.click(within(card).getByRole('button', { name: 'Ausblenden' }));
    await waitFor(() => expect(within(side).queryByText('Max Huber')).toBeNull());
    expect((await api.sharedSettings()).unlinkedHidden).toEqual({ [doc]: [max.id] });
  });

  it('„Ausblenden“ mit altem Stand lässt stehen, was inzwischen dazukam', async () => {
    const { api, anna, max, doc } = await world();
    api.onSettingsChanged = () => () => {}; // die Meldung kommt erst nach dem Klick
    const side = await openDoc(api);
    const card = (await within(side).findByText('Max Huber')).closest('li')!;
    // Vom anderen Gerät; die offene Seitenleiste weiß davon nichts.
    await api.hideUnlinked(doc, anna.id);
    await api.hideUnlinked('andere', anna.id);
    fireEvent.click(within(card).getByRole('button', { name: 'Ausblenden' }));
    await waitFor(() => expect(within(side).queryByText('Max Huber')).toBeNull());
    expect((await api.sharedSettings()).unlinkedHidden).toEqual({ [doc]: [anna.id, max.id].sort(), andere: [anna.id] });
  });

  it('was auf dem anderen Gerät ausgeblendet wurde, verschwindet aus der offenen Seitenleiste', async () => {
    const { api, max, doc } = await world();
    const side = await openDoc(api);
    expect(await within(side).findByText('Max Huber')).toBeInTheDocument();
    await act(() => api.hideUnlinked(doc, max.id));
    await waitFor(() => expect(within(side).queryByText('Max Huber')).toBeNull());
    expect(within(side).getByText('Anna Berger')).toBeInTheDocument();
  });

  it('und von der offenen Personenseite', async () => {
    const { api, anna, doc } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Personen' }));
    fireEvent.click(await screen.findByText('Anna Berger'));
    const side = await screen.findByRole('complementary', { name: 'Zur Person' });
    expect(await within(side).findByText('Name im Text, nicht verknüpft')).toBeInTheDocument();
    await act(() => api.hideUnlinked(doc, anna.id));
    await waitFor(() => expect(within(side).queryByText('Name im Text, nicht verknüpft')).toBeNull());
  });

  it('scheitert „Ausblenden“, steht der Vorschlag wieder da und der Fehler wird gemeldet', async () => {
    const { api } = await world();
    api.hideUnlinked = async () => {
      throw new Error('Datenbank gesperrt');
    };
    const side = await openDoc(api);
    const card = (await within(side).findByText('Max Huber')).closest('li')!;
    fireEvent.click(within(card).getByRole('button', { name: 'Ausblenden' }));
    expect(await screen.findByText(/Einstellung nicht gespeichert: .*Datenbank gesperrt/)).toBeInTheDocument();
    expect(await within(side).findByText('Max Huber')).toBeInTheDocument();
  });

  it('die Personenseite zeigt Notizen mit dem Namen ohne Erwähnung', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Personen' }));
    fireEvent.click(await screen.findByText('Anna Berger'));
    const side = await screen.findByRole('complementary', { name: 'Zur Person' });
    expect(await within(side).findByText('Name im Text, nicht verknüpft')).toBeInTheDocument();
    expect(within(side).getByRole('button', { name: /Besprechung/ })).toHaveTextContent('„Anna Berger“');
  });
});
