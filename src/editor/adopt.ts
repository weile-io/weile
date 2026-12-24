// Wendet die Schritte aus `lib/liveMerge` im offenen Editor an: Cursor, Scrollstand und „Rückgängig“ bleiben.
import { blockToNode, getNodeById, nodeToBlock, type BlockNoteEditor } from '@blocknote/core';
import { SuggestionMenu } from '@blocknote/core/extensions';
import type { BlockJson } from '../api/types';
import { blockKey } from '../lib/blocks';
import { wordDiff } from '../lib/diff';
import type { Step } from '../lib/liveMerge';
import { loadable } from './loadable';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AnyEditor = BlockNoteEditor<any, any, any>;
type Tr = Parameters<Parameters<AnyEditor['transact']>[0]>[0];
type PmNode = Tr['doc'];

const nodeOf = (editor: AnyEditor, block: BlockJson): PmNode => blockToNode(block as never, editor.pmSchema, editor.schema.styleSchema);

/** `blocks`, wie der Editor sie nach dem Laden zeigt (mit den Vorgaben von BlockNote, siehe auch `loadable`). Was schon so in `live` steht, wird nicht umgerechnet. */
export function asShown(editor: AnyEditor, blocks: BlockJson[], live: BlockJson[]): BlockJson[] {
  const here = new Map<string, BlockJson>();
  const collect = (bs: BlockJson[]) => bs.forEach((b) => (here.set(b.id, b), collect(b.children ?? [])));
  collect(live);
  const shown = (b: BlockJson): BlockJson => {
    const [now, children] = [here.get(b.id), (b.children ?? []).map(shown)];
    if (now && blockKey(now) === blockKey(b)) return { ...now, children };
    const node = nodeOf(editor, loadable([{ ...b, children: [] }])[0]);
    return { ...(nodeToBlock(node, node) as unknown as BlockJson), id: b.id, children };
  };
  return blocks.map(shown);
}

/** Worin sich zwei Inhalte unterscheiden: `[from, to]` im alten, `[start, end]` im neuen; Wort für Wort, wo es geht. */
function hunks(now: PmNode, then: PmNode): { from: number; to: number; start: number; end: number }[] {
  const from = now.content.findDiffStart(then.content);
  if (from === null) return [];
  let { a: to, b: end } = now.content.findDiffEnd(then.content)!;
  const overlap = from - Math.min(to, end);
  if (overlap > 0) [to, end] = [to + overlap, end + overlap];
  const whole = [{ from, to, start: from, end }];
  if (to === from || end === from) return whole;
  // Erwähnungen, Tags usw. zählen als ein Zeichen.
  const [before, after] = [now.textBetween(from, to, null, '\ufffc'), then.textBetween(from, end, null, '\ufffc')];
  if (before === after || before.length !== to - from || after.length !== end - from) return whole;
  const out: typeof whole = [];
  let [i, j] = [from, from];
  for (const { kind, text } of wordDiff(before, after)) {
    const last = out[out.length - 1];
    const next = { from: i, to: kind === 'added' ? i : i + text.length, start: j, end: kind === 'removed' ? j : j + text.length };
    [i, j] = [next.to, next.end];
    if (kind === 'same') continue;
    if (last?.to === next.from && last.end === next.start) Object.assign(last, { to: next.to, end: next.end });
    else out.push(next);
  }
  return out;
}

/** Bringt den Inhalt des Blocks an `at` auf den von `next` und ersetzt nur, was abweicht: So bleibt der Cursor stehen. */
function setContent(tr: Tr, at: number, next: PmNode) {
  const old = tr.doc.nodeAt(at)!;
  if (!old.sameMarkup(next)) tr.setNodeMarkup(at, undefined, next.attrs);
  const [now, then] = [old.firstChild!, next.firstChild!];
  if (now.eq(then)) return;
  if (now.inlineContent && then.inlineContent && then.type.validContent(now.content)) {
    if (!now.sameMarkup(then)) tr.setNodeMarkup(at + 1, then.type, then.attrs);
    // Der zweite Gang holt nach, was bei gleichem Text anders ist (fett, Ziel einer Erwähnung).
    for (let i = 0; i < 2; i++) {
      const found = hunks(tr.doc.nodeAt(at + 1)!, then);
      for (const h of found.reverse()) tr.replace(at + 2 + h.from, at + 2 + h.to, then.slice(h.start, h.end));
    }
  }
  const reached = tr.doc.nodeAt(at + 1)!;
  if (!reached.eq(then)) tr.replaceWith(at + 1, at + 1 + reached.nodeSize, then);
}

