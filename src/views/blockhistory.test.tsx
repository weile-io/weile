import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { docLinkStore } from '../editor/docLinkStore';
import { blockText, blockTypeLabel } from '../lib/blocks';
import { wordDiff } from '../lib/diff';
import { docMenu } from '../test/menu';

// Editor-Attrappe: zeigt Inhalt und einen „Verlauf“-Knopf je Block (statt der Uhr im Seitenmenü).
vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string; initialBlocks: BlockJson[]; focusBlockId?: string; onBlockHistory?: (id: string) => void }) => (
    <div data-testid="editor" data-focus={props.focusBlockId ?? ''}>
      {props.initialBlocks.map((b) => (
        <p key={b.id}>
          {(b.content as { text?: string }[])[0]?.text}
          {props.onBlockHistory && (
            <button type="button" onClick={() => props.onBlockHistory!(b.id)}>
              Verlauf {b.id}
            </button>
          )}
        </p>
      ))}
    </div>
  ),
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const MIN = 60_000;
const p = (id: string, t: string, children: BlockJson[] = []): BlockJson => ({
  id,
  type: 'paragraph',
  props: {},
  content: [{ type: 'text', text: t, styles: {} }],
  children,
});

describe('wordDiff', () => {
  it('markiert eingefügte und entfernte Wörter, Rest bleibt', () => {
    expect(wordDiff('Tische zählen und Preise', 'Tische und Preise besorgen')).toEqual([
      { kind: 'same', text: 'Tische ' },
      { kind: 'removed', text: 'zählen ' },
      { kind: 'same', text: 'und Preise' },
      { kind: 'added', text: ' besorgen' },
    ]);
  });

  it('setzt sich wieder zu altem bzw. neuem Text zusammen', () => {
    const a = 'Der schnelle braune Fuchs  springt';
    const b = 'Ein schneller Fuchs springt hoch';
    const d = wordDiff(a, b);
    expect(d.filter((x) => x.kind !== 'added').map((x) => x.text).join('')).toBe(a);
    expect(d.filter((x) => x.kind !== 'removed').map((x) => x.text).join('')).toBe(b);
    expect(wordDiff('', '')).toEqual([]);
    expect(wordDiff('gleich', 'gleich')).toEqual([{ kind: 'same', text: 'gleich' }]);
  });

  it('sehr lange Texte: alt raus, neu rein statt quadratischem Aufwand', () => {
    const a = 'a '.repeat(600);
    const b = 'b '.repeat(600);
    expect(wordDiff(a, b)).toEqual([
      { kind: 'removed', text: a },
      { kind: 'added', text: b },
    ]);
  });
});

describe('blockText / blockTypeLabel', () => {
  it('liest Text, Links, Tags, Fälligkeit und Tabellen', () => {
    const label = (id: string) => (id === 'd1' ? 'Wattturnier' : '?');
    const due = (at: number, allDay: boolean) => `${at}/${allDay}`;
    const content = [
      { type: 'text', text: 'Siehe ', styles: {} },
      { type: 'docLink', props: { documentId: 'd1' } },
      { type: 'text', text: ' ', styles: {} },
      { type: 'tag', props: { name: 'Verein' } },
      { type: 'text', text: ' ', styles: {} },
      { type: 'link', href: 'https://x', content: [{ type: 'text', text: 'Web', styles: {} }] },
      { type: 'due', props: { at: 5, allDay: true, tz: 'UTC' } },
    ];
    expect(blockText({ content }, label, due)).toBe('Siehe @Wattturnier #verein Web📅 5/true');
    const table = {
      type: 'tableContent',
      rows: [
        { cells: [{ type: 'tableCell', content: [{ type: 'text', text: 'A' }] }, { type: 'tableCell', content: [{ type: 'text', text: 'B' }] }] },
        { cells: [[{ type: 'text', text: 'C' }], []] },
      ],
    };
    expect(blockText({ content: table }, label, due)).toBe('A | B\nC | ');
    expect(blockText({ content: undefined }, label, due)).toBe('');
    expect(blockTypeLabel({ type: 'heading', props: { level: 2 } })).toBe('Überschrift 2');
    expect(blockTypeLabel({ type: 'checkListItem', props: { checked: true } })).toBe('Aufgabe (erledigt)');
    expect(blockTypeLabel({ type: 'eigenerTyp', props: {} })).toBe('eigenerTyp');
  });
});

async function world() {
  let t = BASE;
  const api = createMemoryApi(() => t);
  const id = (await api.createDocument('Europe/Berlin', BASE)).id;
  await api.setTitle(id, 'Protokoll');
  await api.saveDocument(id, [p('a', 'Tische zählen', [p('k', 'Kind')]), p('b', 'Anderes')]);
  t += MIN;
  await api.saveDocument(id, [p('a', 'Tische und Stühle zählen', [p('k', 'Kind')]), p('b', 'Anderes')]);
  t += MIN;
  await api.saveDocument(id, [p('a', 'Tische und Stühle zählen', [p('k', 'Kind geändert')]), p('b', 'Anderes geändert')]);
  t += MIN;
  await api.saveDocument(id, [{ ...p('a', 'Alles gezählt', [p('k', 'Kind geändert')]), type: 'heading', props: { level: 2 } }, p('b', 'Anderes geändert')]);
  t += MIN;
  return { api, id, tick: () => (t += MIN) };
}

