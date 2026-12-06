import { createRoot } from 'react-dom/client';
import '@blocknote/core/fonts/inter.css';
import '@blocknote/mantine/style.css';
import { useCreateBlockNote } from '@blocknote/react';
import { BlockNoteView } from '@blocknote/mantine';

function App() {
  const editor = useCreateBlockNote({
    initialContent: [
      { type: 'paragraph', content: 'Hallo Welt' },
      { type: 'paragraph', content: 'Zweiter Absatz' },
      { type: 'bulletListItem', content: 'Punkt A', children: [{ type: 'bulletListItem', content: 'Kind A1' }] },
    ],
  });
  window.editor = editor;
  window.changes = [];
  editor.onChange((ed, { getChanges }) => { window.changes.push(...getChanges().map((c) => ({ type: c.type, id: c.block.id, source: c.source?.type }))); });
  return <BlockNoteView editor={editor} />;
}
createRoot(document.getElementById('root')).render(<App />);
