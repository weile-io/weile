import { useCallback, useEffect, useRef, useState } from 'react';
import type { DocumentMeta, WeileApi } from '../api/types';

/** So lange werden Meldungen gesammelt, bevor neu gelesen wird. */
const COLLECT_MS = 300;

/** Die anderen Notizen zum Termin dieser Notiz; gelesen, sobald sie dasteht (`ready`), und wenn sich anderswo etwas ändert. */
export function useEventNotes(api: WeileApi, id: string, ready: boolean): DocumentMeta[] {
  const [notes, setNotes] = useState<DocumentMeta[]>([]);
  const asked = useRef(0);
  const read = useCallback(() => {
    const mine = ++asked.current;
    api.eventNoteSiblings(id).then(
      (list) => mine === asked.current && setNotes((old) => (list.length || old.length ? list : old)),
      () => {}, // beim nächsten Anlass noch einmal
    );
  }, [api, id]);
  useEffect(() => {
    if (!ready) return;
    read();
    let later: ReturnType<typeof setTimeout> | undefined;
    const soon = () => {
      later ??= setTimeout(() => {
        later = undefined;
        read();
      }, COLLECT_MS);
    };
    // In den Papierkorb und zurück meldet nur `sync-changed`, auch ohne Abgleich.
    const offs = [api.onCalendarChanged(soon), api.onDocumentsChanged(soon), api.onSyncChanged(soon)];
    return () => {
      asked.current++;
      clearTimeout(later);
      offs.forEach((off) => off());
    };
  }, [api, ready, read]);
  useEffect(() => () => setNotes([]), [id]);
  return notes;
}
