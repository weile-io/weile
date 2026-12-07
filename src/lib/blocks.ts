import type { BlockJson, DueInput } from '../api/types';

export interface Extracted {
  text: string;
  links: string[];
  tags: string[];
}

export function normalizeTag(raw: string): string {
  return raw.trim().replace(/^#+/, '').trim().toLowerCase();
}

/**
 * Liest Text, Dokument-Links und Tags aus Blöcken (inkl. Kindern).
 * Entspricht `blocks::extract` im Rust-Kern; wird von der In-Memory-API genutzt.
 */
export function extractBlocks(blocks: BlockJson[]): Extracted {
  const parts: string[] = [];
  const links = new Set<string>();
  const tags = new Set<string>();
  const walk = (v: unknown): void => {
    if (Array.isArray(v)) {
      v.forEach(walk);
    } else if (v && typeof v === 'object') {
      const o = v as Record<string, unknown>;
      const props = (o.props ?? {}) as Record<string, unknown>;
      if (o.type === 'text' && typeof o.text === 'string') parts.push(o.text);
      else if (o.type === 'docLink' && typeof props.documentId === 'string' && props.documentId) links.add(props.documentId);
      else if (o.type === 'tag' && typeof props.name === 'string') {
        const t = normalizeTag(props.name);
        if (t) {
          tags.add(t);
          parts.push('#' + t);
        }
      } else if (o.type !== 'due') Object.values(o).forEach(walk);
    }
  };
  const visit = (bs: BlockJson[]) =>
    bs.forEach((b) => {
      walk(b.content);
      visit(b.children ?? []);
    });
  visit(blocks);
  return { text: parts.join(' ').split(/\s+/).filter(Boolean).join(' '), links: [...links], tags: [...tags].sort() };
}

/** BlockNote-Typ der Checklisten-Einträge; jeder davon ist eine Aufgabe. */
export const TASK_TYPE = 'checkListItem';

export interface TaskBlock {
  blockId: string;
  text: string;
  checked: boolean;
  dueAt: number | null;
  dueAllDay: boolean;
}

/** Früheste Fälligkeit (`due`-Element mit `props.at > 0`) im Inhalt eines Blocks. Rust: `blocks::extract`. */
export function dueOf(content: unknown): { at: number; allDay: boolean } | null {
  if (!Array.isArray(content)) return null;
  let best: { at: number; allDay: boolean } | null = null;
  for (const item of content as { type?: string; props?: Record<string, unknown> }[]) {
    const at = Number(item?.props?.at);
    if (item?.type === 'due' && at > 0 && (!best || at < best.at)) best = { at, allDay: item.props?.allDay === true };
  }
  return best;
}

/** Alle Checklisten-Blöcke in Dokument-Reihenfolge (Text ohne Kinder). Entspricht der Tabelle `tasks` im Rust-Kern. */
export function findTasks(blocks: BlockJson[], out: TaskBlock[] = []): TaskBlock[] {
  blocks.forEach((b) => {
    if (b.type === TASK_TYPE) {
      const due = dueOf(b.content);
      out.push({
        blockId: b.id,
        text: extractBlocks([{ ...b, children: [] }]).text,
        checked: b.props?.checked === true,
        dueAt: due?.at ?? null,
        dueAllDay: due?.allDay ?? false,
      });
    }
    findTasks(b.children ?? [], out);
  });
  return out;
}

/** Kopie der Blöcke, in der die Aufgabe `blockId` abgehakt bzw. wieder geöffnet ist; `null`, wenn es sie nicht gibt. */
export function withTaskChecked(blocks: BlockJson[], blockId: string, checked: boolean): BlockJson[] | null {
  let found = false;
  const map = (bs: BlockJson[]): BlockJson[] =>
    bs.map((b) => {
      if (b.id === blockId && b.type === TASK_TYPE) {
        found = true;
        return { ...b, props: { ...b.props, checked } };
      }
      return { ...b, children: map(b.children ?? []) };
    });
  const next = map(blocks);
  return found ? next : null;
}

/** Inhalt mit ersetzter bzw. entfernter Fälligkeit (Rust: `blocks::replace_due`). */
export function replaceDue(content: unknown, due: DueInput | null): unknown[] {
  const items = (Array.isArray(content) ? [...content] : []).filter((i) => (i as { type?: string })?.type !== 'due') as Record<string, unknown>[];
  while (items.length && typeof items[items.length - 1].text === 'string') {
    const last = items[items.length - 1];
    const trimmed = (last.text as string).trimEnd();
    if (trimmed) {
      items[items.length - 1] = { ...last, text: trimmed };
      break;
    }
    items.pop();
  }
  if (due) {
    if (items.length) items.push({ type: 'text', text: ' ', styles: {} });
    items.push({ type: 'due', props: { at: due.at, allDay: due.allDay, tz: due.tz } });
  }
  return items;
}

/** Kopie der Blöcke mit neuer Fälligkeit für die Aufgabe `blockId`; `null`, wenn es sie nicht gibt. */
export function withTaskDue(blocks: BlockJson[], blockId: string, due: DueInput | null): BlockJson[] | null {
  let found = false;
  const map = (bs: BlockJson[]): BlockJson[] =>
    bs.map((b) => {
      if (b.id === blockId && b.type === TASK_TYPE) {
        found = true;
        return { ...b, content: replaceDue(b.content, due) };
      }
      return { ...b, children: map(b.children ?? []) };
    });
  const next = map(blocks);
  return found ? next : null;
}

/** Inhalt je Block-ID (ohne Kinder), für Vergleiche zwischen zwei Ständen. */
function contentById(blocks: BlockJson[], out = new Map<string, string>()): Map<string, string> {
  blocks.forEach((b) => {
    const { children, ...own } = b;
    out.set(b.id, JSON.stringify(own));
    contentById(children ?? [], out);
  });
  return out;
}

/** IDs der Blöcke in `current`, die gegenüber `previous` neu sind oder sich inhaltlich geändert haben. */
export function changedBlockIds(previous: BlockJson[], current: BlockJson[]): string[] {
  const before = contentById(previous);
  return [...contentById(current).entries()].filter(([id, v]) => before.get(id) !== v).map(([id]) => id);
}
