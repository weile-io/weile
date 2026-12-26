import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { toMarkdown } from '../editor/exportAll';
import { cardPosition, cardsOf, cardText, edgesOf, newEdge, noteCard, textCard } from '../lib/canvas';
import { buildExportFiles } from '../lib/export';
import { ADOPT_PAUSE_MS } from '../lib/pendingSaves';
import { SAVE_DELAY_MS } from '../editor/useSaving';
import { foreign, pass, setText, stubLayout, type MemoryApi } from '../test/editor';
import { CONTEXT_REFRESH_DELAY_MS, DocumentView } from './DocumentView';

const NOW = new Date(2026, 11, 6, 14, 0).getTime();
const card = (id: string, x = 0, y = 0): BlockJson => ({ ...textCard({ x, y }, id), id });
const edge = (id: string, from: string, to: string): BlockJson => ({ ...newEdge(from, to), id });

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers({ now: NOW, toFake: ['setTimeout', 'clearTimeout', 'Date', 'performance'] });
  stubLayout();
  api = createMemoryApi(() => Date.now());
});
afterEach(() => vi.useRealTimers());

async function open(blocks: BlockJson[] = []) {
  const { id } = await api.createCanvas('Europe/Berlin');
  if (blocks.length) await api.saveDocument(id, blocks);
  await import('../editor/CanvasEditor');
  const errors: string[] = [];
  const nothing = () => {};
  const view = render(
    <DocumentView api={api} id={id} now={() => Date.now()} theme="light" onOpen={nothing} onOpenPerson={nothing} onTrashed={nothing} onError={(m) => errors.push(m)} hideSidebar />,
  );
  await pass(50);
  const saved = async () => (await api.getDocument(id)).blocks;
  return { id, view, errors, saved };
}
const cardEl = (id: string) => document.querySelector<HTMLElement>(`[data-card="${id}"]`)!;
const canvas = () => screen.getByRole('application', { name: 'Canvas' });
const field = () => screen.getByLabelText<HTMLTextAreaElement>('Text der Karte');
const key = (el: Element, k: string, init = {}) => fireEvent.keyDown(el, { key: k, ...init });
const settle = () => pass(SAVE_DELAY_MS + ADOPT_PAUSE_MS + CONTEXT_REFRESH_DELAY_MS);

