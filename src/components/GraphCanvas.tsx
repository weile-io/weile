import { useEffect, useMemo, useRef, useState } from 'react';
import { forceCollide, forceLink, forceManyBody, forceSimulation, forceX, forceY, type Simulation, type SimulationLinkDatum, type SimulationNodeDatum } from 'd3-force';
import type { Graph, GraphNode } from '../lib/graph';
import { timeTicks } from '../lib/graph';
import { t, tn } from '../i18n';

interface SimNode extends SimulationNodeDatum {
  node: GraphNode;
  r: number;
}
type SimLink = SimulationLinkDatum<SimNode> & { kind: string };

interface Props {
  graph: Graph;
  /** Notizen nach ihrer Ankerzeit von links (früher) nach rechts (später) anordnen. */
  timeAxis: boolean;
  /** Hervorgehoben (z. B. Suchtreffer); alles andere wird blasser. */
  highlight?: Set<string>;
  /** Mittelpunkt (lokaler Graph): immer beschriftet und betont. */
  center?: string;
  onOpen: (node: GraphNode) => void;
  /** Kleine Darstellung (Seitenleiste): weniger Abstand, weniger Beschriftung. */
  compact?: boolean;
  /** Beschreibung für Screenreader. */
  label: string;
}

const radius = (n: GraphNode) => Math.min(12, (n.kind === 'tag' || n.kind === 'person' ? 3.5 : 4) + Math.sqrt(n.degree) * 1.3);

function colors(el: HTMLElement) {
  const css = getComputedStyle(el);
  const v = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return {
    note: v('--graph-note', '#2557d6'),
    topic: v('--graph-topic', '#8a3fc7'),
    tag: v('--graph-tag', '#a05e00'),
    person: v('--graph-person', '#18794e'),
    edge: v('--line-strong', '#d6d6d1'),
    ink: v('--ink', '#1c1c1e'),
    muted: v('--muted', '#5f6368'),
    surface: v('--surface', '#ffffff'),
    bg: v('--bg', '#f7f7f5'),
  };
}

/** Form je Art, damit sie nicht nur an der Farbe zu unterscheiden ist. */
function shape(ctx: CanvasRenderingContext2D, n: SimNode) {
  const { x = 0, y = 0, r } = n;
  ctx.beginPath();
  switch (n.node.kind) {
    case 'topic':
      ctx.roundRect(x - r, y - r, 2 * r, 2 * r, r * 0.35);
      break;
    case 'tag':
      ctx.moveTo(x, y - r * 1.25);
      ctx.lineTo(x + r * 1.25, y);
      ctx.lineTo(x, y + r * 1.25);
      ctx.lineTo(x - r * 1.25, y);
      ctx.closePath();
      break;
    default:
      ctx.arc(x, y, r, 0, 2 * Math.PI);
  }
}

/**
 * Graph als Canvas mit Kräftemodell (d3-force). Ziehen verschiebt die Ansicht bzw. einen Knoten,
 * das Mausrad zoomt, ein Klick öffnet den Knoten. Wer die Maus nicht nutzt, findet dieselben
 * Knoten über die Suche bzw. die Listen daneben.
 */
