import { BlockNoteEditor } from '@blocknote/core';
import type { BlockJson, ContextApi } from '../api/types';
import { buildExportFiles, exportFolderName } from '../lib/export';
import { peopleToVcards } from '../lib/vcard';

let editor: BlockNoteEditor | null = null;

/** BlockNotes Markdown-Export (verlustbehaftet), mit einem unsichtbaren Editor im Standard-Schema. */
export function toMarkdown(blocks: BlockJson[]): string {
  editor ??= BlockNoteEditor.create();
  return editor.blocksToMarkdownLossy(blocks as never);
}

/** Alle Dokumente und Personen außerhalb des Papierkorbs exportieren; gibt den Zielordner zurück. Wird lazy geladen (BlockNote). */
export async function exportAll(api: ContextApi, now: number): Promise<string> {
  const [metas, people] = await Promise.all([api.listDocuments(), api.listPeople()]);
  const docs = await Promise.all(metas.map((m) => api.getDocument(m.id)));
  const names = new Map(people.map((p) => [p.id, p.displayName]));
  return api.exportAll(exportFolderName(now), buildExportFiles(docs, toMarkdown, names), people.length ? peopleToVcards(people) : undefined);
}
