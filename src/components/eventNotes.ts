import { useCallback, useEffect, useRef, useState } from 'react';
import type { DocumentMeta, WeileApi } from '../api/types';

/** So lange werden Meldungen gesammelt, bevor neu gelesen wird. */
const COLLECT_MS = 300;

/** Die anderen Notizen zum Termin von `doc`; gelesen, sobald sie dasteht, und wenn sich anderswo etwas ändert. */
export function useEventNotes(api: WeileApi, id: string, doc: { deletedAt: number | null } | null): DocumentMeta[] {
  const [notes, setNotes] = useState<DocumentMeta[]>([]);
  const ready = doc !== null;
  const trashed = ready && doc.deletedAt !== null;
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
    // Beim eigenen Speichern kommen `sync-changed` und die eigene Kennung: Daran ändert sich hier nichts. Papierkorb und
    // Zurückholen auf diesem Gerät meldet `calendar-changed`.
    const offs = [api.onCalendarChanged(soon), api.onDocumentsChanged((changed) => changed !== id && soon())];
    return () => {
      asked.current++;
      clearTimeout(later);
      offs.forEach((off) => off());
    };
  }, [api, id, ready, trashed, read]);
  useEffect(() => () => setNotes([]), [id]);
  return notes;
}
