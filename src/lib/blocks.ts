import type { BlockJson } from '../api/types';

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
      } else Object.values(o).forEach(walk);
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
}

/** Alle Checklisten-Blöcke in Dokument-Reihenfolge (Text ohne Kinder). Entspricht der Tabelle `tasks` im Rust-Kern. */
export function findTasks(blocks: BlockJson[], out: TaskBlock[] = []): TaskBlock[] {
  blocks.forEach((b) => {
    if (b.type === TASK_TYPE) {
      out.push({ blockId: b.id, text: extractBlocks([{ ...b, children: [] }]).text, checked: b.props?.checked === true });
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