const place = (tr: Tr, id: string) => {
  const found = getNodeById(id, tr.doc);
  if (!found) throw new Error(`Block ${id} fehlt im Editor`);
  return { at: found.posBeforeNode, node: found.node };
};

function applyStep(editor: AnyEditor, tr: Tr, step: Step) {
  if (step.kind === 'update') return setContent(tr, place(tr, step.block.id).at, nodeOf(editor, step.block));
  if (step.kind === 'remove') {
    const { at, node } = place(tr, step.id);
    // Eine leere Einrückung gibt es nicht.
    const group = tr.doc.resolve(at);
    return void (group.parent.childCount === 1 && group.depth > 1 ? tr.delete(group.before(), group.after()) : tr.delete(at, at + node.nodeSize));
  }
  if (step.kind === 'insert') {
    const node = nodeOf(editor, step.block);
    if (step.after !== null) {
      const { at, node: before } = place(tr, step.after);
      return void tr.insert(at + before.nodeSize, node);
    }
    if (step.parent === null) return void tr.insert(1, node);
    const { at, node: parent } = place(tr, step.parent);
    const inside = at + 1 + parent.firstChild!.nodeSize;
    return void (parent.childCount > 1 ? tr.insert(inside + 1, node) : tr.insert(inside, editor.pmSchema.nodes.blockGroup.create(null, node)));
  }
  const nodes = step.blocks.length ? step.blocks.map((b) => nodeOf(editor, b)) : [nodeOf(editor, { type: 'paragraph' } as BlockJson)];
  tr.replaceWith(1, 1 + tr.doc.firstChild!.content.size, nodes);
}

/** Block und Stelle darin zu einer Position; `null` außerhalb von Text. */
function spotOf(doc: PmNode, pos: number) {
  const $pos = doc.resolve(pos);
  for (let d = $pos.depth; d > 0; d--) if ($pos.node(d).type.name === 'blockContainer') return { id: $pos.node(d).attrs.id as string, offset: pos - $pos.before(d) };
  return null;
}

type StepMap = Tr['mapping']['maps'][number];

/** Was ein Eintrag für „Rückgängig“ oder „Wiederholen“ ersetzen würde. Kommt an einer leeren Stelle etwas dazu, steht `from` hinter `to`. */
interface Undo {
  from: number;
  to: number;
  /** Diese Enden lagen schon einmal in Ersetztem. */
  lost: [boolean, boolean];
  /** Blöcke, die er zurückbrächte. */
  ids: string[];
  /** Darin steht jetzt Übernommenes. */
  hit?: boolean;
}

/** So verschiebt ProseMirror einen Eintrag: jedes Ende für sich; lagen beide in Ersetztem, entfällt er. */
function through(entries: Undo[], map: StepMap): Undo[] {
  return entries.flatMap((u) => {
    const [from, to] = [map.mapResult(u.from, 1), map.mapResult(u.to, -1)];
    const lost: Undo['lost'] = [u.lost[0] || from.deletedAcross, u.lost[1] || to.deletedAcross];
    return lost[0] && lost[1] ? [] : [{ ...u, from: from.pos, to: to.pos, lost }];
  });
}

let warned = false;

/** Die Einträge in Positionen von jetzt, gelesen aus `prosemirror-history`. */
function undoEntries(editor: AnyEditor): Undo[] {
  const state = editor.prosemirrorState;
  const plugin = state.plugins.find((p) => (p as unknown as { key: string }).key === 'history$');
  type Branch = { items: { forEach(f: (item: { map: StepMap; step?: Tr['steps'][number] }) => void): void } };
  const history = plugin?.getState(state) as { done: Branch; undone: Branch } | undefined;
  if (!history && !warned) {
    warned = true;
    console.error('„Rückgängig“ ist nicht geschützt: prosemirror-history nicht gefunden');
  }
  return [history?.done, history?.undone].flatMap((branch) => {
    let entries: Undo[] = [];
    branch?.items.forEach(({ map, step }) => {
      entries = through(entries, map);
      if (!step) return;
      const ids: string[] = [];
      (step as { slice?: { content: PmNode['content'] } }).slice?.content.descendants((n) => void (n.type.name === 'blockContainer' && ids.push(n.attrs.id as string)));
      step.getMap().forEach((from, to) => void ((to > from || ids.length) && entries.push({ from, to, ids, lost: [false, false] })));
    });
    return entries;
  });
}

