import { t } from '../i18n';
import type { BlockJson, DueInput } from '../api/types';

export interface Extracted {
  text: string;
  links: string[];
  tags: string[];
  /** IDs erwähnter Personen (`personMention`). */
  people: string[];
}

export function normalizeTag(raw: string): string {
  return raw.trim().replace(/^#+/, '').trim().toLowerCase();
}

const GLUE_AFTER = /[\s([{„‚"']$/;
const GLUE_BEFORE = /^[\s.,:;!?)\]}“‘"'…]/;

/**
 * Fügt Textstücke zusammen wie `blocks::join_inline` im Rust-Kern: ein Leerzeichen nur dort, wo
 * keines steht und kein Satzzeichen folgt („@Anna Berger.“ statt „@Anna Berger .“).
 */
export function joinInline(parts: string[]): string {
  let out = '';
  for (const part of parts) {
    if (!part) continue;
    if (out && !GLUE_AFTER.test(out) && !GLUE_BEFORE.test(part)) out += ' ';
    out += part;
  }
  return out.split(/\s+/).filter(Boolean).join(' ');
}

/**
 * Liest Text, Dokument-Links, Tags und erwähnte Personen aus Blöcken (inkl. Kindern).
 * Entspricht `blocks::extract_with` im Rust-Kern; wird von der In-Memory-API genutzt.
 * `personName` liefert den Namen für `@Name` im Text (sonst erscheint die Erwähnung nicht im Text).
 */
export function extractBlocks(blocks: BlockJson[], personName: (id: string) => string | null = () => null): Extracted {
  const parts: string[] = [];
  const links = new Set<string>();
  const tags = new Set<string>();
  const people = new Set<string>();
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
      } else if (o.type === 'personMention') {
        if (typeof props.personId === 'string' && props.personId) {
          people.add(props.personId);
          const n = personName(props.personId);
          if (n?.trim()) parts.push('@' + n);
        }
      } else if (o.type !== 'due') Object.values(o).forEach(walk);
    }
  };
  const visit = (bs: BlockJson[]) =>
    bs.forEach((b) => {
      walk(b.content);
      // Dateiblöcke (Anhänge) haben keinen Inhalt: Name und Bildunterschrift suchbar machen.
      if (typeof b.props?.url === 'string' && b.props.url.startsWith('attachment:')) {
        for (const k of ['name', 'caption']) {
          const v = b.props[k];
          if (typeof v === 'string' && v.trim()) parts.push(v.trim());
        }
      }
      visit(b.children ?? []);
    });
  visit(blocks);
  return { text: joinInline(parts), links: [...links], tags: [...tags].sort(), people: [...people] };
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

/** Bezeichnung eines Blocktyps für Menschen (Historie pro Block). */
export function blockTypeLabel(b: Pick<BlockJson, 'type' | 'props'>): string {
  const props = (b.props ?? {}) as Record<string, unknown>;
  switch (b.type) {
    case 'paragraph':
      return t('Absatz');
    case 'heading':
      return t('Überschrift {level}', { level: typeof props.level === 'number' ? props.level : '' }).trim();
    case 'bulletListItem':
      return t('Aufzählung');
    case 'numberedListItem':
      return t('Nummerierte Liste');
    case TASK_TYPE:
      return props.checked ? t('Aufgabe (erledigt)') : t('Aufgabe');
    case 'quote':
      return t('Zitat');
    case 'codeBlock':
      return 'Code';
    case 'table':
      return t('Tabelle');
    case 'image':
      return t('Bild');
    default:
      return b.type;
  }
}

/**
 * Lesbarer Text eines einzelnen Blocks (ohne Kinder): Text, `#tag`, `@Dokument`, `📅 Datum`.
 * `label` liefert den Namen eines verlinkten Dokuments, `due` formatiert eine Fälligkeit.
 */
export function blockText(
  b: Pick<BlockJson, 'content'>,
  label: (documentId: string) => string,
  due: (at: number, allDay: boolean) => string,
): string {
  const parts: string[] = [];
  const walk = (v: unknown, sep: string): void => {
    if (Array.isArray(v)) {
      v.forEach((x, i) => {
        if (i > 0 && sep) parts.push(sep);
        walk(x, '');
      });
      return;
    }
    if (!v || typeof v !== 'object') return;
    const o = v as Record<string, unknown>;
    const props = (o.props ?? {}) as Record<string, unknown>;
    if (o.type === 'text' && typeof o.text === 'string') parts.push(o.text);
    else if (o.type === 'link') walk(o.content, '');
    else if (o.type === 'docLink') parts.push('@' + label(String(props.documentId ?? '')));
    else if (o.type === 'tag') parts.push('#' + normalizeTag(String(props.name ?? '')));
    else if (o.type === 'due') parts.push('📅 ' + due(Number(props.at), Boolean(props.allDay)));
    else if (o.type === 'tableContent') walk(o.rows, '\n');
    else if (Array.isArray(o.cells)) walk(o.cells, ' | ');
    else if (Array.isArray(o.content)) walk(o.content, '');
  };
  walk(b.content, '');
  return parts.join('');
}

/**
 * Fügt Blöcke, die es in `previous` gab und in `current` nicht mehr, an ihrer alten Stelle in
 * `current` ein (Historie: „was ist in diesem Schritt weggefallen?“). Ein entfernter Block landet
 * hinter seinem letzten noch vorhandenen Vorgänger unter demselben Elternblock, sonst als erstes
 * Kind dort; ist auch der Elternblock weg, kommt er mit ihm. Kinder eines entfernten Blocks, die es
 * noch gibt (verschoben), bleiben an ihrem neuen Ort und werden nicht verdoppelt.
 */
export function withRemovedBlocks(previous: BlockJson[], current: BlockJson[]): { blocks: BlockJson[]; removed: string[] } {
  const alive = new Set<string>();
  const collect = (bs: BlockJson[]) =>
    bs.forEach((b) => {
      alive.add(b.id);
      collect(b.children ?? []);
    });
  collect(current);

  const removed: string[] = [];
  // Entfernter Block samt seiner ebenfalls entfernten Nachkommen.
  const ghost = (b: BlockJson): BlockJson => {
    removed.push(b.id);
    return { ...b, children: keepRemoved(b.children ?? []) };
  };
  const keepRemoved = (bs: BlockJson[]): BlockJson[] =>
    bs.flatMap((b) => (alive.has(b.id) ? [] : [ghost(b)]));

  // Kopie von `current`, damit wir einfügen können; Kinderlisten je Elternblock (null = oberste Ebene).
  const lists = new Map<string | null, BlockJson[]>();
  const copy = (bs: BlockJson[], parent: string | null): BlockJson[] => {
    const out = bs.map((b) => ({ ...b, children: [] as BlockJson[] }));
    out.forEach((c, i) => (c.children = copy(bs[i].children ?? [], c.id)));
    lists.set(parent, out);
    return out;
  };
  const blocks = copy(current, null);

  const walk = (bs: BlockJson[], parent: string | null) => {
    let anchor: string | null = null; // letzter noch vorhandener Vorgänger
    bs.forEach((b) => {
      if (alive.has(b.id)) {
        anchor = b.id;
        walk(b.children ?? [], b.id);
        return;
      }
      const list = lists.get(parent);
      if (!list) return; // Elternblock selbst entfernt: kommt mit ihm (ghost)
      const at = anchor === null ? 0 : list.findIndex((x) => x.id === anchor) + 1;
      const g = ghost(b);
      list.splice(at, 0, g);
      anchor = b.id;
      // Damit spätere Geschwister nach diesem Geist eingereiht werden:
      alive.add(b.id);
      g.children.forEach(function mark(c: BlockJson) {
        alive.add(c.id);
        c.children.forEach(mark);
      });
    });
  };
  walk(previous, null);
  return { blocks, removed };
}
