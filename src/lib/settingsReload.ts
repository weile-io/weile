import { useCallback, useEffect, useRef } from 'react';
import type { WeileApi } from '../api/types';

/**
 * Hält eine Ansicht auf dem Stand der geteilten Einstellungen: `read` läuft beim Öffnen und bei jedem `settings-changed`,
 * `show` bekommt das Ergebnis, `failed` den Fehler. Geschrieben wird dabei nie.
 *
 * Eigenes Speichern läuft über die zurückgegebene Funktion: Was davor oder währenddessen gelesen wurde, kennt den neuen
 * Wert vielleicht nicht und wird nicht gezeigt. Danach wird neu gelesen, auch nach einem Fehler.
 */
export function useSettingsReload<T>(api: Pick<WeileApi, 'onSettingsChanged'>, read: () => Promise<T>, show: (value: T) => void, failed: (e: unknown) => void) {
  const view = useRef({ read, show, failed });
  view.current = { read, show, failed };
  // `turn`: Nur die jüngste Antwort zählt. `saving`: laufende eigene Speicherungen.
  const state = useRef({ turn: 0, saving: 0, load: () => {} });

  useEffect(() => {
    const s = state.current;
    const load = () => {
      if (s.saving > 0) return; // danach ohnehin
      const turn = ++s.turn;
      view.current.read().then(
        (value) => turn === s.turn && view.current.show(value),
        (e) => turn === s.turn && view.current.failed(e),
      );
    };
    s.load = load;
    load();
    const off = api.onSettingsChanged(load);
    return () => {
      off();
      s.turn++;
      s.load = () => {};
    };
  }, [api]);

  return useCallback(async <R>(save: () => Promise<R>): Promise<R> => {
    const s = state.current;
    s.turn++;
    s.saving++;
    try {
      return await save();
    } finally {
      s.saving--;
      s.load();
    }
  }, []);
}
