import { flushSync } from 'react-dom';

/** Zeigt sofort, was `render` ändert; der Cursor bleibt an seiner Stelle im Text. */
export function keepCaret(render: () => void) {
  const el = document.activeElement;
  const field = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement ? el : null;
  const [before, at] = [field?.value ?? '', field?.selectionStart ?? null];
  flushSync(render);
  if (!field || at === null || field.value === before) return;
  const now = field.value;
  const to = now.startsWith(before.slice(0, at)) ? at : Math.max(0, now.length - (before.length - at));
  field.setSelectionRange(to, to);
}
