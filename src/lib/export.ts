import { t } from '../i18n';
import type { BlockJson, DocumentData, ExportFile } from '../api/types';
import { BOOKMARK_TYPE, extractBlocks, statusChipOf } from './blocks';
import { cardsOf, cardPosition, edgesOf } from './canvas';
import { statusLabel } from './taskStatus';
import { bookmarkInline } from './webLinks';

/** Datum/Uhrzeit-Teile eines Zeitpunkts in einer IANA-Zeitzone (ungültige Zone → UTC). */
export function zonedParts(ms: number, tz: string) {
  let fmt: Intl.DateTimeFormat;
  try {
    fmt = new Intl.DateTimeFormat('en-US', {
      timeZone: tz,
      hourCycle: 'h23',
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    });
  } catch {
    return zonedParts(ms, 'UTC');
  }
  const p = Object.fromEntries(fmt.formatToParts(ms).map((x) => [x.type, x.value]));
  const [y, mo, d, h, mi, s] = [p.year, p.month, p.day, p.hour, p.minute, p.second].map(Number);
  const offsetMin = Math.round((Date.UTC(y, mo - 1, d, h, mi, s) - Math.floor(ms / 1000) * 1000) / 60_000);
  return { y, mo, d, h, mi, s, offsetMin };
}

const two = (n: number) => String(n).padStart(2, '0');

/** ISO 8601 mit Offset der Zone, z. B. `2026-12-06T14:32:00+01:00`. */
export function isoWithOffset(ms: number, tz: string): string {
  const z = zonedParts(ms, tz);
  const sign = z.offsetMin < 0 ? '-' : '+';
  const off = Math.abs(z.offsetMin);
  return `${z.y}-${two(z.mo)}-${two(z.d)}T${two(z.h)}:${two(z.mi)}:${two(z.s)}${sign}${two(Math.floor(off / 60))}:${two(off % 60)}`;
}

/** Titel als Dateinamen-Teil: ohne Zeichen, die auf Windows/macOS/Linux stören, höchstens 80 Zeichen. */
export function fileSafe(title: string): string {
  return title
    .replace(/[\u0000-\u001f\u007f/\\:*?"<>|]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 80)
    .replace(/[. ]+$/, '');
}

/**
 * `YYYY-MM-DD_HHmm[_Titel]` in der Zeitzone der Ankerzeit – sortiert nach Ankerzeit. Themen haben
 * keinen Zeitpunkt: `Thema_Titel` (englisch `Topic_Titel`), damit sie beieinander stehen.
 */
export function baseName(doc: Pick<DocumentData, 'anchorAt' | 'anchorTz' | 'title'> & { kind?: DocumentData['kind'] }): string {
  const name = fileSafe(doc.title);
  if (doc.kind === 'topic') return `${fileSafe(t('Thema'))}${name ? '_' + name : ''}`;
  const z = zonedParts(doc.anchorAt, doc.anchorTz);
  return `${z.y}-${two(z.mo)}-${two(z.d)}_${two(z.h)}${two(z.mi)}${name ? '_' + name : ''}`;
}

/** Ordnername des Exports, lokale Zeit. */
export function exportFolderName(now: number): string {
  const d = new Date(now);
  return `weile-export-${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}_${two(d.getHours())}${two(d.getMinutes())}`;
}

/** Eindeutige Dateinamen (ohne Groß-/Kleinschreibung) für alle Dokumente. */
export function uniqueNames(docs: DocumentData[]): Map<string, string> {
  const used = new Set<string>();
  const out = new Map<string, string>();
  for (const d of [...docs].sort((a, b) => a.anchorAt - b.anchorAt || a.id.localeCompare(b.id))) {
    const base = baseName(d);
    let name = base;
    for (let i = 2; used.has(name.toLowerCase()); i++) name = `${base}_${i}`;
    used.add(name.toLowerCase());
    out.set(d.id, name);
  }
  return out;
}

const OWN_FILE_BLOCKS = new Set(['pdf', 'textFile']);

const linkSafe = (s: string) => s.replace(/[[\]|]/g, ' ').replace(/\s+/g, ' ').trim();

/**
 * Eigene Inline-Elemente in Text umwandeln, damit BlockNotes Standard-Markdown-Export sie versteht:
 * `docLink` → `[[Dateiname|Titel]]` (Obsidian-Wikilink auf die exportierte Datei), `tag` → `#tag`,
 * `due` → `📅 2026-12-08` bzw. `📅 2026-12-08 14:00` (Datumsschreibweise des Obsidian-Plugins „Tasks“,
 * das allerdings nur das Datum auswertet).
 * `personMention` → `@Name`.
 */
export function prepareBlocks(
  blocks: BlockJson[],
  target: (id: string) => { name: string; label: string } | null,
  personName: (id: string) => string | null = () => null,
): BlockJson[] {
  const text = (t: string) => ({ type: 'text', text: t, styles: {} });
  const walk = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(walk);
    if (v && typeof v === 'object') {
      const o = v as { type?: unknown; props?: Record<string, unknown> };
      if (o.type === 'docLink') {
        const tg = target(String(o.props?.documentId ?? ''));
        return text(tg ? `[[${tg.name}|${linkSafe(tg.label) || tg.name}]]` : t('(gelöschtes Dokument)'));
      }
      if (o.type === 'tag') return text(`#${String(o.props?.name ?? '')}`);
      if (o.type === 'due') {
        const at = Number(o.props?.at);
        if (!(at > 0)) return text('');
        const z = zonedParts(at, String(o.props?.tz || 'UTC'));
        return text(`📅 ${z.y}-${two(z.mo)}-${two(z.d)}${o.props?.allDay === false ? ` ${two(z.h)}:${two(z.mi)}` : ''}`);
      }
      if (o.type === 'status') {
        const chip = statusChipOf([o]);
        return text(chip ? `[${statusLabel(chip)}]` : '');
      }
      if (o.type === 'personMention') return text(`@${personName(String(o.props?.personId ?? '')) ?? t('(gelöschte Person)')}`);
      return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, walk(x)]));
    }
    return v;
  };
  const plain = (b: BlockJson): BlockJson => (b.type === BOOKMARK_TYPE ? { ...b, type: 'paragraph', props: {}, content: bookmarkInline(b.props) } : b);
  return blocks.map(plain).map((b) => ({
    ...b,
    // Eigene Anhang-Blöcke kennt BlockNotes Standard-Markdown nicht; als Datei-Block bleibt der Verweis
    // `[Name](attachment:…)` erhalten, den der Export auf die kopierte Datei in `anhaenge/` umschreibt.
    type: OWN_FILE_BLOCKS.has(b.type) ? 'file' : b.type,
    content: walk(b.content),
    children: prepareBlocks(b.children ?? [], target, personName),
  }));
}

