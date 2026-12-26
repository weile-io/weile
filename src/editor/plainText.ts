import type { BlockJson } from '../api/types';
import { blockText, TASK_TYPE } from '../lib/blocks';
import { EDGE_TYPE } from '../lib/canvas';
import { formatDue } from '../lib/time';
import { docLinkStore, personStore } from './docLinkStore';

const mark = (b: BlockJson) =>
  b.type === TASK_TYPE ? (b.props?.checked ? '- [x] ' : '- [ ] ') : b.type === 'bulletListItem' || b.type === 'numberedListItem' ? '- ' : '';

/** Eine Notiz als einfacher Text, zum Kopieren: Namen statt Verweise, Kinder eingerückt. */
export function plainText(blocks: BlockJson[], depth = 0): string {
  return blocks
    .filter((b) => b.type !== EDGE_TYPE)
    .map((b) => {
      const text = blockText(
        b,
        (id) => docLinkStore.label(id) ?? '…',
        (at, allDay) => formatDue({ at, allDay }, Date.now()),
        (id) => personStore.label(id) ?? '…',
      );
      const own = (mark(b) + text).replace(/^/gm, '  '.repeat(depth)).trimEnd();
      return [own, b.children?.length ? plainText(b.children, depth + 1) : null].filter((x) => x !== null).join('\n');
    })
    .join('\n');
}
