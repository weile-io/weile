import type { SyncKind } from '../lib/sync';

/** Einfache Strich-Symbole (24er Raster, `currentColor`), passend zu hell und dunkel. */
const Svg = ({ children, size = 18 }: { children: React.ReactNode; size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    {children}
  </svg>
);

export const BackIcon = () => (
  <Svg>
    <path d="M19 12H5" />
    <path d="M11 6l-6 6 6 6" />
  </Svg>
);

export const CloseIcon = () => (
  <Svg>
    <path d="M6 6l12 12" />
    <path d="M18 6L6 18" />
  </Svg>
);

export const ClockIcon = () => (
  <Svg>
    <circle cx="12" cy="12" r="9" />
    <path d="M12 7v5l3 2" />
  </Svg>
);

/** Fenster mit Pfeil nach außen. */
export const NewWindowIcon = () => (
  <Svg>
    <path d="M14 4h6v6" />
    <path d="M20 4l-8 8" />
    <path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4" />
  </Svg>
);

/** Aus zwei Spalten wird eine: Pfeile auseinander. */
export const PromoteIcon = () => (
  <Svg>
    <path d="M4 12h16" />
    <path d="M8 8l-4 4 4 4" />
    <path d="M16 8l4 4-4 4" />
  </Svg>
);

export const CheckIcon = () => (
  <Svg size={16}>
    <path d="M5 12l5 5 9-10" />
  </Svg>
);

export const SaveIcon = () => (
  <Svg size={16}>
    <path d="M5 4h11l3 3v13H5z" />
    <path d="M8 4v5h7V4" />
    <path d="M8 20v-6h8v6" />
  </Svg>
);

/** Zeichen für den Stand des Abgleichs; die Worte stehen immer daneben oder im Namen des Knopfs. */
export const SyncIcon = ({ kind }: { kind: SyncKind }) => (
  <span className={`wl-syncicon wl-syncicon--${kind}`}>
    <Svg size={18}>
      {kind === 'synced' ? (
        <>
          <circle cx="12" cy="12" r="9" />
          <path d="M8 12.5l2.7 2.7L16 9.5" />
        </>
      ) : kind === 'syncing' || kind === 'busy' ? (
        <>
          <path d="M20 11a8 8 0 0 0-14.3-4L4 9" />
          <path d="M4 4v5h5" />
          <path d="M4 13a8 8 0 0 0 14.3 4L20 15" />
          <path d="M20 20v-5h-5" />
        </>
      ) : kind === 'waiting' ? (
        <>
          <circle cx="12" cy="12" r="9" />
          <path d="M12 7v5l3 2" />
        </>
      ) : kind === 'paused' ? (
        <>
          <circle cx="12" cy="12" r="9" />
          <path d="M10 9v6M14 9v6" />
        </>
      ) : kind === 'action' ? (
        <>
          <path d="M12 3.5L2.5 20h19z" />
          <path d="M12 10v4.5M12 17.3v.2" />
        </>
      ) : (
        <>
          <circle cx="12" cy="12" r="9" />
          <path d="M5.6 5.6l12.8 12.8" />
        </>
      )}
    </Svg>
  </span>
);
