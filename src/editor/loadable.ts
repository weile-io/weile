// Ein Block, dessen Inhalt nicht zu seiner Art passt (frühere Fassung von Weile, KI-Agent, Import), ließe BlockNote beim
// Laden scheitern, und die Notiz ginge nicht auf. Gezeigt wird dann sein Text als Absatz.
import { BlockNoteEditor, blockToNode } from '@blocknote/core';
import type { BlockJson } from '../api/types';
import { blockText } from '../lib/blocks';
import { formatDue } from '../lib/time';
import { t } from '../i18n';
import { docLinkStore, personStore } from './docLinkStore';
import { schema } from './schema';

const create = () => BlockNoteEditor.create({ schema });
let probe: ReturnType<typeof create> | null = null;

/** Lässt sich der Block (ohne seine Kinder) laden? */
export function isLoadable(block: BlockJson): boolean {
  probe ??= create();
  try {
    blockToNode({ ...block, children: [] } as never, probe.pmSchema, probe.schema.styleSchema).check();
    return true;
  } catch {
    return false;
  }
}

function textOf(content: unknown): string {
  if (typeof content === 'string') return content;
  const label = (id: string) => docLinkStore.label(id) ?? t('Dokument');
  const person = (id: string) => personStore.label(id) ?? t('Person');
  return blockText({ content }, label, (at, allDay) => formatDue({ at, allDay }, Date.now()), person);
}

function asParagraph(b: BlockJson): BlockJson {
  const paragraph = { id: b.id, type: 'paragraph', props: {}, children: b.children };
  if (Array.isArray(b.content) && isLoadable({ ...paragraph, content: b.content })) return { ...paragraph, content: b.content };
  const text = textOf(b.content);
  return { ...paragraph, content: text ? [{ type: 'text', text, styles: {} }] : [] };
}

/**
 * `blocks`, wie der Editor sie laden kann. Am Übergebenen ändert das nichts, und gespeichert wird davon erst, was jemand
 * bearbeitet (`lib/editBase`).
 */
export function loadable(blocks: BlockJson[]): BlockJson[] {
  return blocks.map((b) => {
    const block = { ...b, children: loadable(b.children ?? []) };
    return isLoadable(b) ? block : asParagraph(block);
  });
}
