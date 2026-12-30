/** Ziel für Popover des Editors: in der App, damit sie gesperrt sind, wenn sie es ist. */
export const popoverRoot = () => document.querySelector('.wl-app') ?? document.body;

/** Position eines Popovers unter einem Element bzw. Bereich (Fensterkoordinaten). */
export function popoverPosition(rect: { left: number; bottom: number }): React.CSSProperties {
  return { position: 'fixed', left: Math.max(8, Math.min(rect.left, window.innerWidth - 420)), top: rect.bottom + 6, zIndex: 1000 };
}
