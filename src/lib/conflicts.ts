// Konflikte in Worten: was an den Fassungen verschieden ist, für jemanden, der nicht weiß, wie der Abgleich arbeitet.
import type { BlockJson, ConflictSide, ConflictView } from '../api/types';
import { docLinkStore, personStore } from '../editor/docLinkStore';
import { t, tn } from '../i18n';
import { BOOKMARK_TYPE, blockKey, blockText, blockTypeLabel, exactKey, structureKey, TASK_TYPE } from './blocks';
import { formatBirthday, personFieldLabel, SCALAR } from './people';
import { formatDue, formatLongDay, formatTime, localTimeZone } from './time';

const props = (b: BlockJson) => (b.props ?? {}) as Record<string, unknown>;
const isFile = (b: BlockJson) => b.type !== BOOKMARK_TYPE && typeof props(b).url === 'string';

/** Der Inhalt einer Seite als Text; bei einer Datei ihr Name. */
export function sideText({ conflict }: ConflictView, side: ConflictSide): string {
  if (!side.block) return conflict.target === 'birthday' ? formatBirthday(side.text ?? '') : (side.text ?? '');
  if (isFile(side.block)) return String(props(side.block).name ?? '');
  const text = blockText(
    side.block,
    (id) => docLinkStore.label(id) ?? t('Dokument'),
    (at, allDay) => formatDue({ at, allDay }, Date.now()),
    (id) => personStore.label(id) ?? t('Person'),
  );
  // Eine leere Tabelle bestünde nur aus Trennstrichen.
  return side.block.type === 'table' && !text.replace(/[\s|]/g, '') ? '' : text;
}

/** Was statt eines leeren Texts dasteht. */
export const emptyText = (side: ConflictSide): string =>
  side.block?.type === 'table' ? t('Tabelle geändert') : side.block && isFile(side.block) ? t('Datei ohne Namen') : t('(leer)');

/** Um welche Stelle es geht: „Titel“, „Firma“, „Absatz“. */
export function targetLabel({ conflict, sides }: ConflictView): string {
  if (conflict.objectKind === 'document') return t('Titel');
  if (conflict.objectKind === 'person') return personFieldLabel(conflict.target);
  const block = sides.find((s) => s.block)?.block;
  return block ? kindLabel(block) : t('Block');
}

/** Eine Zeile für die Liste: die Stelle und der Anfang der gezeigten Fassung. */
export function conflictLine(v: ConflictView): string {
  const live = v.sides.find((s) => s.block || s.text !== null) ?? v.sides[0];
  const text = (sideText(v, live) || emptyText(live)).split(/\s+/).join(' ');
  const params = { what: targetLabel(v), text: text.length > 80 ? `${text.slice(0, 80)}…` : text };
  return v.conflict.kind === 'deleted' ? t('{what}, gelöscht oder behalten: {text}', params) : t('{what}: {text}', params);
}

// ------------------------------------------------------------------------------------------- Einzelheiten

/** Ohne „erledigt“: Der Haken steht für sich. */
const kindLabel = (b: BlockJson) => blockTypeLabel({ type: b.type, props: { ...props(b), checked: false } });

const COLORS: Record<string, string> = {
  gray: 'Grau',
  brown: 'Braun',
  red: 'Rot',
  orange: 'Orange',
  yellow: 'Gelb',
  green: 'Grün',
  blue: 'Blau',
  purple: 'Lila',
  pink: 'Rosa',
};
const color = (v: unknown) => (v === undefined || v === 'default' ? t('Standard') : t(COLORS[String(v)] ?? String(v)));
const ALIGN: Record<string, string> = { center: 'Zentriert', right: 'Rechts', justify: 'Blocksatz' };
const STYLES: [string, string][] = [
  ['bold', 'Fett'],
  ['italic', 'Kursiv'],
  ['underline', 'Unterstrichen'],
  ['strike', 'Durchgestrichen'],
  ['code', 'Als Code'],
];
/** Eigenschaften mit eigenen Worten; alle übrigen nennt `details` beim Namen. */
const KNOWN = ['title', 'description', 'tags', 'textColor', 'backgroundColor', 'textAlignment', 'checked', 'level', 'isToggleable', 'url', 'name', 'caption', 'previewWidth', 'showPreview', 'language', 'start', 'pos'];

type Inline = { type?: string; text?: string; styles?: Record<string, unknown>; href?: string; content?: unknown; props?: Record<string, unknown> };