export function GraphCanvas({ graph, timeAxis, highlight, center, onOpen, compact, label }: Props) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [hover, setHover] = useState<SimNode | null>(null);
  const view = useRef({ x: 0, y: 0, k: 1 });
  const sim = useRef<Simulation<SimNode, SimLink> | null>(null);
  const nodes = useRef<SimNode[]>([]);
  const links = useRef<SimLink[]>([]);
  const positions = useRef(new Map<string, { x: number; y: number }>());
  const draw = useRef<() => void>(() => {});
  const frame = useRef(0);
  const hl = useRef(highlight);
  hl.current = highlight;
  const hoverRef = useRef<SimNode | null>(null);
  hoverRef.current = hover;
  const sizeRef = useRef(size);
  sizeRef.current = size;
  /** Hat der Nutzer schon gezoomt oder verschoben? Dann passt sich die Ansicht nicht mehr selbst an. */
  const touched = useRef(false);

  // Größe folgt dem Container.
  useEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const update = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    update();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Weite der Zeitachse in Weltkoordinaten (unabhängig vom Zoom).
  const span = useMemo(() => {
    const times = graph.nodes.map((n) => n.at).filter((a): a is number => a !== null);
    if (times.length < 2) return null;
    const from = Math.min(...times);
    const to = Math.max(...times);
    return to > from ? { from, to } : null;
  }, [graph]);
  const axisWidth = Math.max(compact ? 240 : 600, Math.min(4000, graph.nodes.length * (compact ? 10 : 14)));
  const xOf = (at: number) => (span ? ((at - span.from) / (span.to - span.from) - 0.5) * axisWidth : 0);

  const request = () => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      draw.current();
    });
  };

  // Simulation neu aufsetzen, wenn sich Graph oder Zeitachse ändern; Positionen bleiben erhalten.
  useEffect(() => {
    const previous = positions.current;
    const simNodes: SimNode[] = graph.nodes.map((n) => {
      const p = previous.get(n.key);
      return { node: n, r: radius(n), x: p?.x ?? (timeAxis && n.at !== null ? xOf(n.at) : (Math.random() - 0.5) * 200), y: p?.y ?? (Math.random() - 0.5) * 200 };
    });
    const byKey = new Map(simNodes.map((n) => [n.node.key, n]));
    const simLinks: SimLink[] = graph.edges
      .filter((e) => byKey.has(e.source) && byKey.has(e.target))
      .map((e) => ({ source: byKey.get(e.source)!, target: byKey.get(e.target)!, kind: e.kind }));
    nodes.current = simNodes;
    links.current = simLinks;
    let ticks = 0;
    const s = forceSimulation<SimNode, SimLink>(simNodes)
      .force('link', forceLink<SimNode, SimLink>(simLinks).distance(compact ? 28 : 40).strength((l) => (l.kind === 'link' ? 0.6 : 0.25)))
      .force('charge', forceManyBody<SimNode>().strength(compact ? -45 : -70).distanceMax(400))
      .force('collide', forceCollide<SimNode>((n) => n.r + 3))
      .force('x', timeAxis ? forceX<SimNode>((n) => (n.node.at !== null ? xOf(n.node.at) : 0)).strength((n) => (n.node.at !== null ? 0.9 : 0.01)) : forceX<SimNode>(0).strength(0.05))
      .force('y', forceY<SimNode>(0).strength(timeAxis ? 0.08 : 0.05))
      .on('tick', () => {
        for (const n of simNodes) positions.current.set(n.node.key, { x: n.x ?? 0, y: n.y ?? 0 });
        // Sobald sich das Bild grob gesetzt hat, einmal alles einpassen.
        if (++ticks === 60 && !touched.current) fit.current();
        request();
      });
    if (simNodes.length > 400) s.alphaDecay(0.05); // große Graphen kommen schneller zur Ruhe
    sim.current = s;
    request();
    return () => {
      s.stop();
    };
    // xOf hängt nur von span und axisWidth ab.
  }, [graph, timeAxis, compact, span, axisWidth]);

  // Beim ersten Anzeigen und bei neuer Größe: Ursprung in die Mitte.
  const centered = useRef(false);
  useEffect(() => {
    if (!size.w || centered.current) return;
    centered.current = true;
    view.current = { x: size.w / 2, y: size.h / 2, k: compact ? 0.9 : 1 };
    request();
  }, [size]);

  // Zeichnen.
  draw.current = () => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx || !size.w) return;
    const dpr = window.devicePixelRatio || 1;
    if (el.width !== Math.round(size.w * dpr) || el.height !== Math.round(size.h * dpr)) {
      el.width = Math.round(size.w * dpr);
      el.height = Math.round(size.h * dpr);
    }
    const c = colors(el);
    const { x: vx, y: vy, k } = view.current;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size.w, size.h);

    // Zeitachse unten.
    if (timeAxis && span) {
      ctx.font = '11px system-ui, sans-serif';
      ctx.fillStyle = c.muted;
      ctx.strokeStyle = c.edge;
      ctx.lineWidth = 1;
      ctx.textAlign = 'center';
      for (const tick of timeTicks(span.from, span.to)) {
        const sx = vx + xOf(tick.at) * k;
        if (sx < 0 || sx > size.w) continue;
        ctx.globalAlpha = 0.5;
        ctx.beginPath();
        ctx.moveTo(sx, 0);
        ctx.lineTo(sx, size.h - 18);
        ctx.setLineDash([2, 4]);
        ctx.stroke();
        ctx.setLineDash([]);
        ctx.globalAlpha = 1;
        ctx.fillText(tick.label, sx, size.h - 5);
      }
    }

    ctx.setTransform(dpr * k, 0, 0, dpr * k, dpr * vx, dpr * vy);
    const focus = hoverRef.current;
    const near = new Set<SimNode>();
    if (focus) {
      near.add(focus);
      for (const l of links.current) {
        if (l.source === focus) near.add(l.target as SimNode);
        if (l.target === focus) near.add(l.source as SimNode);
      }
    }
    const marked = hl.current && hl.current.size ? hl.current : null;
    const dim = (n: SimNode) => (focus ? !near.has(n) : marked ? !marked.has(n.node.key) : false);

    ctx.lineWidth = 1 / Math.max(k, 0.5);
    for (const l of links.current) {
      const a = l.source as SimNode;
      const b = l.target as SimNode;
      const on = focus && (a === focus || b === focus);
      ctx.globalAlpha = on ? 0.9 : dim(a) || dim(b) ? 0.08 : l.kind === 'link' ? 0.55 : 0.35;
      ctx.strokeStyle = on ? c.ink : c.muted;
      if (l.kind !== 'link') ctx.setLineDash([3, 3]);
      ctx.beginPath();
      ctx.moveTo(a.x ?? 0, a.y ?? 0);
      ctx.lineTo(b.x ?? 0, b.y ?? 0);
      ctx.stroke();
      ctx.setLineDash([]);
    }

    const many = nodes.current.length > (compact ? 25 : 60);
    ctx.font = `${12 / Math.max(k, 0.6)}px system-ui, sans-serif`;
    ctx.textAlign = 'center';
    for (const n of nodes.current) {
      const kind = n.node.kind;
      ctx.globalAlpha = dim(n) ? 0.2 : 1;
      shape(ctx, n);
      if (kind === 'person') {
        ctx.fillStyle = c.surface;
        ctx.fill();
        ctx.lineWidth = 2.2 / Math.max(k, 0.5);
        ctx.strokeStyle = c.person;
        ctx.stroke();
      } else {
        ctx.fillStyle = c[kind];
        ctx.fill();
      }
      const isCenter = n.node.key === center;
      if (isCenter || n === focus || marked?.has(n.node.key)) {
        ctx.lineWidth = 2 / Math.max(k, 0.5);
        ctx.strokeStyle = c.ink;
        ctx.beginPath();
        ctx.arc(n.x ?? 0, n.y ?? 0, n.r + 3, 0, 2 * Math.PI);
        ctx.stroke();
      }
      const showLabel = isCenter || n === focus || near.has(n) || marked?.has(n.node.key) || !many || k * n.r > 9;
      if (showLabel && !dim(n)) {
        const text = n.node.label.length > 32 ? `${n.node.label.slice(0, 31)}…` : n.node.label;
        const ty = (n.y ?? 0) + n.r + 12 / Math.max(k, 0.6);
        ctx.lineWidth = 3 / Math.max(k, 0.6);
        ctx.strokeStyle = c.bg;
        ctx.strokeText(text, n.x ?? 0, ty);
        ctx.fillStyle = c.ink;
        ctx.fillText(text, n.x ?? 0, ty);
      }
    }
    ctx.globalAlpha = 1;
  };

  useEffect(() => {
    request();
  }, [highlight, hover, size, center]);

  // StrictMode baut Effekte einmal ab und wieder auf: danach muss wieder gezeichnet werden dürfen.
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    },
    [],
  );

  // ------------------------------------------------------------------ Maus und Touch

  const toWorld = (cx: number, cy: number) => {
    const { x, y, k } = view.current;
    return { x: (cx - x) / k, y: (cy - y) / k };
  };
  const hit = (cx: number, cy: number): SimNode | null => {
    const p = toWorld(cx, cy);
    let best: SimNode | null = null;
    let bestD = Infinity;
    for (const n of nodes.current) {
      const d = Math.hypot((n.x ?? 0) - p.x, (n.y ?? 0) - p.y);
      const reach = n.r + 4 / view.current.k;
      if (d <= reach && d < bestD) {
        best = n;
        bestD = d;
      }
    }
    return best;
  };
  const local = (e: { clientX: number; clientY: number }) => {
    const r = canvas.current!.getBoundingClientRect();
    return { cx: e.clientX - r.left, cy: e.clientY - r.top };
  };

  const drag = useRef<{ node: SimNode | null; startX: number; startY: number; moved: boolean; vx: number; vy: number } | null>(null);

  const onPointerDown = (e: React.PointerEvent) => {
    const { cx, cy } = local(e);
    const node = hit(cx, cy);
    drag.current = { node, startX: cx, startY: cy, moved: false, vx: view.current.x, vy: view.current.y };
    if (!node) touched.current = true;
    canvas.current?.setPointerCapture?.(e.pointerId);
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const { cx, cy } = local(e);
    const d = drag.current;
    if (!d) {
      const node = hit(cx, cy);
      if (node !== hoverRef.current) setHover(node);
      return;
    }
    if (!d.moved && Math.hypot(cx - d.startX, cy - d.startY) < 4) return;
    d.moved = true;
    if (d.node) {
      const p = toWorld(cx, cy);
      d.node.fx = p.x;
      d.node.fy = p.y;
      sim.current?.alphaTarget(0.2).restart();
    } else {
      view.current = { ...view.current, x: d.vx + cx - d.startX, y: d.vy + cy - d.startY };
      request();
    }
  };
  const onPointerUp = () => {
    const d = drag.current;
    drag.current = null;
    if (!d) return;
    if (d.node) {
      d.node.fx = null;
      d.node.fy = null;
      sim.current?.alphaTarget(0);
    }
    if (!d.moved && d.node) onOpen(d.node.node);
  };
  const zoomBy = (factor: number, cx = size.w / 2, cy = size.h / 2) => {
    touched.current = true;
    const { x, y, k } = view.current;
    const nk = Math.min(6, Math.max(0.15, k * factor));
    view.current = { k: nk, x: cx - ((cx - x) * nk) / k, y: cy - ((cy - y) * nk) / k };
    request();
  };
  // Rad: nicht passiv, damit die Seite nicht mitscrollt.
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      zoomBy(Math.exp(-e.deltaY * 0.0015), e.clientX - r.left, e.clientY - r.top);
    };
    el.addEventListener('wheel', wheel, { passive: false });
    return () => el.removeEventListener('wheel', wheel);
  });

  const fit = useRef(() => {});
  fit.current = () => {
    const list = nodes.current;
    const { w, h } = sizeRef.current;
    if (!list.length || !w) return;
    const xs = list.map((n) => n.x ?? 0);
    const ys = list.map((n) => n.y ?? 0);
    const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
    // Rand für Beschriftungen; nicht stärker als doppelt vergrößern, sonst wirken wenige Punkte riesig.
    const k = Math.min(2, Math.max(0.15, Math.min((w - 120) / Math.max(1, x1 - x0), (h - 80) / Math.max(1, y1 - y0))));
    view.current = { k, x: w / 2 - ((x0 + x1) / 2) * k, y: h / 2 - ((y0 + y1) / 2) * k };
    request();
  };

  const kindName = (n: GraphNode) => ({ note: t('Notiz'), topic: t('Thema'), tag: t('Tag'), person: t('Person') })[n.kind];

  return (
    <div className={compact ? 'wl-graph wl-graph--compact' : 'wl-graph'} ref={wrap}>
      <canvas
        ref={canvas}
        className="wl-graph__canvas"
        role="img"
        aria-label={`${label}: ${tn(graph.nodes.length, '1 Punkt', '{n} Punkte')}, ${tn(graph.edges.length, '1 Verbindung', '{n} Verbindungen')}`}
        style={{ cursor: hover ? 'pointer' : drag.current ? 'grabbing' : 'grab' }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerLeave={() => !drag.current && setHover(null)}
      />
      {hover && (
        <div className="wl-graph__tip" role="status">
          <strong>{hover.node.label}</strong> · {kindName(hover.node)} · {tn(hover.node.degree, '1 Verbindung', '{n} Verbindungen')}
        </div>
      )}
      <div className="wl-graph__zoom">
        <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Vergrößern')} title={t('Vergrößern')} onClick={() => zoomBy(1.3)}>
          +
        </button>
        <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Verkleinern')} title={t('Verkleinern')} onClick={() => zoomBy(1 / 1.3)}>
          −
        </button>
        <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Alles zeigen')} title={t('Alles zeigen')} onClick={() => fit.current()}>
          ⤢
        </button>
      </div>
    </div>
  );
}
