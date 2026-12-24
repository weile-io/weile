import { BlockNoteEditor } from '@blocknote/core';
import type { BlockJson, WeileApi } from '../api/types';
import { buildExportFiles, exportFolderName } from '../lib/export';
import { peopleToVcards } from '../lib/vcard';
import { loadable } from './loadable';

let editor: BlockNoteEditor | null = null;

/** BlockNotes Markdown-Export (verlustbehaftet), mit einem unsichtbaren Editor im Standard-Schema. */
export function toMarkdown(blocks: BlockJson[]): string {
  editor ??= BlockNoteEditor.create();
  return editor.blocksToMarkdownLossy(blocks as never);
}

/** Alle Dokumente (Notizen und Themen) und Personen außerhalb des Papierkorbs exportieren; gibt den Zielordner zurück. Wird lazy geladen (BlockNote). */
export async function exportAll(api: WeileApi, now: number): Promise<string> {
  const [notes, topics, people] = await Promise.all([api.listDocuments(), api.listTopics(), api.listPeople()]);
  const loaded = await Promise.all([...notes, ...topics].map((m) => api.getDocument(m.id)));
  const docs = loaded.map((d) => ({ ...d, blocks: loadable(d.blocks) }));
  const names = new Map(people.map((p) => [p.id, p.displayName]));
  return api.exportAll(exportFolderName(now), buildExportFiles(docs, toMarkdown, names), people.length ? peopleToVcards(people) : undefined);
}