/** Was der Text einer Fassung nicht zeigt, als Bezeichnung und Wert. */
function details(b: BlockJson): Map<string, string> {
  const p = props(b);
  const out = new Map<string, string>();
  const add = (label: string, value: string) => out.set(label, out.has(label) ? `${out.get(label)}, ${value}` : value);
  add(t('Art'), kindLabel(b));
  if (b.type === TASK_TYPE) add(t('Haken'), p.checked === true ? t('gesetzt') : t('nicht gesetzt'));
  add(t('Textfarbe'), color(p.textColor));
  add(t('Hintergrund'), color(p.backgroundColor));
  add(t('Ausrichtung'), t(ALIGN[String(p.textAlignment)] ?? 'Linksbündig'));
  if (p.caption) add(t('Bildunterschrift'), `„${p.caption}“`);
  if (p.previewWidth !== undefined) add(t('Breite'), t('{n} Pixel', { n: String(p.previewWidth) }));
  if (p.showPreview !== undefined) add(t('Vorschau'), p.showPreview ? t('an') : t('aus'));
  if (p.language) add(t('Programmiersprache'), String(p.language));
  if (p.start !== undefined) add(t('Beginnt mit'), String(p.start));
  for (const [key, value] of Object.entries(p)) if (!KNOWN.includes(key)) add(t('Einstellung „{name}“', { name: key }), String(value));

  const quoted = (text: string) => `„${text}“`;
  const walk = (v: unknown): void => {
    if (Array.isArray(v)) return v.forEach(walk);
    if (!v || typeof v !== 'object') return;
    const o = v as Inline;
    if (o.type === 'text' && o.text) {
      for (const [style, label] of STYLES) if (o.styles?.[style]) add(t(label), quoted(o.text));
      for (const [style, label] of [['textColor', t('Farbe im Text')], ['backgroundColor', t('Hintergrund im Text')]] as const) {
        const value = o.styles?.[style];
        if (value && value !== 'default') add(label, `${quoted(o.text)} ${color(value)}`);
      }
    } else if (o.type === 'link') {
      add(t('Link'), `${quoted(blockText({ content: o.content }, () => '', () => ''))} → ${o.href ?? ''}`);
      walk(o.content);
    } else if (o.type === 'due') {
      const { at, allDay, tz } = (o.props ?? {}) as { at: number; allDay: boolean; tz: string };
      add(t('Fälligkeit'), [formatLongDay(Number(at)), allDay ? '' : formatTime(Number(at)), tz && tz !== localTimeZone() ? `(${tz})` : ''].filter(Boolean).join(' '));
    } else Object.values(o).forEach(walk);
  };
  walk(b.content);
  if (b.type === 'table') {
    const table = (b.content ?? {}) as { rows?: { cells?: unknown[] }[]; headerRows?: number; headerCols?: number; columnWidths?: unknown[] };
    const rows = table.rows ?? [];
    add(t('Größe'), `${tn(rows.length, '1 Zeile', '{n} Zeilen')}, ${tn(rows[0]?.cells?.length ?? 0, '1 Spalte', '{n} Spalten')}`);
    add(t('Kopfzeile'), table.headerRows ? t('an') : t('aus'));
    add(t('Kopfspalte'), table.headerCols ? t('an') : t('aus'));
    if (table.columnWidths?.some(Boolean)) add(t('Spaltenbreiten'), table.columnWidths.map((w) => (w ? String(w) : t('Standard'))).join(', '));
    const colors = rows.flatMap((r, i) =>
      (r.cells ?? []).flatMap((cell, j) => {
        const c = ((cell ?? {}) as Inline).props;
        const [text, back] = [c?.textColor ?? 'default', c?.backgroundColor ?? 'default'];
        return text === 'default' && back === 'default' ? [] : [t('Zeile {row}, Spalte {col}: {text} auf {back}', { row: i + 1, col: j + 1, text: color(text), back: color(back) })];
      }),
    );
    if (colors.length) add(t('Farben der Zellen'), colors.join('; '));
  }
  return out;
}

export interface SideView {
  side: ConflictSide;
  text: string;
  /** Was sich unterscheidet und nicht im Text steht, je eine Zeile. */
  notes: string[];
  /** Bild, wenn die Fassungen verschiedene haben. */
  image: string | null;
}

/**
 * Die Seiten eines Konflikts, wie sie zu zeigen sind, danach die Fassungen aus `more`. Zwei sehen nie gleich aus: Notfalls sagt eine Zeile, dass der
 * Unterschied hier nicht zu zeigen ist.
 */
