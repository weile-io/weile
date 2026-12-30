// Was in welchem Block stehen kann, wie `blocks::fits` im Rust-Kern. `src/editor/blockContent.test.ts` vergleicht beide
// mit dem Editor.

export type ContentKind = 'inline' | 'plain' | 'table' | 'none';

export const BLOCK_CONTENT: Readonly<Record<string, ContentKind>> = {
  paragraph: 'inline',
  heading: 'inline',
  quote: 'inline',
  bulletListItem: 'inline',
  numberedListItem: 'inline',
  checkListItem: 'inline',
  toggleListItem: 'inline',
  codeBlock: 'plain',
  table: 'table',
  divider: 'none',
  image: 'none',
  video: 'none',
  audio: 'none',
  file: 'none',
  pdf: 'none',
  textFile: 'none',
  bookmark: 'none',
  // Nur in einem Canvas (`lib/canvas`); der Editor kennt sie nicht.
  canvasCard: 'inline',
  canvasEdge: 'none',
};

export const INLINE_TYPES: readonly string[] = ['text', 'link', 'docLink', 'personMention', 'tag', 'due', 'status'];

/** Zeigt ein Block der Art `type` den ganzen Inhalt? Eine unbekannte Art passt zu nichts. */
export function fits(type: string, content: unknown): boolean {
  const kind = Object.hasOwn(BLOCK_CONTENT, type) ? BLOCK_CONTENT[type] : null;
  type Item = { type?: string; styles?: object } | null | undefined;
  const all = (ok: (i: Item) => boolean) => Array.isArray(content) && content.every((i) => ok(i as Item));
  switch (kind) {
    case 'inline':
      return all((i) => INLINE_TYPES.includes(i?.type ?? ''));
    case 'plain':
      return all((i) => i?.type === 'text' && !Object.keys(i.styles ?? {}).length);
    case 'table':
      return (content as Item)?.type === 'tableContent';
    case 'none':
      return content === null || content === undefined;
    default:
      return false;
  }
}
