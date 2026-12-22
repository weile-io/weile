// Wurde die Bibliothek ersetzt, während dieses Fenster noch die alte zeigt? Dann lehnt die App jedes
// Schreiben ab (`library_replaced`), und nur Neuladen hilft.

import { useEffect, useState } from 'react';
import type { WeileApi } from '../api/types';

/** Laufende oder gelungene Wechsel aus diesem Fenster: Es lädt gleich selbst neu. */
const own = new WeakMap<WeileApi, number>();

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
    throw e;
  }
}

/** `generation` aus dem Zustand des Abgleichs; in Notizfenstern gibt es ihn nicht. */
export function useLibraryReplaced(api: WeileApi, generation?: number | null): boolean {
  const [replaced, setReplaced] = useState(false);
  useEffect(() => {
    let alive = true;
    const note = () => alive && !own.get(api) && setReplaced(true);
    const off = api.onLibraryReplaced(note);
    if (generation != null)
      api.libraryGeneration().then(
        (mine) => generation > mine && note(),
        () => {},
      );
    return () => {
      alive = false;
      off();
    };
  }, [api, generation]);
  return replaced;
}