/** Die wenigsten ganzen Blöcke, die über `from` und `to` auf beiden Seiten hinausreichen. */
function blocksAround(doc: PmNode, from: number, to: number): [number, number] {
  const [$from, $to] = [doc.resolve(from), doc.resolve(to)];
  for (let d = $from.sharedDepth(to); d > 0; d--) {
    if ($from.node(d).type.name !== 'blockGroup') continue;
    const start = $from.depth > d ? $from.before(d + 1) : from - ($from.nodeBefore?.nodeSize ?? 0);
    const end = $to.depth > d ? $to.after(d + 1) : to + ($to.nodeAfter?.nodeSize ?? 0);
    if (start < from && end > to) return [start, end];
  }
  return [0, doc.content.size];
}

/**
 * Steht Übernommenes in etwas, das „Rückgängig“ als Ganzes ersetzt, nähme es das Übernommene mit; und einen gelöschten Block,
 * der inzwischen wieder da ist, brächte es ein zweites Mal. Die Blöcke dort werden darum durch sich selbst ersetzt: Für
 * ProseMirror ist die eigene Eingabe damit weg, und der Eintrag tut nichts mehr.
 */
function shield(tr: Tr, undo: Undo[], back: ReadonlySet<string>) {
  let entries = undo.map((u) => ({ ...u, hit: u.ids.length > 0 && u.ids.every((id) => back.has(id)) }));
  for (const map of tr.mapping.maps) {
    map.forEach((from, to, start, end) =>
      entries.forEach((u) => {
        if (end > start && (to > from ? from < u.to && to > u.from : from > u.from && from < u.to)) u.hit = true;
      }),
    );
    entries = through(entries, map) as typeof entries;
  }
  for (const { from, to, hit } of entries) {
    if (!hit) continue;
    const [start, end] = blocksAround(tr.doc, Math.min(from, to), Math.max(from, to));
    tr.replaceWith(start, end, tr.doc.slice(start, end).content);
  }
}

/**
 * Alles in einem Zug, ohne Eintrag für „Rückgängig“. Der Cursor bleibt an seiner Textstelle, auch in einem verschobenen
 * Block; steht der Block nicht mehr da, rückt er daneben.
 */
export function applySteps(editor: AnyEditor, steps: Step[]) {
  const undo = undoEntries(editor);
  const inserted = steps.flatMap((s) => (s.kind === 'replaceAll' ? s.blocks : s.kind === 'insert' ? [s.block] : []));
  const back = new Set(allIds(inserted));
  editor.transact((tr) => {
    // Einen ausgewählten Block oder Zellen verschiebt ProseMirror von sich aus, solange es sie gibt.
    const selection = tr.selection as Tr['selection'] & { $cursor?: unknown };
    const spots = '$cursor' in selection ? [spotOf(tr.doc, selection.anchor), spotOf(tr.doc, selection.head)] : [];
    steps.forEach((s) => applyStep(editor, tr, s));
    type Class = { create(doc: PmNode, anchor: number, head: number): Tr['selection']; fromJSON(doc: PmNode, json: unknown): Tr['selection'] };
    if (spots.some((s) => s && back.has(s.id))) {
      const [anchor, head] = spots.map((s) => {
        const found = s && getNodeById(s.id, tr.doc);
        return found?.node.firstChild?.isTextblock ? found.posBeforeNode + Math.min(s!.offset, 2 + found.node.firstChild.content.size) : null;
      });
      if (anchor !== null && head !== null) tr.setSelection((selection.constructor as unknown as Class).create(tr.doc, anchor, head));
    }
    const shown = tr.selection;
    const at = shown.toJSON();
    const count = tr.steps.length;
    shield(tr, undo, back);
    if (tr.steps.length > count) tr.setSelection((shown.constructor as unknown as Class).fromJSON(tr.doc, at));
    tr.setMeta('addToHistory', false);
  });
}

const allIds = (blocks: BlockJson[]): string[] => blocks.flatMap((b) => [b.id, ...allIds(b.children ?? [])]);

/**
 * Bringt „Rückgängig“ mehrere Blöcke zurück, von denen einer inzwischen wieder dasteht, gäbe es ihn doppelt, und die Bibliothek
 * lehnte jede Speicherung ab. Der eigene bekommt eine neue ID: Beide sind zu sehen. `isKnown`: der Inhalt, zu dem die ID gehört.
 */