export function sideViews(v: ConflictView): SideView[] {
  const all = [...v.sides, ...v.more].map((side) => ({ side, text: sideText(v, side), map: side.block ? details(side.block) : null }));
  const maps = all.flatMap((x) => x.map ?? []);
  const labels = [...new Set(maps.flatMap((m) => [...m.keys()]))].filter((l) => new Set(maps.map((m) => m.get(l))).size > 1);
  const shown = all.find((x) => x.side.current) ?? all[0];
  const otherFile = (x: (typeof all)[number]) => x.side.block && shown.side.block && props(x.side.block).url !== props(shown.side.block).url;
  const files = all.some(otherFile);
  const seen: string[] = [];
  return all.map((x) => {
    // „ohne“ nur, wo die Art des Blocks die Angabe kennt: Ein Absatz hat keine Kopfzeile, die Art steht schon da.
    const known = (l: string) => all.some((o) => o.side.block?.type === x.side.block?.type && o.map?.has(l));
    const notes = x.map ? labels.filter(known).map((l) => t('{what}: {text}', { what: l, text: x.map!.get(l) ?? t('ohne') })) : [];
    if (x !== shown && x.text !== shown.text && x.text.replace(/\s/g, '') === shown.text.replace(/\s/g, '')) notes.push(t('Im Text sind nur Leerzeichen oder Zeilenumbrüche anders.'));
    if (x !== shown && otherFile(x) && x.text === shown.text) notes.push(t('Eine andere Datei mit demselben Namen.'));
    const looks = exactKey([x.side.block === null && x.side.text === null, x.text, notes]);
    const twin = seen.indexOf(looks);
    seen.push(looks);
    if (twin >= 0) notes.push(t('Sieht aus wie Fassung {n}. Der Unterschied liegt in einer Einstellung, die hier nicht zu sehen ist.', { n: twin + 1 }));
    const image = files && x.side.block?.type === 'image' && props(x.side.block).url ? String(props(x.side.block).url) : null;
    return { side: x.side, text: x.text, notes, image };
  });
}

/** Wo die nicht gewählte Fassung danach steht. Titel und lange Personenfelder zeigt keine Historie. */
export function afterwards({ conflict, sides, more }: ConflictView): string {
  // Meist zeigt die Historie sie noch, aber nicht immer (`an_edit_before_a_deletion_can_miss_every_history_point`).
  if (conflict.kind === 'deleted' && more.length)
    return t('Lösche den Block nur, wenn du keine der geänderten Fassungen mehr brauchst. Sie sind danach möglicherweise nicht mehr zu sehen.');
  if (conflict.kind === 'deleted') return t('Lösche den Block nur, wenn du die geänderte Fassung nicht mehr brauchst. Sie ist danach möglicherweise nicht mehr zu sehen.');
  const several = sides.length > 2;
  if (conflict.objectKind === 'document') return several ? t('Die anderen Titel sind danach nicht mehr zu sehen.') : t('Der andere Titel ist danach nicht mehr zu sehen.');
  if (conflict.objectKind === 'person') {
    if ((SCALAR as string[]).includes(conflict.target)) return several ? t('Die anderen Fassungen bleiben im Verlauf der Person.') : t('Die andere Fassung bleibt im Verlauf der Person.');
    return several
      ? t('Die anderen Fassungen sind danach nicht mehr zu sehen: Der Verlauf nennt hier nur, dass sich etwas geändert hat.')
      : t('Die andere Fassung ist danach nicht mehr zu sehen: Der Verlauf nennt hier nur, dass sich etwas geändert hat.');
  }
  return several ? t('Die anderen Fassungen bleiben in der Historie.') : t('Die andere Fassung bleibt in der Historie.');
}

// ------------------------------------------------------------------------------------------- Eigene Wahl

/** Eine Wahl von hier, die der Editor noch übernimmt; `block: null`: gelöscht. */
export interface OwnChoice {
  id: string;
  block: BlockJson | null;
  /** Die Bibliothek hat sie angenommen: Was danach geladen wird, zeigt sie oder etwas Neueres. */
  valid?: boolean;
}

/** `blocks` mit dieser Wahl; Kinder eines gelöschten Blocks rücken an seine Stelle. */
const withChoice = (blocks: BlockJson[], { id, block }: OwnChoice): BlockJson[] =>
  blocks.flatMap((b) => {
    const children = withChoice(b.children ?? [], { id, block });
    if (b.id !== id) return [{ ...b, children }];
    return block ? [{ ...block, id, children }] : children;
  });

const flat = (blocks: BlockJson[]): BlockJson[] => blocks.flatMap((b) => [b, ...flat(b.children ?? [])]);

/** Von diesen Wahlen die, an deren Stelle in `blocks` schon etwas anderes steht. */
export function overtaken(choices: OwnChoice[], blocks: BlockJson[]): OwnChoice[] {
  if (!choices.length) return [];
  const there = new Map(flat(blocks).map((b) => [b.id, b]));
  return choices.filter(({ id, block }) => {
    const now = there.get(id);
    return block && now ? blockKey(now) !== blockKey(block) : !!block !== !!now;
  });
}

/** Kam alles, was von `before` zu `after` anders wurde, von diesen Wahlen? Dann ist es keine Änderung von anderswo. */
export function onlyChoices(before: BlockJson[], after: BlockJson[], choices: OwnChoice[]): boolean {
  const want = choices.reduce(withChoice, before);
  // Eine leere Notiz zeigt der Editor als leeren Absatz.
  if (!want.length) return after.length === 1 && !after[0].children?.length && blockText(after[0], () => '@', () => '-', () => '@') === '';
  const [a, b] = [flat(want), flat(after)];
  return structureKey(want) === structureKey(after) && a.every((x, i) => blockKey(x) === blockKey(b[i]));
}
