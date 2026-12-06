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
