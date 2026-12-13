import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { withRemovedBlocks } from '../lib/blocks';

// Editor-Attrappe: Blöcke als verschachtelte Liste mit Markierungen.
vi.mock('../editor/Editor', () => {
  const Tree = ({ blocks, highlight, removed }: { blocks: BlockJson[]; highlight: string[]; removed: string[] }) => (
    <ul>
      {blocks.map((b) => (
        <li key={b.id} data-changed={String(highlight.includes(b.id))} data-removed={String(removed.includes(b.id))}>
          {(b.content as { text?: string }[])[0]?.text}
          {b.children.length > 0 && <Tree blocks={b.children} highlight={highlight} removed={removed} />}
        </li>
      ))}
    </ul>
  );
  return {
    Editor: (props: { initialBlocks: BlockJson[]; editable?: boolean; highlight?: string[]; removed?: string[] }) => (
      <div data-testid="editor" data-editable={String(props.editable ?? true)}>
        <Tree blocks={props.initialBlocks} highlight={props.highlight ?? []} removed={props.removed ?? []} />
      </div>
    ),
  };
});

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const MIN = 60_000;
const p = (id: string, children: BlockJson[] = []): BlockJson => ({
  id,
  type: 'paragraph',
  props: {},
  content: [{ type: 'text', text: id, styles: {} }],
  children,
});
/** Baum als kompakte Zeichenkette: a(b,c),d */
const shape = (bs: BlockJson[]): string => bs.map((b) => b.id + (b.children.length ? `(${shape(b.children)})` : '')).join(',');

describe('withRemovedBlocks', () => {
  it('ohne Entferntes: unverändert', () => {
    const cur = [p('a', [p('b')]), p('c')];
    expect(withRemovedBlocks(cur, cur)).toEqual({ blocks: cur, removed: [] });
    expect(withRemovedBlocks([], cur).removed).toEqual([]);
  });

  it('setzt Entferntes hinter den letzten vorhandenen Vorgänger bzw. an den Anfang', () => {
    const before = [p('x'), p('a'), p('y'), p('z'), p('b')];
    const r = withRemovedBlocks(before, [p('a'), p('b')]);
    expect(shape(r.blocks)).toBe('x,a,y,z,b');
    expect(r.removed).toEqual(['x', 'y', 'z']);
  });

  it('verschachtelt: entferntes Kind im erhaltenen Eltern, entfernter Eltern mit seinen Kindern', () => {
    const before = [p('a', [p('k1'), p('k2')]), p('e', [p('f', [p('g')])]), p('z')];
    const r = withRemovedBlocks(before, [p('a', [p('k2')]), p('z')]);
    expect(shape(r.blocks)).toBe('a(k1,k2),e(f(g)),z');
    expect(r.removed.sort()).toEqual(['e', 'f', 'g', 'k1']);
  });

  it('verschobene Kinder eines entfernten Blocks werden nicht verdoppelt', () => {
    const before = [p('e', [p('k'), p('weg')]), p('z')];
    const r = withRemovedBlocks(before, [p('z', [p('k')])]);
    expect(shape(r.blocks)).toBe('e(weg),z(k)');
    expect(r.removed).toEqual(['e', 'weg']);
  });

  it('Vorgänger verschoben: Entferntes landet am Anfang der Liste, nichts geht verloren', () => {
    const before = [p('a'), p('weg'), p('b')];
    const r = withRemovedBlocks(before, [p('b', [p('a')])]);
    expect(shape(r.blocks)).toBe('weg,b(a)');
  });

  it('verändert die Eingaben nicht', () => {
    const before = [p('a', [p('k')])];
    const cur = [p('a')];
    withRemovedBlocks(before, cur);
    expect(shape(cur)).toBe('a');
    expect(shape(before)).toBe('a(k)');
  });
});

describe('Historie: entfernte Blöcke im früheren Stand', () => {
  it('zeigt entfernte Blöcke durchgestrichen an ihrer Stelle und zählt sie', async () => {
    let t = BASE;
    const api = createMemoryApi(() => t);
    const id = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.setTitle(id, 'Protokoll');
    await api.saveDocument(id, [p('eins'), p('zwei', [p('kind')]), p('drei')]);
    t += MIN;
    await api.saveDocument(id, [p('eins'), { ...p('drei'), content: [{ type: 'text', text: 'drei neu', styles: {} }] }]);
    t += MIN;
    await api.saveDocument(id, [p('eins'), p('drei'), p('vier')]);
    t += MIN;

    render(<App api={api} now={() => t} />);
    fireEvent.click(await screen.findByRole('button', { name: /Protokoll/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Historie' }));
    const slider = await screen.findByRole('slider');
    fireEvent.change(slider, { target: { value: '1' } }); // zweiter Stand: „zwei“ samt Kind entfernt

    const editor = () => screen.getByTestId('editor');
    await waitFor(() => expect(editor()).toHaveAttribute('data-editable', 'false'));
    const item = (text: string) => within(editor()).getByText(text).closest('li')!;
    await waitFor(() => expect(item('zwei')).toHaveAttribute('data-removed', 'true'));
    expect(item('kind')).toHaveAttribute('data-removed', 'true');
    expect(item('drei neu')).toHaveAttribute('data-changed', 'true');
    expect(item('eins')).toHaveAttribute('data-removed', 'false');
    // Reihenfolge: an der alten Stelle zwischen „eins“ und „drei“.
    expect(within(editor()).getAllByRole('listitem').map((li) => li.firstChild?.textContent)).toEqual(['eins', 'zwei', 'kind', 'drei neu']);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('1 Block neu oder geändert');
    expect(status).toHaveTextContent('2 Blöcke entfernt');

    // Erster Stand: nichts entfernt, keine Entfernt-Angabe.
    fireEvent.change(slider, { target: { value: '0' } });
    await waitFor(() => expect(within(screen.getByTestId('editor')).getByText('zwei').closest('li')).toHaveAttribute('data-removed', 'false'));
    expect(screen.getByRole('status')).not.toHaveTextContent(/entfernt/);
    expect(screen.getByRole('status')).toHaveTextContent('4 Blöcke neu oder geändert');
  });

  it('„Diesen Stand wiederherstellen“ bringt die Geister nicht als echte Blöcke zurück', async () => {
    let t = BASE;
    const api = createMemoryApi(() => t);
    const id = (await api.createDocument('Europe/Berlin', BASE)).id;
    await api.setTitle(id, 'Protokoll');
    await api.saveDocument(id, [p('eins'), p('zwei')]);
    t += MIN;
    await api.saveDocument(id, [p('eins')]);
    t += MIN;
    await api.saveDocument(id, [p('eins'), p('drei')]);
    t += MIN;
    render(<App api={api} now={() => t} />);
    fireEvent.click(await screen.findByRole('button', { name: /Protokoll/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Historie' }));
    fireEvent.change(await screen.findByRole('slider'), { target: { value: '1' } });
    await waitFor(() => expect(within(screen.getByTestId('editor')).getByText('zwei').closest('li')).toHaveAttribute('data-removed', 'true'));
    fireEvent.click(screen.getByRole('button', { name: 'Diesen Stand wiederherstellen' }));
    await waitFor(() => expect(screen.queryByRole('slider')).toBeNull());
    expect(shape((await api.getDocument(id)).blocks)).toBe('eins');
  });
});