describe('Canvas', () => {
  it('eine neue Karte wird beschrieben, gespeichert und mit einer anderen verbunden', async () => {
    const { saved } = await open([card('Ziel', 400)]);
    fireEvent.click(screen.getByRole('button', { name: '+ Karte' }));
    fireEvent.change(field(), { target: { value: 'Start' } });
    key(field(), 'Escape');
    fireEvent.click(screen.getByRole('button', { name: 'Pfeil ziehen' }));
    fireEvent.pointerDown(cardEl('Ziel'));
    await settle();
    const blocks = await saved();
    expect(cardsOf(blocks).map(cardText)).toEqual(['Ziel', 'Start']);
    expect(edgesOf(blocks)).toHaveLength(1);
    expect(screen.getByRole('img', { name: 'Pfeil von „Start“ zu „Ziel“' })).toBeInTheDocument();
  });

  it('eine neue Karte ohne Text verschwindet wieder', async () => {
    const { saved } = await open([card('a')]);
    fireEvent.click(screen.getByRole('button', { name: '+ Karte' }));
    key(field(), 'Escape');
    await settle();
    expect((await saved()).map((b) => b.id)).toEqual(['a']);
  });

  it('Entf löscht die Karte samt Pfeilen, „Rückgängig“ holt sie zurück', async () => {
    const start = [card('a'), card('b', 300), edge('1', 'a', 'b')];
    const { saved } = await open(start);
    fireEvent.pointerDown(cardEl('b'));
    fireEvent.pointerUp(cardEl('b'));
    key(cardEl('b'), 'Delete');
    await settle();
    expect((await saved()).map((b) => b.id)).toEqual(['a']);
    key(canvas(), 'z', { ctrlKey: true });
    await settle();
    expect(await saved()).toEqual(start);
    key(canvas(), 'z', { ctrlKey: true, shiftKey: true });
    await settle();
    expect((await saved()).map((b) => b.id)).toEqual(['a']);
  });

  it('Pfeiltasten verschieben, zusammen ein Schritt für „Rückgängig“', async () => {
    const { saved } = await open([card('a')]);
    fireEvent.pointerDown(cardEl('a'));
    fireEvent.pointerUp(cardEl('a'));
    key(cardEl('a'), 'ArrowRight');
    key(cardEl('a'), 'ArrowDown', { shiftKey: true });
    await settle();
    expect(cardPosition((await saved())[0])).toEqual({ x: 10, y: 50 });
    key(cardEl('a'), 'z', { ctrlKey: true });
    await settle();
    expect(cardPosition((await saved())[0])).toEqual({ x: 0, y: 0 });
  });

  it('was ein anderes Gerät ändert, erscheint; eigene Eingaben bleiben', async () => {
    const { id, saved } = await open([card('a'), card('b', 300)]);
    fireEvent.doubleClick(cardEl('a'));
    fireEvent.change(field(), { target: { value: 'meins' } });
    await foreign(api, id, (blocks) => {
      setText(blocks, 'b', 'von drüben');
      blocks[0].props = { pos: { x: 0, y: 500 } };
      return [...blocks, card('c', 600)];
    });
    await settle();
    expect(field().value).toBe('meins');
    expect(cardEl('b')).toHaveTextContent('von drüben');
    expect(cardEl('c')).toBeInTheDocument();
    const [a] = await saved();
    expect([cardText(a), cardPosition(a)]).toEqual(['meins', { x: 0, y: 500 }]);
    expect(await api.syncConflicts(id)).toEqual([]);
  });

  it('„Rückgängig“ lässt stehen, was seither ein anderes Gerät geändert hat', async () => {
    const { id, saved } = await open([card('a')]);
    fireEvent.doubleClick(cardEl('a'));
    fireEvent.change(field(), { target: { value: 'meins' } });
    key(field(), 'Escape');
    await settle();
    await foreign(api, id, (blocks) => setText(blocks, 'a', 'von drüben'));
    await settle();
    key(canvas(), 'z', { ctrlKey: true });
    await settle();
    expect(cardText((await saved())[0])).toBe('von drüben');
  });

  it('beide verschieben dieselbe Karte: keine Frage; beide schreiben hinein: eine Frage an der Karte', async () => {
    const { id } = await open([card('a')]);
    const move = async (x: number, text?: string) => {
      const { blocks, heads } = await api.getDocument(id);
      await act(async () => {
        api.testing.foreignEdit(id, blocks.map((b) => ({ ...b, props: { pos: { x: 900, y: 0 } }, ...(text && { content: [{ type: 'text', text: 'drüben', styles: {} }] }) })));
        await api.saveDocument(id, blocks.map((b) => ({ ...b, props: { pos: { x, y: 0 } }, ...(text && { content: [{ type: 'text', text, styles: {} }] }) })), {
          meta: heads.meta,
          structure: null,
          removed: [],
          edited: [{ id: 'a', before: blocks[0], heads: heads.blocks.a }],
        });
      });
    };
    await move(100);
    expect(await api.syncConflicts(id)).toEqual([]);
    await move(200, 'hier');
    expect(await api.syncConflicts(id)).toHaveLength(1);
    await foreign(api, id, (blocks) => [...blocks, card('b', 400)]);
    await settle();
    expect(within(cardEl('a')).getByRole('button', { name: 'Karte: Fassung wählen' })).toBeInTheDocument();
  });

  it('heißt überall Canvas, lässt sich nicht umwandeln und zeigt frühere Stände nur an', async () => {
    const { id, saved } = await open([card('a')]);
    expect(screen.getByText('Canvas', { selector: '.wl-kind' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Weitere Aktionen für dieses Dokument' }));
    expect(screen.queryByRole('menuitem', { name: /umwandeln/ })).toBeNull();
    await expect(api.setKind(id, 'note')).rejects.toThrow(/umwandeln/);
    await expect(api.appendBlocks(id, [])).rejects.toThrow(/anhängen/);
    await pass(1000);
    await api.saveDocument(id, [card('b')]);
    fireEvent.click(screen.getByRole('button', { name: 'Historie' }));
    await pass(50);
    fireEvent.change(screen.getByRole('slider'), { target: { value: '0' } });
    await pass(50);
    expect(canvas()).toHaveClass('wl-canvas--readonly');
    expect(screen.queryByRole('button', { name: '+ Karte' })).toBeNull();
    key(cardEl('a'), 'Delete');
    await settle();
    expect((await saved()).map((b) => b.id)).toEqual(['b']);
  });

  it('nach dem Schließen ist auch das zuletzt Geschriebene gespeichert', async () => {
    const { view, saved } = await open([card('a')]);
    fireEvent.doubleClick(cardEl('a'));
    fireEvent.change(field(), { target: { value: 'gerade noch' } });
    view.unmount();
    await pass(50);
    expect(cardText((await saved())[0])).toBe('gerade noch');
  });
});

it('Export: Karten und Pfeile als Listen', async () => {
  const note = await api.createDocument('Europe/Berlin');
  await api.setTitle(note.id, 'Telefonat');
  const { id } = await api.createCanvas('Europe/Berlin');
  await api.saveDocument(id, [card('unten', 0, 300), card('oben'), { ...noteCard({ x: 300, y: 0 }, note.id), id: 'n' }, edge('1', 'oben', 'n'), edge('2', 'oben', 'weg')]);
  const [, file] = buildExportFiles([await api.getDocument(note.id), await api.getDocument(id)], toMarkdown);
  expect(file.markdown).toContain('kind: "canvas"');
  expect(file.markdown).toMatch(/\* oben\n+\* \[\[[^\]]*\|Telefonat\]\]\n+\* unten\n+## Pfeile\n+\* oben → \[\[[^\]]*\|Telefonat\]\]\n*$/);
});
