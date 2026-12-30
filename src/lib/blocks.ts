import { t } from '../i18n';
import { statusLabel } from './taskStatus';
import type { BlockJson, DueInput, LinkEdit, TaskEdit, TaskStatus } from '../api/types';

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

/** Gespeicherter Link: `props` mit `url`, `title`, `description` und `tags` (mit Kommas, denn der Editor kennt nur einfache Werte). */
export const BOOKMARK_TYPE = 'bookmark';

/** Tags als Liste: ohne `#`, klein, jeder einmal (Rust: `blocks::bookmark_tags`). */
export const tagList = (tags: string[]): string[] => [...new Set(tags.flatMap((x) => x.split(',')).map(normalizeTag).filter(Boolean))];

export function linkProps(props: Record<string, unknown> | undefined): { url: string; title: string; description: string; tags: string[] } {
  const of = (key: string) => {
    const v = props?.[key];
    return typeof v === 'string' ? v.trim() : '';
  };
  return { url: of('url'), title: of('title'), description: of('description'), tags: tagList([of('tags')]) };
}

/** Titel, Beschreibung, Adresse ohne `https://` und Tags, für Suche und Textanfang (Rust: `blocks::bookmark_text`). */
export function bookmarkText(props: Record<string, unknown> | undefined): string[] {
  const { url, title, description, tags } = linkProps(props);
  const at = url.indexOf('://');
  return [title, description, at < 0 ? url : url.slice(at + 3), ...tags.map((x) => `#${x}`)].filter(Boolean);
}

