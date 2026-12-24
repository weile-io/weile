import { useLayoutEffect, useRef, type ReactNode } from 'react';

/** Die Zeile, in der gerade geschrieben wird; bei einem Feld das ganze Feld. */
function caretLine(): { at: Element; top: number; bottom: number } | null {
  const active = document.activeElement;
  if (active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement) return { at: active, ...edges(active.getBoundingClientRect()) };
  const selection = getSelection();
  if (!(active instanceof HTMLElement) || !active.isContentEditable || !selection?.isCollapsed || !selection.focusNode) return null;
  const { focusNode: node, focusOffset } = selection;
  const at = node instanceof Element ? node : node.parentElement!;
  const range = document.createRange();
  range.setStart(node, focusOffset);
  // In einem leeren Absatz hat der Cursor selbst keinen Ort.
  return { at, ...edges([...range.getClientRects()].at(-1) ?? at.getBoundingClientRect()) };
}
const edges = ({ top, bottom }: DOMRect) => ({ top, bottom });

function scrollerOf(el: Element): Element {
  for (let x = el.parentElement; x && x !== document.body; x = x.parentElement)
    if (x.scrollHeight > x.clientHeight && /auto|scroll/.test(getComputedStyle(x).overflowY)) return x;
  return document.scrollingElement ?? document.documentElement;
}

/** Meldung unten über der Ansicht. Sie verdeckt nie die Zeile, in der gerade geschrieben wird, und das Ende bleibt erreichbar. */
export function FloatingNotice({ text, children }: { text: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const refit = useRef(() => {});
  useLayoutEffect(() => {
    const el = box.current!;
    const app = el.closest<HTMLElement>('.wl-app') ?? el.parentElement!;
    const clear = () => {
      const line = caretLine();
      if (!line || line.top > window.innerHeight) return; // weggeblättert
      const covered = line.bottom + 12 - el.getBoundingClientRect().top;
      // Ein Feld, das höher ist als der Platz darüber, bleibt oben zu sehen.
      if (covered > 0) scrollerOf(line.at).scrollBy?.({ top: Math.min(covered, Math.max(0, line.top - 80)) });
    };
    const fit = () => {
      app.style.setProperty('--notice', `${el.offsetHeight + 32}px`);
      clear();
    };
    refit.current = fit;
    window.addEventListener('resize', fit);
    document.addEventListener('selectionchange', clear);
    document.addEventListener('input', clear);
    return () => {
      window.removeEventListener('resize', fit);
      document.removeEventListener('selectionchange', clear);
      document.removeEventListener('input', clear);
      app.style.removeProperty('--notice');
    };
  }, []);
  // Ein neuer Text ändert nur die Höhe: Fiele sie dazwischen weg, spränge das Ende der Seite.
  useLayoutEffect(() => refit.current(), [text]);
  return (
    <div ref={box} className="wl-notice wl-notice--app wl-notice--float" role="status">
      <span>{text}</span>
      {children}
    </div>
  );
}