export function renameDoubles(editor: AnyEditor, isKnown: (b: BlockJson) => boolean) {
  const seen = new Set<string>();
  const twice = new Set(allIds(editor.document as unknown as BlockJson[]).filter((id) => seen.size === seen.add(id).size));
  if (!twice.size) return;
  editor.transact((tr) => {
    const places = new Map<string, { at: number; known: boolean }[]>();
    tr.doc.descendants((node, at) => {
      const id = node.attrs.id as string;
      if (node.type.name !== 'blockContainer' || !twice.has(id)) return;
      const known = isKnown(nodeToBlock(node, node) as unknown as BlockJson);
      places.set(id, [...(places.get(id) ?? []), { at, known }]);
    });
    places.forEach((list) => {
      const stays = list.find((x) => x.known) ?? list[0];
      const fresh = () => nodeOf(editor, { type: 'paragraph' } as BlockJson).attrs.id as string;
      list.forEach((x) => x !== stays && tr.setNodeAttribute(x.at, 'id', fresh()));
    });
    tr.setMeta('addToHistory', false);
  });
}

/**
 * Ändert Inhalt und Eigenschaften eines Blocks als eigene Eingabe. Anders als `updateBlock` ersetzt das nur, was abweicht:
 * „Rückgängig“ nimmt dann nicht mit, was inzwischen von einem anderen Gerät in den Block kam.
 */
export function editBlock(editor: AnyEditor, block: BlockJson) {
  editor.transact((tr) => setContent(tr, place(tr, block.id).at, nodeOf(editor, { ...block, children: [] })));
}

/**
 * Führt `change` aus; der oberste sichtbare Block, der danach noch da ist, bleibt an seiner Stelle, oder `first`, wenn er
 * zu sehen ist.
 */
export function holdScroll(root: HTMLElement | undefined, change: () => void, first?: string) {
  if (!root) return change();
  const find = () => {
    let el = root.parentElement;
    while (el && !(/auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight)) el = el.parentElement;
    return el ?? document.scrollingElement;
  };
  const scroller = find();
  // Darüber liegt im Fenster die Kopfzeile.
  const edge = scroller === document.scrollingElement ? 64 : (scroller?.getBoundingClientRect().top ?? 0);
  const visible: { id: string; top: number }[] = [];
  for (const el of root.querySelectorAll<HTMLElement>('.bn-block[data-id]')) {
    const r = (el.firstElementChild ?? el).getBoundingClientRect();
    if (r.bottom > edge && r.top < window.innerHeight) visible.push({ id: el.dataset.id!, top: r.top });
    else if (visible.length) break;
  }
  visible.sort((a, b) => Number(b.id === first) - Number(a.id === first));
  change();
  for (const { id, top } of visible) {
    const el = root.querySelector(`.bn-block[data-id="${CSS.escape(id)}"]`);
    if (!el) continue;
    const by = (el.firstElementChild ?? el).getBoundingClientRect().top - top;
    if (by) (find() ?? scroller)!.scrollTop += by; // passte vorher alles, blättert erst jetzt etwas
    return;
  }
}

/** Merkt sich, ob gerade etwas gezogen wird. */
export function watchDrag(): { active: () => boolean; stop: () => void } {
  const off = new AbortController();
  let active = false;
  const on = (type: 'dragstart' | 'dragend' | 'pointermove' | 'pointerdown', f: (e: Event) => void) =>
    window.addEventListener(type, f, { capture: true, signal: off.signal });
  on('dragstart', () => (active = true));
  on('dragend', () => (active = false));
  // Verschwindet das gezogene Element, kommt kein `dragend`. Während des Ziehens meldet der Browser keine Zeigerbewegung.
  on('pointermove', (e) => (e as PointerEvent).buttons === 0 && (active = false));
  on('pointerdown', () => (active = false));
  return { active: () => active, stop: () => off.abort() };
}

/**
 * Läuft etwas, das eine Übernahme zerstört? Gezogenes fügt beim Loslassen seinen alten Stand ein; Menüs und Eingabefelder
 * hängen an ihrem Block und gehen zu.
 */
export const isBusy = (editor: AnyEditor, dragging: boolean): boolean =>
  dragging ||
  !!editor.prosemirrorView?.composing ||
  // Nach jedem „:“ wartet BlockNote unsichtbar auf den Namen eines Emojis: Nur ein Menü, das zu sehen ist, zählt.
  (!!editor.getExtension(SuggestionMenu)?.shown() && document.getElementById('bn-suggestion-menu') !== null) ||
  document.querySelector('.bn-menu-dropdown, .bn-popover-content, .bn-panel, .wl-popover--due') !== null;
