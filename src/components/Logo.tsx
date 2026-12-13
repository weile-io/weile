import { useId } from 'react';

/**
 * Logo von Weile: Punkt auf einer Zeitlinie mit zwei Ringen („zeitlich nah“). Gleiche Zeichnung wie
 * `src-tauri/icons/source.svg`, ohne den Rand des App-Symbols.
 */
export function Logo({ size = 24, title }: { size?: number; title?: string }) {
  const id = useId();
  return (
    <svg
      width={size}
      height={size}
      viewBox="100 100 824 824"
      role={title ? 'img' : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
      className="ctx-logo"
    >
      <defs>
        <linearGradient id={`${id}-bg`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#3567e6" />
          <stop offset="1" stopColor="#1d46b8" />
        </linearGradient>
      </defs>
      <rect x="100" y="100" width="824" height="824" rx="185" fill={`url(#${id}-bg)`} />
      <line x1="190" y1="512" x2="834" y2="512" stroke="#fff" strokeOpacity="0.55" strokeWidth="22" strokeLinecap="round" />
      <circle cx="512" cy="512" r="232" fill="none" stroke="#fff" strokeOpacity="0.22" strokeWidth="20" />
      <circle cx="512" cy="512" r="150" fill="none" stroke="#fff" strokeOpacity="0.45" strokeWidth="22" />
      <circle cx="512" cy="512" r="72" fill="#ffc65a" />
    </svg>
  );
}