/**
 * Karten und Pfeile als zwei Listen, denn Markdown kennt keinen Ort: Karten von oben nach unten, Pfeile mit dem Text beider
 * Karten. Alles, auch die Orte, steht in der JSON-Datei daneben.
 */
export function canvasAsText(blocks: BlockJson[]): BlockJson[] {
  const item = (id: string, content: unknown): BlockJson => ({ id, type: 'bulletListItem', props: {}, content, children: [] });
  const cards = cardsOf(blocks).sort((a, b) => cardPosition(a).y - cardPosition(b).y || cardPosition(a).x - cardPosition(b).x);
  const content = new Map(cards.map((b) => [b.id, Array.isArray(b.content) && b.content.length ? b.content : [{ type: 'text', text: t('leere Karte'), styles: {} }]]));
  const edges = edgesOf(blocks).map((e) => item(e.id, [...content.get(e.from)!, { type: 'text', text: ' → ', styles: {} }, ...content.get(e.to)!]));
  const heading: BlockJson = { id: 'arrows', type: 'heading', props: { level: 2 }, content: [{ type: 'text', text: t('Pfeile'), styles: {} }], children: [] };
  return [...cards.map((b) => item(b.id, content.get(b.id))), ...(edges.length ? [heading, ...edges] : [])];
}

/** YAML-Frontmatter; Strings als JSON-Strings (gültiges YAML). `people`: Namen erwähnter Personen. */
export function frontmatter(doc: DocumentData, people: string[] = []): string {
  return [
    '---',
    `id: ${JSON.stringify(doc.id)}`,
    `title: ${JSON.stringify(doc.title)}`,
    `anchor_at: ${isoWithOffset(doc.anchorAt, doc.anchorTz)}`,
    `anchor_tz: ${JSON.stringify(doc.anchorTz)}`,
    ...(doc.kind !== 'note' ? [`kind: ${JSON.stringify(doc.kind)}`] : []),
    `tags: ${JSON.stringify(doc.tags)}`,
    ...(people.length ? [`people: ${JSON.stringify(people)}`] : []),
    '---',
    '',
  ].join('\n');
}

/**
 * Markdown-Dateien für alle Dokumente; `toMarkdown` ist BlockNotes `blocksToMarkdownLossy`,
 * `personNames` die Anzeigenamen der Personen nach ID.
 */
export function buildExportFiles(
  docs: DocumentData[],
  toMarkdown: (blocks: BlockJson[]) => string,
  personNames: Map<string, string> = new Map(),
): ExportFile[] {
  const names = uniqueNames(docs);
  const byId = new Map(docs.map((d) => [d.id, d]));
  const target = (id: string) => {
    const d = byId.get(id);
    return d ? { name: names.get(id)!, label: d.title || names.get(id)! } : null;
  };
  const personName = (id: string) => personNames.get(id) ?? null;
  return docs.map((d) => {
    const heading = d.title ? `# ${d.title}\n\n` : '';
    const people = extractBlocks(d.blocks)
      .people.map(personName)
      .filter((n): n is string => n !== null);
    return {
      id: d.id,
      name: names.get(d.id)!,
      markdown: frontmatter(d, people) + heading + toMarkdown(prepareBlocks(d.kind === 'canvas' ? canvasAsText(d.blocks) : d.blocks, target, personName)),
    };
  });
}
