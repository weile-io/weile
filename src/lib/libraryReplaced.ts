// Wurde die Bibliothek ersetzt, während dieses Fenster noch die alte zeigt? Dann lehnt die App jedes
// Schreiben ab (`library_replaced`), und nur Neuladen hilft.

import { useEffect, useState } from 'react';
import type { WeileApi } from '../api/types';

/** Laufende oder gelungene Wechsel aus diesem Fenster: Es lädt gleich selbst neu. */
const own = new WeakMap<WeileApi, number>();
/** Fragen nach dem Ende eines gescheiterten Wechsels noch einmal: Er kann nach dem Ersetzen gescheitert sein. */
const recheck = new Set<() => void>();

/** Führt einen Wechsel der Bibliothek aus. `switched`: ob er stattfand (nicht etwa abgebrochen wurde). */
export async function replacingLibrary<T>(api: WeileApi, run: () => Promise<T>, switched: (result: T) => boolean = () => true): Promise<T> {
  const add = (n: number) => own.set(api, (own.get(api) ?? 0) + n);
  add(1);
  try {
    const result = await run();
    if (!switched(result)) add(-1);
    return result;
  } catch (e) {
    add(-1);
    recheck.forEach((f) => f());
    throw e;
  }
}

/** `generation` aus dem Zustand des Abgleichs; in Notizfenstern gibt es ihn nicht. */
export function useLibraryReplaced(api: WeileApi, generation?: number | null): boolean {
  const [replaced, setReplaced] = useState(false);
  useEffect(() => {
    let alive = true;
    let known = false; // ersetzt, aber womöglich von diesem Fenster aus
    const show = () => alive && known && !own.get(api) && setReplaced(true);
    const note = () => {
      known = true;
      show();
    };
    const off = api.onLibraryReplaced(note);
    recheck.add(show);
    if (generation != null)
      api.libraryGeneration().then(
        (mine) => generation > mine && note(),
        () => {},
      );
    return () => {
      alive = false;
      recheck.delete(show);
      off();
    };
  }, [api, generation]);
  return replaced;
}
