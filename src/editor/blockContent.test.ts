// Was in einem Block stehen kann, steht dreimal: im Kern (`blocks::fits`), hier (`lib/blockContent`) und im Editor. Kommt eine
// Block-Art dazu und fehlt irgendwo, fällt es hier oder in blocks.rs auf.
import file from '../../testdata/block_content.json';
import type { BlockJson } from '../api/types';
import { BLOCK_CONTENT, fits, INLINE_TYPES } from '../lib/blockContent';
import { isLoadable, loadable } from './loadable';
import { schema } from './schema';

const block = (type: string, content: unknown): BlockJson => ({ id: 'x', type, props: {}, content, children: [] });

describe('Inhalt je Block-Art', () => {
  it('Editor, In-Memory-API und testdata kennen dieselben Arten', () => {
    const specs = Object.entries(schema.blockSpecs).map(([type, s]) => [type, (s as { config: { content: string } }).config.content]);
    expect(Object.fromEntries(specs)).toEqual(file.blocks);
    expect(BLOCK_CONTENT).toEqual({ ...file.blocks, ...file.canvas });
    expect(Object.keys(schema.inlineContentSpecs).sort()).toEqual([...file.inline].sort());
    expect(INLINE_TYPES).toEqual(file.inline);
  });

  it.each(Object.entries(file.blocks))('%s', (type, kind) => {
    for (const c of file.contents) {
      const fit = (c.fits as string[]).includes(kind);
      expect([c.name, fits(type, c.content)]).toEqual([c.name, fit]);
      // Zwei Inhalte lädt der Editor, obwohl sie nicht passen: Einen fehlenden zeigt er leer, fette Schrift in Code ohne Fett.
      const loads = fit || (c.name === 'nichts' && kind !== 'table') || (c.name === 'leer' && kind === 'none') || (c.name === 'fetter Text' && kind === 'plain');
      expect([c.name, isLoadable(block(type, c.content))]).toEqual([c.name, loads]);
    }
  });
});

describe('Was nicht zu laden ist, erscheint als Absatz', () => {
  const text = (s: string) => [{ type: 'text', text: s, styles: {} }];
  const tag = { type: 'tag', props: { name: 'moos' } };
  it.each([
    ['Text in einer Tabelle', 'table', text('Brot'), text('Brot')],
    ['Tag in Code', 'codeBlock', [...text('Brot '), tag], [...text('Brot '), tag]],
    ['Tabelle in einem Absatz', 'paragraph', { type: 'tableContent', rows: [{ cells: [text('a'), text('b')] }, { cells: [text('c')] }] }, text('a | b\nc')],
    ['unbekannte Art', 'ausDerZukunft', text('Brot'), text('Brot')],
    ['unbekanntes Element', 'heading', [...text('Brot'), { type: 'ausDerZukunft', content: text('!') }], text('Brot!')],
    ['Zeichenkette in einer Tabelle', 'table', 'Brot', text('Brot')],
    ['leere Tabelle', 'table', null, []],
  ])('%s', (_, type, content, shown) => {
    const before = [{ ...block(type, content), children: [{ ...block('divider', text('Kind')), id: 'y' }] }];
    const kept = structuredClone(before);
    expect(loadable(before)).toEqual([{ id: 'x', type: 'paragraph', props: {}, content: shown, children: [{ id: 'y', type: 'paragraph', props: {}, content: text('Kind'), children: [] }] }]);
    expect(before).toEqual(kept);
    expect(loadable(before).every(isLoadable)).toBe(true);
  });

  it('alles andere bleibt, wie es ist', () => {
    const fine = [block('paragraph', null), block('paragraph', 'Text'), block('image', undefined)];
    expect(loadable(fine)).toEqual(fine);
  });
});