/** Die Eigenschaften, die eine Änderung am Link setzt. */
export function linkChange(link: LinkEdit): Record<string, string> {
  const out: Record<string, string> = {};
  if (link.title !== undefined) out.title = link.title;
  if (link.description !== undefined) out.description = link.description;
  if (link.tags !== undefined) out.tags = tagList(link.tags).join(',');
  return out;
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
 * `personName` liefert den Namen für `@Name` im Text (sonst erscheint die Erwähnung nicht im Text),
 * `docTitle` ebenso den Titel verlinkter Dokumente (`@Titel`, nur Dokumente mit Titel).
 */
export function extractBlocks(
  blocks: BlockJson[],
  personName: (id: string) => string | null = () => null,
  docTitle: (id: string) => string | null = () => null,
): Extracted {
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
      else if (o.type === 'docLink' && typeof props.documentId === 'string' && props.documentId) {
        links.add(props.documentId);
        const n = docTitle(props.documentId);
        if (n?.trim()) parts.push('@' + n.trim());
      }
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
      } else if (o.type !== 'due' && o.type !== 'status') Object.values(o).forEach(walk);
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
      if (b.type === BOOKMARK_TYPE) {
        parts.push(...bookmarkText(b.props));
        linkProps(b.props).tags.forEach((x) => tags.add(x));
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
  status: TaskStatus;
}

/** Werte des `status`-Inline-Elements (Chip im Text der Aufgabe). */
export type StatusChip = 'inProgress' | 'pending' | 'archived';
const CHIPS: readonly string[] = ['inProgress', 'pending', 'archived'];

/** Erster gültiger Status-Chip im Inhalt eines Blocks. Rust: `blocks::extract` (`Extracted::status`). */
export function statusChipOf(content: unknown): StatusChip | null {
  if (!Array.isArray(content)) return null;
  for (const item of content as { type?: string; props?: Record<string, unknown> }[]) {
    const v = item?.props?.value;
    if (item?.type === 'status' && typeof v === 'string' && CHIPS.includes(v)) return v as StatusChip;
  }
  return null;
}

/**
 * Phase aus Haken und Chip (Rust: `blocks::task_status`). Ein Chip, der nicht zum Haken passt,
 * zählt nicht: der Haken im Editor bleibt maßgeblich.
 */
export function taskStatus(checked: boolean, chip: StatusChip | null): TaskStatus {
  if (checked) return chip === 'archived' ? 'archived' : 'closed';
  return chip === 'inProgress' || chip === 'pending' ? chip : 'open';
}

/** Haken und Chip, die eine Phase im Block ausdrücken (Umkehrung von `taskStatus`). */
export function statusParts(status: TaskStatus): { checked: boolean; chip: StatusChip | null } {
  switch (status) {
    case 'open':
      return { checked: false, chip: null };
    case 'closed':
      return { checked: true, chip: null };
    case 'archived':
      return { checked: true, chip: 'archived' };
    default:
      return { checked: false, chip: status };
  }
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
export function findTasks(
  blocks: BlockJson[],
  out: TaskBlock[] = [],
  personName?: (id: string) => string | null,
  docTitle?: (id: string) => string | null,
): TaskBlock[] {
  blocks.forEach((b) => {
    if (b.type === TASK_TYPE) {
      const due = dueOf(b.content);
      out.push({
        blockId: b.id,
        text: extractBlocks([{ ...b, children: [] }], personName, docTitle).text,
        checked: b.props?.checked === true,
        dueAt: due?.at ?? null,
        dueAllDay: due?.allDay ?? false,
        status: taskStatus(b.props?.checked === true, statusChipOf(b.content)),
      });
    }
    findTasks(b.children ?? [], out, personName, docTitle);
  });
  return out;
}

/** Kopie der Blöcke, in der die Aufgabe `blockId` abgehakt bzw. wieder geöffnet ist (ohne Chip); `null`, wenn es sie nicht gibt. */
export function withTaskChecked(blocks: BlockJson[], blockId: string, checked: boolean): BlockJson[] | null {
  return withTaskStatus(blocks, blockId, checked ? 'closed' : 'open');
}

/** Kopie der Blöcke mit neuer Phase (Haken + Chip) für die Aufgabe `blockId`; `null`, wenn es sie nicht gibt. */
export function withTaskStatus(blocks: BlockJson[], blockId: string, status: TaskStatus): BlockJson[] | null {
  const { checked, chip } = statusParts(status);
  let found = false;
  const map = (bs: BlockJson[]): BlockJson[] =>
    bs.map((b) => {
      if (b.id === blockId && b.type === TASK_TYPE) {
        found = true;
        return { ...b, props: { ...b.props, checked }, content: replaceStatus(b.content, chip) };
      }
      return { ...b, children: map(b.children ?? []) };
    });
  const next = map(blocks);
  return found ? next : null;
}

/** Entfernt alle Inline-Elemente vom Typ `kind` und hängt `element` (falls gegeben) hinten an (Rust: `blocks::replace_inline`). */
function replaceInline(content: unknown, kind: string, element: Record<string, unknown> | null): unknown[] {
  const items = (Array.isArray(content) ? [...content] : []).filter((i) => (i as { type?: string })?.type !== kind) as Record<string, unknown>[];
  while (items.length && typeof items[items.length - 1].text === 'string') {
    const last = items[items.length - 1];
    const trimmed = (last.text as string).trimEnd();
    if (trimmed) {
      items[items.length - 1] = { ...last, text: trimmed };
      break;
    }
    items.pop();
  }
  if (element) {
    if (items.length) items.push({ type: 'text', text: ' ', styles: {} });
    items.push(element);
  }
  return items;
}

/** Inhalt mit ersetztem bzw. entferntem Status-Chip (Rust: `blocks::replace_status`). */
export function replaceStatus(content: unknown, chip: StatusChip | null): unknown[] {
  return replaceInline(content, 'status', chip ? { type: 'status', props: { value: chip } } : null);
}

/** Inhalt mit ersetzter bzw. entfernter Fälligkeit (Rust: `blocks::replace_due`). */
export function replaceDue(content: unknown, due: DueInput | null): unknown[] {
  return replaceInline(content, 'due', due ? { type: 'due', props: { at: due.at, allDay: due.allDay, tz: due.tz } } : null);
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

/** Haken und Inhalt nach einer Aufgaben-Änderung; der übrige Text bleibt (Rust: `TaskEdit::apply`). */
export function applyTaskEdit(b: Pick<BlockJson, 'props' | 'content'>, edit: TaskEdit): Pick<BlockJson, 'props' | 'content'> {
  if (edit.kind === 'link') return { props: { ...b.props, ...linkChange(edit.link) }, content: b.content };
  if (edit.kind === 'due') return { props: b.props, content: replaceDue(b.content, edit.due) };
  const { checked, chip } = statusParts(edit.status);
  return { props: { ...b.props, checked }, content: replaceStatus(b.content, chip) };
}

/** Ob der Block schon die Phase bzw. Fälligkeit der Änderung hat (Rust: `TaskEdit::is_applied`). */
export function taskEditApplied(b: Pick<BlockJson, 'props' | 'content'>, edit: TaskEdit): boolean {
  if (edit.kind === 'link') return Object.entries(linkChange(edit.link)).every(([key, value]) => (b.props?.[key] ?? '') === value);
  if (edit.kind === 'status') return taskStatus(b.props?.checked === true, statusChipOf(b.content)) === edit.status;
  const due = dueOf(b.content);
  return edit.due ? due?.at === edit.due.at && due.allDay === edit.due.allDay : due === null;
}

/** Die spätere Änderung mit dem, was sie selbst nicht nennt, aus der früheren gleicher Art (Rust: `TaskEdit::include`). */
export const withEarlier = (edit: TaskEdit, before: TaskEdit): TaskEdit =>
  edit.kind === 'link' && before.kind === 'link' ? { kind: 'link', link: { ...before.link, ...edit.link } } : edit;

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

function sortedKey(value: unknown, counts: (v: unknown) => boolean): string {
  const plain = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(plain);
    if (!v || typeof v !== 'object') return v;
    const entries = Object.entries(v).filter(([, x]) => counts(x));
    return Object.fromEntries(entries.sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, plain(x)]));
  };
  return JSON.stringify(plain(value)) ?? '';
}

