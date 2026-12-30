import { useCallback, useLayoutEffect, useRef, useState } from 'react';

/** Wo man in einer Liste war (Links, Themen, Personen): damit „Zurück“ genau dorthin führt. */
export interface ListPlace {
  query: string;
  /** Gewählter Tag bzw. gewählte Firma; '' = alles. */
  filter: string;
  scrollY: number;
}

export interface ListPlaceProps {
  /** Frühere Stelle, die beim Öffnen wieder gezeigt wird. */
  place?: ListPlace;
  /** Meldet die aktuelle Stelle, sobald sie sich ändert. */
  onPlace?: (place: ListPlace) => void;
}

/** Suche und Filter einer Liste, samt Stelle. `ready`: Die Liste ist da, es lässt sich hinrollen. */
export function useListPlace({ place, onPlace }: ListPlaceProps, ready: boolean) {
  // Nur der Stand beim Öffnen zählt, spätere Meldungen kommen von hier selbst.
  const [start] = useState(place);
  const [query, showQuery] = useState(start?.query ?? '');
  const [filter, showFilter] = useState(start?.filter ?? '');
  const at = useRef<ListPlace>(start ?? { query: '', filter: '', scrollY: 0 });
  const tell = useRef(onPlace);
  tell.current = onPlace;
  // Gleich melden, nicht erst nach dem Zeichnen: Danach ist die Ansicht vielleicht schon verlassen.
  const note = useCallback((change: Partial<ListPlace>) => {
    at.current = { ...at.current, ...change };
    tell.current?.(at.current);
  }, []);
  const setQuery = useCallback((q: string) => (note({ query: q }), showQuery(q)), [note]);
  const setFilter = useCallback((f: string) => (note({ filter: f }), showFilter(f)), [note]);

  const settled = useRef(!start);
  useLayoutEffect(() => {
    if (settled.current || !ready || !start) return;
    settled.current = true;
    if (window.scrollY !== start.scrollY) window.scrollTo(0, start.scrollY);
  }, [ready, start]);
  // Layout-Effekt: Der Lauscher ist weg, bevor die nächste Ansicht das Fenster nach oben rückt.
  useLayoutEffect(() => {
    const onScroll = () => settled.current && note({ scrollY: window.scrollY });
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => window.removeEventListener('scroll', onScroll);
  }, [note]);

  return { query, setQuery, filter, setFilter, restored: start !== undefined };
}
