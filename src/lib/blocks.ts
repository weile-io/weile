import type { BlockJson } from '../api/types';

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
      } else Object.values(o).forEach(walk);
    }
  };
  const visit = (bs: BlockJson[]) =>
    bs.forEach((b) => {
      walk(b.content);
      visit(b.children ?? []);
    });
  visit(blocks);
  return { text: joinInline(parts), links: [...links], tags: [...tags].sort(), people: [...people] };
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
