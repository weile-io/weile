// Der echte Editor in jsdom: öffnen, tippen, Zeit vergehen lassen. Mit `vi.useFakeTimers()` zu benutzen.
import { act, render } from '@testing-library/react';
import { vi } from 'vitest';
import type { createMemoryApi } from '../api/memory';
import type { BlockJson, WeileApi } from '../api/types';
import { DocumentView } from '../views/DocumentView';

export type MemoryApi = ReturnType<typeof createMemoryApi>;

/** Was jsdom fehlt und BlockNote oder ProseMirror beim Anzeigen aufrufen. */
export function stubLayout() {
  const rect = () => ({ x: 0, y: 0, left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON: () => ({}) }) as DOMRect;
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }));
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect = rect;
  document.elementFromPoint = () => null;
}

export const p = (id: string, text = id, ...children: BlockJson[]): BlockJson => ({
  id,
  type: 'paragraph',
  props: { backgroundColor: 'default', textColor: 'default', textAlignment: 'left' },
  content: text ? [{ type: 'text', text, styles: {} }] : [],
  children,
});
export const task = (id: string, text = id, checked = false): BlockJson => ({ ...p(id, text), type: 'checkListItem', props: { ...p(id).props, checked } });

export const textOf = (b: BlockJson | undefined) => ((b?.content ?? []) as { text?: string }[]).map((c) => c.text ?? '').join('');

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Any = any;

/** Der bearbeitbare Editor von BlockNote in `root`. */
export function editorIn(root: ParentNode = document) {
  const dom = root.querySelector('.wl-editor .bn-editor') as Any;
  if (!dom) throw new Error('Kein Editor');
  const bn = dom.editor.state.schema.cached.blockNoteEditor as Any;
  const view = dom.editor.view as Any;
  const range = (id: string) => {
    let at = -1;
    let size = 0;
    view.state.doc.descendants((n: Any, pos: number) => {
      if (n.type.name === 'blockContainer' && n.attrs.id === id) [at, size] = [pos + 2, n.firstChild.content.size];
    });
    if (at < 0) throw new Error(`Block ${id} fehlt`);
    return { from: at, to: at + size };
  };
  return {
    bn,
    view,
    dom: dom as HTMLElement,
    blocks: () => bn.document as BlockJson[],
    ids: () => (bn.document as BlockJson[]).map((b) => b.id),
    text: (id: string) => textOf(bn.getBlock(id)),
    /** Cursor in `id`, `offset` Zeichen vom Ende. */
    cursor: (id: string, offset = 0) => act(() => bn._tiptapEditor.commands.setTextSelection(range(id).to - offset)),
    where: () => {
      const { block } = bn.getTextCursorPosition();
      return { id: block.id as string, offset: view.state.selection.head - range(block.id).from };
    },
    /** Tippen, wo der Cursor steht. */
    type: (text: string) => act(() => view.dispatch(view.state.tr.insertText(text))),
    undo: () => act(() => void bn.undo()),
    redo: () => act(() => void bn.redo()),
    /** Eine Taste, die der Editor selbst behandelt; `false`: Er überlässt sie dem Browser. */
    key: (key: string, init: KeyboardEventInit = {}) => {
      const event = new KeyboardEvent('keydown', { key, code: key, keyCode: { Enter: 13, Backspace: 8, Tab: 9 }[key] ?? 0, bubbles: true, cancelable: true, ...init });
      act(() => void dom.dispatchEvent(event));
      return event.defaultPrevented;
    },
    act: (f: (bn: Any) => void) => act(() => f(bn)),
  };
}

export const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

/** Öffnet die Notiz und wartet, bis der Editor da ist. */
export async function openNote(api: WeileApi, id: string, props: Partial<Parameters<typeof DocumentView>[0]> = {}) {
  await import('../editor/Editor');
  const errors: string[] = [];
  const nothing = () => {};
  const all = { api, id, now: () => Date.now(), theme: 'light' as const, onOpen: nothing, onOpenPerson: nothing, onTrashed: nothing, onError: (m: string) => errors.push(m), hideSidebar: true, ...props };
  const view = render(<DocumentView {...all} />);
  await pass(50);
  return { ...view, props: all, errors, editor: () => editorIn(view.container) };
}

/** Eine neue Notiz mit diesen Blöcken. */
export async function note(api: MemoryApi, blocks: BlockJson[], title = '') {
  const { id } = await api.createDocument('Europe/Berlin');
  if (title) await api.setTitle(id, title);
  if (blocks.length) await api.saveDocument(id, blocks);
  return id;
}

/** Den gespeicherten Stand wie auf einem anderen Gerät ändern. */
export async function foreign(api: MemoryApi, id: string, change: (blocks: BlockJson[]) => BlockJson[] | void, device?: string) {
  const { blocks } = await api.getDocument(id);
  const next = change(blocks) ?? blocks;
  await act(async () => api.testing.foreignEdit(id, next, device));
}
export const setText = (blocks: BlockJson[], id: string, text: string) => {
  blocks.find((b) => b.id === id)!.content = [{ type: 'text', text, styles: {} }];
};