describe('Historie pro Block: In-Memory-API', () => {
  it('liefert nur Fassungen, in denen sich der Block selbst geändert hat', async () => {
    const { api, id } = await world();
    const v = await api.blockHistory(id, 'a');
    expect(v.map((x) => (x.block!.content as { text: string }[])[0].text)).toEqual(['Tische zählen', 'Tische und Stühle zählen', 'Alles gezählt']);
    expect(v[2].block).toMatchObject({ type: 'heading', props: { level: 2 }, children: [] });
    expect(await api.blockHistory(id, 'fehlt')).toEqual([]);
  });

  it('Wiederherstellen ändert nur den Block selbst und wird eine neue Fassung; Löschungen nicht', async () => {
    const { api, id } = await world();
    const [first] = await api.blockHistory(id, 'a');
    await api.restoreBlock(id, first.versionId);
    const doc = await api.getDocument(id);
    expect(doc.blocks[0]).toMatchObject({ type: 'paragraph', props: {}, content: [{ text: 'Tische zählen' }] });
    expect((doc.blocks[0].children[0].content as { text: string }[])[0].text).toBe('Kind geändert');
    expect(await api.blockHistory(id, 'a')).toHaveLength(4);

    await api.saveDocument(id, [p('b', 'Anderes geändert')]);
    const gone = await api.blockHistory(id, 'a');
    expect(gone.at(-1)!.deleted).toBe(true);
    await expect(api.restoreBlock(id, gone.at(-1)!.versionId)).rejects.toThrow(/Löschung/);
    await expect(api.restoreBlock(id, gone[0].versionId)).rejects.toThrow(/nicht mehr im Dokument/);
    const other = (await api.createDocument('UTC')).id;
    await expect(api.restoreBlock(other, gone[0].versionId)).rejects.toThrow(/Nicht gefunden/);
  });
});

describe('Historie pro Block: Dialog', () => {
  async function openHistory() {
    const w = await world();
    render(<App api={w.api} now={() => BASE + 10 * MIN} />);
    fireEvent.click(await screen.findByRole('button', { name: /Protokoll/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Verlauf a' }));
    const dialog = await screen.findByRole('dialog', { name: 'Verlauf dieses Blocks' });
    await within(dialog).findByRole('list', { name: 'Fassungen' });
    return { ...w, dialog };
  }

  it('zeigt Fassungen neueste zuerst mit Status, Typwechsel und Wort-Diff', async () => {
    const { dialog } = await openHistory();
    const items = within(dialog).getAllByRole('listitem');
    expect(items).toHaveLength(3);
    expect(items[0]).toHaveAccessibleName(/^Aktuell, /);
    expect(items[2]).toHaveAccessibleName(/^Angelegt, /);
    expect(within(items[0]).getByText('Absatz → Überschrift 2')).toBeInTheDocument();
    // Diff der mittleren Fassung: „und Stühle“ neu.
    expect(items[1].querySelector('ins')?.textContent).toBe('und Stühle ');
    expect(items[1].querySelector('del')).toBeNull();
    // Die aktuelle Fassung lässt sich nicht „wiederherstellen“, die älteren schon.
    expect(within(items[0]).queryByRole('button', { name: /wiederherstellen/ })).toBeNull();
    expect(within(items[2]).getByRole('button', { name: 'Diese Fassung wiederherstellen' })).toBeEnabled();
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(screen.queryByRole('dialog', { name: 'Verlauf dieses Blocks' })).toBeNull();
    // Esc schließt nur den Dialog, das Dokument bleibt offen.
    expect(screen.getByTestId('editor')).toBeInTheDocument();
  });

  it('Wiederherstellen setzt den Block zurück, lädt den Editor neu und springt zum Block', async () => {
    const { api, id, dialog } = await openHistory();
    const items = within(dialog).getAllByRole('listitem');
    fireEvent.click(within(items[2]).getByRole('button', { name: 'Diese Fassung wiederherstellen' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Verlauf dieses Blocks' })).toBeNull());
    expect(await screen.findByText('Tische zählen')).toBeInTheDocument();
    expect(screen.getByTestId('editor')).toHaveAttribute('data-focus', 'a');
    expect((await api.getDocument(id)).blocks[0].type).toBe('paragraph');
  });

  it('Fehler beim Wiederherstellen stehen im Dialog', async () => {
    const { api, dialog } = await openHistory();
    api.restoreBlock = async () => {
      throw new Error('Datenbank gesperrt');
    };
    fireEvent.click(within(within(dialog).getAllByRole('listitem')[1]).getByRole('button', { name: /wiederherstellen/ }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(/Datenbank gesperrt/);
    expect(within(dialog).getAllByRole('button', { name: /wiederherstellen/ })[0]).toBeEnabled();
  });

  it('Dokument im Papierkorb: kein Verlauf-Knopf (Editor schreibgeschützt)', async () => {
    const { api, id } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Protokoll/ }));
    expect(await screen.findByRole('button', { name: 'Verlauf a' })).toBeInTheDocument();
    await docMenu('In den Papierkorb');
    await screen.findByText(/liegt jetzt im Papierkorb/);
    act(() => docLinkStore.open(id));
    expect(await screen.findByText(/im Papierkorb und ist schreibgeschützt/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Verlauf a' })).toBeNull();
  });
});
