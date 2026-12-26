import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { BlockJson } from '../api/types';
import { ConflictButton } from '../components/ConflictDialog';
import { t } from '../i18n';
import { blockKey, blockText } from '../lib/blocks';
import {
  applyChanges,
  arrow,
  at,
  bounds,
  CARD_HEIGHT,
  CARD_WIDTH,
  cardNote,
  cardPosition,
  cardsOf,
  cardText,
  edgesOf,
  freeSpot,
  GRID,
  inverse,
  isEmptyCard,
  newEdge,
  noteCard,
  removal,
  textCard,
  withSteps,
  withText,
  type Change,
  type Point,
  type Rect,
} from '../lib/canvas';
import { keepCaret } from '../lib/keepCaret';
import { isMac, keyLabel } from '../lib/keys';
import { formatDue } from '../lib/time';
import { docLinkStore, personStore, useDocLinkLabel } from './docLinkStore';
import type { EditorProps } from './Editor';
import { NotePicker } from './NotePicker';
import { useSaving } from './useSaving';

const [MIN_ZOOM, MAX_ZOOM] = [0.2, 2.5];
/** So weit darf der Zeiger wandern, bis aus einem Klick ein Ziehen wird. */
const DRAG_FROM = 4;
const SIDES = ['top', 'right', 'bottom', 'left'] as const;

const labelOf = (b: BlockJson): string =>
  blockText(
    b,
    (id) => docLinkStore.label(id) ?? '…',
    (when, allDay) => formatDue({ at: when, allDay }, Date.now()),
    (id) => personStore.label(id) ?? '…',
  ).replace(/^@/, cardNote(b) ? '' : '@') || t('leere Karte');

function NoteTitle({ id }: { id: string }) {
  const label = useDocLinkLabel(id);
  return <span className={label === null ? 'wl-canvas__note wl-canvas__note--missing' : 'wl-canvas__note'}>{label === null ? t('gelöschtes Dokument') : (label ?? '…')}</span>;
}

interface CardProps {
  block: BlockJson;
  x: number;
  y: number;
  look: string;
  editable: boolean;
  editing: boolean;
  conflict: boolean;
  onConflict?: (id: string) => void;
  onText: (id: string, text: string) => void;
  onDone: () => void;
  watch: (el: HTMLElement) => () => void;
}

const Card = memo(function Card({ block, x, y, look, editable, editing, conflict, onConflict, onText, onDone, watch }: CardProps) {
  const box = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const [note, text] = [cardNote(block), cardText(block)];
  useEffect(() => watch(box.current!), [watch]);
  // Das Feld ist so hoch wie sein Text.
  useLayoutEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [editing, text]);
  useEffect(() => {
    if (!editing || !field.current) return;
    field.current.focus({ preventScroll: true });
    field.current.setSelectionRange(field.current.value.length, field.current.value.length);
  }, [editing]);
  return (
    <div ref={box} className={`wl-canvas__card${note ? ' wl-canvas__card--note' : ''}${look}`} style={{ width: CARD_WIDTH, left: x, top: y }} data-card={block.id} tabIndex={0} role="group" aria-label={`${t('Karte')}: ${labelOf(block)}`}>
      {editing ? (
        <textarea ref={field} className="wl-canvas__field" rows={1} aria-label={t('Text der Karte')} value={text ?? ''} onChange={(e) => onText(block.id, e.target.value)} onBlur={(e) => document.activeElement !== e.target && onDone()} />
      ) : note ? (
        <>
          <NoteTitle id={note} />
          <button type="button" className="wl-canvas__open" title={t('Dokument öffnen')} aria-label={t('Dokument öffnen')} onClick={() => docLinkStore.label(note) !== null && docLinkStore.open(note)}>
            ↗
          </button>
        </>
      ) : (
        <div className="wl-canvas__text">{text ?? labelOf(block)}</div>
      )}
      {conflict && onConflict && <ConflictButton field={t('Karte')} onOpen={() => onConflict(block.id)} />}
      {editable && !editing && SIDES.map((side) => <span key={side} className={`wl-canvas__handle wl-canvas__handle--${side}`} data-handle aria-hidden="true" />)}
    </div>
  );
});

