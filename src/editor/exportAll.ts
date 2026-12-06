import { BlockNoteEditor } from '@blocknote/core';
import type { BlockJson, ContextApi } from '../api/types';
import { buildExportFiles, exportFolderName } from '../lib/export';

let editor: BlockNoteEditor | null = null;

/** BlockNotes Markdown-Export (verlustbehaftet), mit einem unsichtbaren Editor im Standard-Schema. */
export function toMarkdown(blocks: BlockJson[]): string {
  editor ??= BlockNoteEditor.create();
  return editor.blocksToMarkdownLossy(blocks as never);
}

/** Alle nicht gelöschten Dokumente exportieren; gibt den Zielordner zurück. Wird lazy geladen (BlockNote). */
export async function exportAll(api: ContextApi, now: number): Promise<string> {
  const metas = await api.listDocuments();
  const docs = await Promise.all(metas.map((m) => api.getDocument(m.id)));
  return api.exportAll(exportFolderName(now), buildExportFiles(docs, toMarkdown));
}