/** Wert zum Vergleichen: Reihenfolge der Schlüssel und leere Angaben zählen nicht. */
export const valueKey = (value: unknown): string => sortedKey(value, (v) => v !== null && v !== undefined);

/** Wie `valueKey`, aber so streng wie der Kern: `null` ist eine Angabe. */
export const exactKey = (value: unknown): string => sortedKey(value, (v) => v !== undefined);

/** Ein Block ohne Kinder, so verglichen wie im Kern. */
export const blockKey = (b: BlockJson): string => exactKey([b.type, b.props ?? {}, b.content ?? null]);

/** Reihenfolge und Einrückung. */
export function structureKey(blocks: BlockJson[]): string {
  const ids = (bs: BlockJson[]): unknown => bs.map((b) => [b.id, ids(b.children ?? [])]);
  return JSON.stringify(ids(blocks));
}

/** Bezeichnung eines Blocktyps für Menschen (Historie pro Block). */
export function blockTypeLabel(b: Pick<BlockJson, 'type' | 'props'>): string {
  const props = (b.props ?? {}) as Record<string, unknown>;
  switch (b.type) {
    case 'paragraph':
      return t('Absatz');
    case 'heading':
      return t(props.isToggleable ? 'Aufklappbare Überschrift {level}' : 'Überschrift {level}', { level: typeof props.level === 'number' ? props.level : '' }).trim();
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
    case 'toggleListItem':
      return t('Aufklappbare Liste');
    case 'divider':
      return t('Trennlinie');
    case 'video':
      return t('Video');
    case 'audio':
      return t('Audio');
    case 'pdf':
      return 'PDF';
    case 'textFile':
    case 'file':
      return t('Datei');
    case BOOKMARK_TYPE:
      return t('Link');
    case 'canvasCard':
      return t('Karte');
    case 'canvasEdge':
      return t('Pfeil');
    default:
      return b.type;
  }
}

/**
 * Lesbarer Text eines einzelnen Blocks (ohne Kinder): Text, `#tag`, `@Dokument`, `📅 Datum`, `[Phase]`.
 * `label` liefert den Namen eines verlinkten Dokuments, `due` formatiert eine Fälligkeit, `person` liefert
 * den Namen einer erwähnten Person (fehlt es, fehlt auch die Erwähnung). Ein gespeicherter Link: „Titel – Beschreibung – Adresse #tag“.
 */
export function blockText(
  b: Pick<BlockJson, 'content'> & Partial<Pick<BlockJson, 'type' | 'props'>>,
  label: (documentId: string) => string,
  due: (at: number, allDay: boolean) => string,
  person?: (personId: string) => string,
): string {
  if (b.type === BOOKMARK_TYPE) {
    const { url, title, description, tags } = linkProps(b.props);
    return [[title, description, url].filter(Boolean).join(' – '), ...tags.map((x) => `#${x}`)].join(' ');
  }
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
    else if (o.type === 'personMention' && person) parts.push('@' + person(String(props.personId ?? '')));
    else if (o.type === 'tag') parts.push('#' + normalizeTag(String(props.name ?? '')));
    else if (o.type === 'due') parts.push('📅 ' + due(Number(props.at), Boolean(props.allDay)));
    else if (o.type === 'status') {
      const chip = statusChipOf([o]);
      if (chip) parts.push(`[${statusLabel(chip)}]`);
    }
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