type Drag =
  | { kind: 'pan'; startX: number; startY: number; moved: boolean; from: View }
  | { kind: 'card'; startX: number; startY: number; moved: boolean; id: string; from: Point }
  | { kind: 'arrow'; startX: number; startY: number; moved: boolean; id: string };

interface View extends Point {
  k: number;
}

const none: string[] = [];

/**
 * Ein Canvas: Karten mit Text oder einer Notiz, frei angeordnet und mit Pfeilen verbunden. Steht in der Dokumentansicht an
 * der Stelle des Text-Editors und speichert genauso (`useSaving`).
 */
export function CanvasEditor({ anchorAt, editable = true, highlight = none, removed = none, conflicts = none, onConflict, focusBlockId, autoFocus, onBlockHistory, filesRef, ...saving }: EditorProps) {
  const { api, documentId, onError } = saving;
  const [key] = useState(() => ({}));
  const blocks = useRef(saving.initialBlocks);
  const [, setTurn] = useState(0);
  const show = useCallback((next: BlockJson[]) => {
    blocks.current = next;
    setTurn((n) => n + 1);
  }, []);

  const [selected, setSelected] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  /** Von dieser Karte aus wird gerade ein Ziel gewählt (ohne zu ziehen). */
  const [linking, setLinking] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  const [flash, setFlash] = useState<string | null>(null);
  const [view, setView] = useState<View>({ x: 0, y: 0, k: 1 });
  const viewRef = useRef(view);
  viewRef.current = view;
  /** Wohin eine Karte bzw. die Spitze eines neuen Pfeils gerade gezogen wird. */
  const [pull, setPull] = useState<{ kind: 'card' | 'arrow'; id: string; to: Point } | null>(null);
  const drag = useRef<Drag | null>(null);
  const composing = useRef(false);
  const root = useRef<HTMLDivElement>(null);

  const { changed } = useSaving(
    {
      key,
      document: () => blocks.current,
      get: (id) => blocks.current.find((b) => b.id === id),
      asShown: (next) => next,
      apply: (steps) => keepCaret(() => show(withSteps(blocks.current, steps))),
      busy: () => composing.current || (drag.current?.kind !== 'pan' && !!drag.current?.moved),
    },
    saving,
  );

  // ------------------------------------------------------------------ Ändern und Rückgängig

  const history = useRef<{ done: { changes: Change[]; join?: string }[]; undone: Change[][] }>({ done: [], undone: [] });
  /** `join`: Mit der vorigen Eingabe desselben Namens zusammen ist es ein Schritt für „Rückgängig“. */
  const change = useCallback(
    (changes: Change[], join?: string) => {
      if (!changes.length) return;
      const { done } = history.current;
      const last = done[done.length - 1];
      if (join && last?.join === join) last.changes = [...last.changes.filter((c) => c.id !== changes[0].id), { ...changes[0], before: last.changes.find((c) => c.id === changes[0].id)?.before ?? changes[0].before }];
      else done.push({ changes, join });
      history.current.undone = [];
      show(applyChanges(blocks.current, changes));
      changed();
    },
    [show, changed],
  );
  const step = (back: boolean) => {
    const { done, undone } = history.current;
    const next = back ? done.pop()?.changes : undone.pop();
    if (!next) return;
    if (back) undone.push(next);
    else done.push({ changes: next });
    const same = (a: BlockJson | null, b: BlockJson | undefined) => (a && b ? blockKey(a) === blockKey(b) : !a && !b);
    // Was seither auf einem anderen Gerät geändert wurde, bleibt.
    const fine = (back ? inverse(next) : next).filter((c) => same(c.before, blocks.current.find((b) => b.id === c.id)));
    if (!fine.length) return;
    setEditing(null);
    show(applyChanges(blocks.current, fine));
    changed();
  };

  const replace = (id: string, f: (b: BlockJson) => BlockJson, join?: string) => {
    const before = blocks.current.find((b) => b.id === id);
    if (!before) return;
    const after = f(before);
    if (blockKey(before) !== blockKey(after)) change([{ id, before, after, index: null }], join);
  };
  const add = (block: BlockJson) => {
    change([{ id: block.id, before: null, after: block, index: null }]);
    setSelected(block.id);
  };
  const remove = (id: string) => {
    change(removal(blocks.current, id));
    setSelected(null);
    setLinking(null);
    root.current?.focus({ preventScroll: true });
  };
  const connect = (from: string, to: string) => {
    setLinking(null);
    if (from === to || edgesOf(blocks.current).some((e) => e.from === from && e.to === to)) return;
    add(newEdge(from, to));
  };

  // ------------------------------------------------------------------ Größe und Ausschnitt

  const heights = useRef(new Map<string, number>());
  const observer = useRef<ResizeObserver | null>(null);
  const measure = useCallback((els: Iterable<Element>) => {
    let any = false;
    for (const el of els) {
      const { dataset, offsetHeight } = el as HTMLElement;
      if (!offsetHeight || heights.current.get(dataset.card!) === offsetHeight) continue;
      heights.current.set(dataset.card!, offsetHeight);
      any = true;
    }
    if (any) setTurn((n) => n + 1);
  }, []);
  const watch = useCallback(
    (el: HTMLElement) => {
      observer.current ??= new ResizeObserver((entries) => measure(entries.map((e) => e.target)));
      observer.current.observe(el);
      return () => observer.current?.unobserve(el);
    },
    [measure],
  );
  // Gleich beim Zeichnen: Sonst stünden die Pfeile einen Augenblick falsch.
  useLayoutEffect(() => {
    if (root.current) measure(root.current.querySelectorAll('[data-card]'));
  });

  const rectOf = (b: BlockJson): Rect => {
    const pos = pull?.kind === 'card' && pull.id === b.id ? pull.to : cardPosition(b);
    return { ...pos, w: CARD_WIDTH, h: heights.current.get(b.id) ?? CARD_HEIGHT };
  };
  const size = () => ({ w: root.current?.clientWidth ?? 0, h: root.current?.clientHeight ?? 0 });
  const toWorld = (e: { clientX: number; clientY: number }): Point => {
    const r = root.current!.getBoundingClientRect();
    const { x, y, k } = viewRef.current;
    return { x: (e.clientX - r.left - x) / k, y: (e.clientY - r.top - y) / k };
  };
  const zoom = useCallback((factor: number, center?: { clientX: number; clientY: number }) => {
    const r = root.current!.getBoundingClientRect();
    const [cx, cy] = center ? [center.clientX - r.left, center.clientY - r.top] : [r.width / 2, r.height / 2];
    setView(({ x, y, k }) => {
      const next = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, k * factor));
      return { k: next, x: cx - ((cx - x) * next) / k, y: cy - ((cy - y) * next) / k };
    });
  }, []);
  const centerOn = ({ x, y, w, h }: Rect, k: number) => {
    const box = size();
    setView({ k, x: box.w / 2 - (x + w / 2) * k, y: box.h / 2 - (y + h / 2) * k });
  };
  const fit = () => {
    const all = bounds(cardsOf(blocks.current).map(rectOf));
    const box = size();
    if (!all) return setView({ x: box.w / 2, y: box.h / 2, k: 1 });
    // Nicht über die wahre Größe hinaus: Zwei Karten wirkten sonst riesig.
    centerOn(all, Math.max(MIN_ZOOM, Math.min(1, (box.w - 80) / all.w, (box.h - 120) / all.h)));
  };
  /** Bringt eine Karte ins Bild, wenn sie nicht ganz zu sehen ist. */
  const reveal = (id: string) => {
    const b = cardsOf(blocks.current).find((x) => x.id === id);
    if (!b) return;
    const [r, { x, y, k }, box] = [rectOf(b), viewRef.current, size()];
    const [left, top] = [r.x * k + x, r.y * k + y];
    if (left < 0 || top < 0 || left + r.w * k > box.w || top + r.h * k > box.h) centerOn(r, k);
  };

  useLayoutEffect(() => {
    const target = focusBlockId && cardsOf(blocks.current).find((b) => b.id === focusBlockId);
    if (!target) return fit();
    centerOn(rectOf(target), 1);
    setSelected(target.id);
    setFlash(target.id);
    const timer = setTimeout(() => setFlash(null), 2500);
    return () => clearTimeout(timer);
    // Nur beim Öffnen: Danach bestimmt den Ausschnitt, wer davor sitzt.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    if (autoFocus || focusBlockId) root.current?.focus({ preventScroll: true });
  }, [autoFocus, focusBlockId]);

  // Nicht passiv, damit die Seite nicht mitblättert. Wie in anderen Canvas-Programmen: Blättern verschiebt, mit Strg/⌘ zoomt es.
  useEffect(() => {
    const el = root.current!;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const unit = e.deltaMode === 1 ? 16 : 1;
      if (e.ctrlKey || e.metaKey) return zoom(Math.exp(-Math.max(-50, Math.min(50, e.deltaY * unit)) * 0.006), e);
      const [dx, dy] = e.shiftKey && !e.deltaX ? [e.deltaY, 0] : [e.deltaX, e.deltaY];
      setView((v) => ({ ...v, x: v.x - dx * unit, y: v.y - dy * unit }));
    };
    // Zwei Finger auf dem Trackpad: WebKit (macOS) meldet dafür eigene Ereignisse statt Strg und Rad.
    let scale = 1;
    const gesture = (e: Event) => {
      e.preventDefault();
      const g = e as Event & { scale: number; clientX: number; clientY: number };
      if (e.type === 'gesturechange') zoom(g.scale / scale, g);
      scale = g.scale;
    };
    el.addEventListener('wheel', wheel, { passive: false });
    el.addEventListener('gesturestart', gesture);
    el.addEventListener('gesturechange', gesture);
    return () => {
      el.removeEventListener('wheel', wheel);
      el.removeEventListener('gesturestart', gesture);
      el.removeEventListener('gesturechange', gesture);
    };
  }, [zoom]);

  // ------------------------------------------------------------------ Karten

  const edits = useRef(0);
  const fresh = useRef<string | null>(null);
  const edit = (id: string) => {
    const b = cardsOf(blocks.current).find((x) => x.id === id);
    if (!editable || !b || cardNote(b) || cardText(b) === null) return;
    edits.current++;
    setSelected(id);
    setEditing(id);
  };
  const addText = (center: Point) => {
    const spot = freeSpot({ x: center.x - CARD_WIDTH / 2, y: center.y - CARD_HEIGHT / 2 }, cardsOf(blocks.current).map(cardPosition));
    const card = textCard(spot);
    add(card);
    fresh.current = card.id;
    edit(card.id);
  };
  const middle = (): Point => {
    const [box, { x, y, k }] = [size(), viewRef.current];
    return { x: (box.w / 2 - x) / k, y: (box.h / 2 - y) / k };
  };
  const live = useRef(replace);
  live.current = replace;
  const onText = useCallback((id: string, text: string) => live.current(id, (b) => withText(b, text), `text-${edits.current}`), []);
  const editingRef = useRef(editing);
  editingRef.current = editing;
  const onDone = useCallback(() => {
    const id = editingRef.current;
    setEditing(null);
    // Eine neue Karte, in die nichts geschrieben wurde, war ein Versehen.
    if (id && id === fresh.current && blocks.current.some((b) => b.id === id && isEmptyCard(b))) {
      const h = history.current;
      h.done = h.done.filter((s) => !s.changes.some((c) => c.id === id)); // auch für „Rückgängig“ gab es sie nicht
      show(applyChanges(blocks.current, removal(blocks.current, id)));
      setSelected(null);
      changed();
    }
    fresh.current = null;
  }, [show, changed]);
  const open = (id: string) => {
    const b = cardsOf(blocks.current).find((x) => x.id === id);
    const note = b && cardNote(b);
    if (note) docLinkStore.label(note) !== null && docLinkStore.open(note);
    else edit(id);
  };

  useEffect(() => {
    if (!filesRef) return;
    filesRef.current = async () => onError?.(t('Auf ein Canvas lassen sich noch keine Dateien legen.'));
    return () => {
      filesRef.current = null;
    };
  }, [filesRef, onError]);

  // ------------------------------------------------------------------ Zeiger

  const idAt = (target: EventTarget | null, what: 'card' | 'edge') => (target instanceof Element ? (target.closest(`[data-${what}]`)?.getAttribute(`data-${what}`) ?? null) : null);

  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button > 1 || (e.target as Element).closest('button, textarea')) return;
    const start = { startX: e.clientX, startY: e.clientY, moved: false };
    const [card, edge] = [idAt(e.target, 'card'), idAt(e.target, 'edge')];
    if (e.button === 1) {
      e.preventDefault(); // sonst blättert Windows von selbst weiter
      drag.current = { ...start, kind: 'pan', from: viewRef.current };
    } else if (card && linking) {
      connect(linking, card);
    } else if (card && editable && (e.target as Element).closest('[data-handle]')) {
      drag.current = { ...start, kind: 'arrow', id: card };
    } else if (card) {
      setSelected(card);
      if (editable) drag.current = { ...start, kind: 'card', id: card, from: cardPosition(blocks.current.find((b) => b.id === card)!) };
    } else {
      setSelected(edge);
      setLinking(null);
      if (!edge) drag.current = { ...start, kind: 'pan', from: viewRef.current };
    }
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const [dx, dy] = [e.clientX - d.startX, e.clientY - d.startY];
    if (!d.moved) {
      if (Math.hypot(dx, dy) < DRAG_FROM) return;
      d.moved = true;
      // Erst jetzt: Sonst gingen Klick und Doppelklick an die Fläche statt an die Karte.
      root.current?.setPointerCapture?.(e.pointerId);
    }
    const { k } = viewRef.current;
    if (d.kind === 'pan') setView({ ...d.from, x: d.from.x + dx, y: d.from.y + dy });
    else if (d.kind === 'card') setPull({ kind: 'card', id: d.id, to: { x: d.from.x + dx / k, y: d.from.y + dy / k } });
    else setPull({ kind: 'arrow', id: d.id, to: toWorld(e) });
  };
  const onPointerUp = (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    setPull(null);
    if (!d?.moved || d.kind === 'pan') return;
    if (d.kind === 'arrow') {
      const target = idAt(document.elementFromPoint(e.clientX, e.clientY), 'card');
      if (target) connect(d.id, target);
      return;
    }
    const { k } = viewRef.current;
    replace(d.id, (b) => at(b, { x: d.from.x + (e.clientX - d.startX) / k, y: d.from.y + (e.clientY - d.startY) / k }));
  };
  const onPointerCancel = () => {
    drag.current = null;
    setPull(null);
  };
  const onDoubleClick = (e: React.MouseEvent) => {
    if ((e.target as Element).closest('button, textarea')) return;
    const card = idAt(e.target, 'card');
    if (card) open(card);
    else if (editable && !idAt(e.target, 'edge')) addText(toWorld(e));
  };

  // ------------------------------------------------------------------ Tastatur

  const cards = cardsOf(blocks.current);
  const edges = edgesOf(blocks.current);
  const card = cards.find((b) => b.id === selected) ?? null;
  const edge = edges.find((x) => x.id === selected) ?? null;
  const nudges = useRef({ turn: 0, at: 0 });

  const onKeyDown = (e: React.KeyboardEvent) => {
    const done = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    const mod = e.ctrlKey || e.metaKey;
    if (e.target instanceof HTMLTextAreaElement) {
      if ((e.key === 'Escape' || (e.key === 'Enter' && mod)) && !e.nativeEvent.isComposing) {
        done();
        const id = editing;
        root.current?.focus({ preventScroll: true });
        onDone();
        root.current?.querySelector<HTMLElement>(`[data-card="${CSS.escape(id ?? '')}"]`)?.focus({ preventScroll: true });
      }
      return;
    }
    const keyName = e.key.toLowerCase();
    if (mod && !e.altKey && editable && (keyName === 'z' || (keyName === 'y' && !isMac()))) {
      done();
      return step(keyName === 'z' && !e.shiftKey);
    }
    if (mod && e.shiftKey && keyName === 'h' && card && onBlockHistory) {
      done();
      return onBlockHistory(card.id);
    }
    if (e.key === 'Escape' && (linking || selected)) {
      done();
      if (linking) return setLinking(null);
      setSelected(null);
      return root.current?.focus({ preventScroll: true });
    }
    if (mod || e.altKey || (e.target as Element).closest('button') || !selected) return;
    if (e.key === 'Enter' && card) {
      done();
      if (linking) connect(linking, card.id);
      else open(card.id);
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && editable && (card || edge)) {
      done();
      remove(selected);
    } else if (e.key.startsWith('Arrow') && editable && card) {
      done();
      const by = e.shiftKey ? 5 * GRID : GRID;
      const pos = cardPosition(card);
      const [dx, dy] = { ArrowLeft: [-by, 0], ArrowRight: [by, 0], ArrowUp: [0, -by], ArrowDown: [0, by] }[e.key] ?? [0, 0];
      // Mehrere hintereinander sind ein Schritt für „Rückgängig“.
      if (performance.now() - nudges.current.at > 1000) nudges.current.turn++;
      nudges.current.at = performance.now();
      replace(card.id, (b) => at(b, { x: pos.x + dx, y: pos.y + dy }), `move-${card.id}-${nudges.current.turn}`);
    }
  };
  /** Mit Tab erreicht: auswählen und zeigen. */
  const onFocus = (e: React.FocusEvent) => {
    if (e.target instanceof HTMLTextAreaElement || drag.current) return;
    const id = e.target.hasAttribute('data-card') || e.target.hasAttribute('data-edge') ? (idAt(e.target, 'card') ?? idAt(e.target, 'edge')) : null;
    if (!id || id === selected) return;
    setSelected(id);
    reveal(id);
  };

  // ------------------------------------------------------------------ Anzeige

  const rects = new Map(cards.map((b) => [b.id, rectOf(b)]));
  const names = new Map(cards.map((b) => [b.id, labelOf(b)]));
  const look = (id: string) =>
    [
      id === selected && 'selected',
      id === linking && 'linking',
      id === flash && 'flash',
      highlight.includes(id) && 'changed',
      removed.includes(id) && 'removed',
      conflicts.includes(id) && 'conflict',
      pull?.kind === 'card' && pull.id === id && 'pulled',
    ]
      .filter(Boolean)
      .map((x) => ` is-${x}`)
      .join('');
  const pulled = pull?.kind === 'arrow' && rects.has(pull.id) ? arrow(rects.get(pull.id)!, { ...pull.to, w: 0, h: 0 }) : null;

  return (
    <>
      <div
        ref={root}
        className={`wl-canvas${linking ? ' wl-canvas--linking' : ''}${editable ? '' : ' wl-canvas--readonly'}`}
        role="application"
        aria-label={t('Canvas')}
        tabIndex={0}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerCancel}
        onDoubleClick={onDoubleClick}
        onKeyDown={onKeyDown}
        onFocus={onFocus}
        onCompositionStart={() => (composing.current = true)}
        onCompositionEnd={() => (composing.current = false)}
        // Der Browser blättert zu einer Karte, die den Fokus bekommt; den Ausschnitt bestimmt aber `view`.
        onScroll={(e) => e.target === root.current && root.current.scrollTo?.(0, 0)}
        style={{ backgroundPosition: `${view.x}px ${view.y}px`, backgroundSize: `${GRID * 2 * view.k * (view.k < 0.6 ? 4 : 1)}px ${GRID * 2 * view.k * (view.k < 0.6 ? 4 : 1)}px` }}
      >
        <div className="wl-canvas__world" style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.k})` }}>
          <svg className="wl-canvas__edges" width="1" height="1">
            {edges.map(({ id, from, to }) => {
              const { line, head } = arrow(rects.get(from)!, rects.get(to)!);
              return (
                <g key={id} className={`wl-canvas__edge${look(id)}`} data-edge={id} tabIndex={0} role="img" aria-label={t('Pfeil von „{from}“ zu „{to}“', { from: names.get(from)!, to: names.get(to)! })}>
                  <path className="wl-canvas__reach" d={line} />
                  <path className="wl-canvas__line" d={line} />
                  <path className="wl-canvas__head" d={head} />
                </g>
              );
            })}
            {pulled && (
              <g className="wl-canvas__edge is-selected" aria-hidden="true">
                <path className="wl-canvas__line" d={pulled.line} />
                <path className="wl-canvas__head" d={pulled.head} />
              </g>
            )}
          </svg>
          {cards.map((b) => {
            const { x, y } = rects.get(b.id)!;
            return (
              <Card key={b.id} block={b} x={x} y={y} look={look(b.id)} editable={editable} editing={b.id === editing} conflict={conflicts.includes(b.id)} onConflict={onConflict} onText={onText} onDone={onDone} watch={watch} />
            );
          })}
        </div>
        {!cards.length && <p className="wl-canvas__empty">{editable ? t('Doppelklick legt eine Karte an.') : t('Leeres Canvas')}</p>}
        {editable && (
          <div className="wl-canvas__tools" role="toolbar" aria-label={t('Canvas bearbeiten')}>
            <button type="button" className="wl-btn wl-btn--small" onClick={() => addText(middle())}>
              {t('+ Karte')}
            </button>
            <button type="button" className="wl-btn wl-btn--small" onClick={() => setPicking(true)}>
              {t('+ Notiz einfügen')}
            </button>
            {card && !editing && !linking && (
              <>
                <button type="button" className="wl-btn wl-btn--small" title={t('Pfeil von dieser Karte zu einer anderen')} onClick={() => setLinking(card.id)}>
                  {t('Pfeil ziehen')}
                </button>
                {onBlockHistory && (
                  <button type="button" className="wl-btn wl-btn--small" title={t('Verlauf dieser Karte ({key})', { key: keyLabel('Mod+Shift+H') })} onClick={() => onBlockHistory(card.id)}>
                    {t('Verlauf')}
                  </button>
                )}
              </>
            )}
            {(card || edge) && !editing && !linking && (
              <button type="button" className="wl-btn wl-btn--small" title={keyLabel(isMac() ? '⌫' : t('Entf'))} onClick={() => remove(selected!)}>
                {t('Löschen')}
              </button>
            )}
            {linking && (
              <span className="wl-canvas__hint" role="status">
                {t('Klicke auf die Karte, auf die der Pfeil zeigen soll. Esc bricht ab.')}
              </span>
            )}
          </div>
        )}
        <div className="wl-graph__zoom">
          <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Vergrößern')} title={t('Vergrößern')} onClick={() => zoom(1.25)}>
            +
          </button>
          <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Verkleinern')} title={t('Verkleinern')} onClick={() => zoom(1 / 1.25)}>
            −
          </button>
          <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Alles zeigen')} title={t('Alles zeigen')} onClick={fit}>
            ⤢
          </button>
        </div>
      </div>
      {picking && (
        <NotePicker
          api={api}
          around={anchorAt}
          exclude={documentId}
          onError={onError}
          onClose={() => setPicking(false)}
          onPick={(doc) => {
            setPicking(false);
            const m = middle();
            add(noteCard(freeSpot({ x: m.x - CARD_WIDTH / 2, y: m.y - CARD_HEIGHT / 2 }, cardsOf(blocks.current).map(cardPosition)), doc.id));
            root.current?.focus({ preventScroll: true });
          }}
        />
      )}
    </>
  );
}
