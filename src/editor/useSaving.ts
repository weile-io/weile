import { useEffect, useRef } from 'react';
import type { AdoptedOver, BlockJson, DocumentHeads, LoadedDocument, MergedDocument, SaveBase, WeileApi } from '../api/types';
import { t } from '../i18n';
import { blockKey } from '../lib/blocks';
import { onlyChoices, type OwnChoice } from '../lib/conflicts';
import { adoptedOver, editBase, mergedBase, savedBase, saveBase, toSend, type EditBase } from '../lib/editBase';
import { liveMerge, type Step } from '../lib/liveMerge';
import { ADOPT_PAUSE_MS, markFailed, markPending, markSaved, registerFlusher, reportFailure, trackSave } from '../lib/pendingSaves';
import { documentNotFound } from '../lib/questions';
import { plainText } from './plainText';

export const SAVE_DELAY_MS = 800;

export interface SavingProps {
  api: WeileApi;
  documentId: string;
  initialBlocks: BlockJson[];
  /** Marken zu `initialBlocks`, zusammen geladen. Ohne sie speichert der Editor nichts (Historie). */
  heads?: DocumentHeads;
  /** Marke des Titels; die Ansicht führt sie, weil sie den Titel speichert. */
  titleBase?: { readonly current: { heads: string } };
  /**
   * Nach jedem Speichern, das etwas geändert hat (z. B. um Tags neu zu laden). `deferred`: Speichern
   * nach einer Tipp-Pause; wer darauf teure Dinge neu lädt, sollte das selbst noch etwas aufschieben.
   */
  onSaved?: (deferred: boolean) => void;
  onError?: (message: string) => void;
  /** Eine Speicherung brachte mehr zurück als das Gesendete; der Editor übernimmt die Blöcke selbst. */
  onMerged?: (merged: MergedDocument) => void;
  /**
   * Der Editor hat einen Stand der Bibliothek übernommen; `changed`: Man sieht jetzt etwas, das nicht hier eingegeben
   * wurde. `over`: für `syncAdoptedFrom`; `null`: Es war nur die eigene Wahl (`ownChoices`).
   */
  onAdopted?: (changed: boolean, over: AdoptedOver | null) => void;
  /** Hier gewählte Fassung eines Blocks, bis der Editor sie zeigt; dann `null`. */
  ownChoices?: { current: OwnChoice[] };
  /** Der bearbeitbare Editor ist da bzw. (`null`) wieder weg. */
  onLive?: (editor: LiveEditor | null) => void;
  /** Das Speichern beim Schließen des Editors scheiterte; der Text steht danach nirgends mehr. */
  onLost?: (text: string) => void;
  /** Das Speichern ergab: Die Notiz ist endgültig gelöscht. */
  onGone?: () => void;
  /** Wird mit einer Funktion belegt, die den Text liefert, solange er nicht gespeichert ist; mit `sending` auch, was gerade geschrieben wird. */
  unsavedRef?: { current: ((sending?: boolean) => string | null) | null };
  /** Wird mit einer Funktion belegt, die ausstehende Änderungen sofort speichert. */
  flushRef?: { current: (() => Promise<void>) | null };
}

export interface LiveEditor {
  /**
   * Speichert Offenes, lädt mit `load` und übernimmt den Stand nach der Tipp-Pause. `clean`: Hier steht nichts, was darin
   * fehlt.
   */
  refresh: (load: () => Promise<LoadedDocument>) => Promise<{ doc: LoadedDocument; clean: boolean }>;
}

/** Was die Blöcke zeigt und bearbeiten lässt: BlockNote (`Editor`) oder das Canvas (`CanvasEditor`). */
export interface Surface {
  /** Wechselt genau dann, wenn die Oberfläche mit `initialBlocks` neu anfängt. */
  key: unknown;
  document: () => BlockJson[];
  get: (id: string) => BlockJson | undefined;
  /** `blocks`, wie die Oberfläche sie nach dem Laden zeigt; `live`: was sie jetzt zeigt. */
  asShown: (blocks: BlockJson[], live: BlockJson[]) => BlockJson[];
  /** Übernimmt Eingespieltes, ohne es als Eingabe zu zählen. */
  apply: (steps: Step[]) => void;
  /** Läuft etwas, das eine Übernahme zerstören würde (Ziehen, Menü, Eingabemethode)? */
  busy: () => boolean;
  /** Räumt vor dem Speichern auf; `isKnown`: der Inhalt, zu dem die ID gehört. */
  beforeSave?: (isKnown: (b: BlockJson) => boolean) => void;
}

export interface Saving {
  /** Ändert gerade eine Übernahme das Dokument? Dann ist es keine Eingabe. */
  adopting: () => boolean;
  /** Nach jeder Eingabe: speichert nach der Tipp-Pause. */
  changed: () => void;
  /** Eine Änderung, die das Backend schon gespeichert hat: ausführen, sobald sie nicht stört, und gleich speichern. */
  fromOutside: (change: () => void) => void;
  /** Speichert sofort, auch wenn `changed` nicht kam. */
  saveNow: () => Promise<void>;
}

/**
 * Speichern und Übernehmen, gleich für jede Oberfläche: speichert entprellt den kompletten Block-Baum über die API (den
 * Block-Vergleich macht das Backend) und zeigt, was von anderen Geräten kommt, sobald es nicht stört.
 */
export function useSaving(surface: Surface, props: SavingProps): Saving {
  const { api, documentId, initialBlocks, heads, titleBase, onSaved, onError, onMerged, onAdopted, onLive, onLost, onGone, unsavedRef, ownChoices, flushRef } = props;
  const view = useRef(surface);
  view.current = surface;
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const dirty = useRef(false);
  const gone = useRef(false);
  const cbs = useRef({ onSaved, onError, onMerged, onAdopted, onLost, onGone });
  cbs.current = { onSaved, onError, onMerged, onAdopted, onLost, onGone };

  // Wovon die nächste Speicherung ausgeht (lib/editBase). Der leere Absatz, den BlockNote für eine leere Notiz anlegt,
  // steht in keiner Bibliothek und gehört nicht dazu: Er ist neu, sobald gespeichert wird.
  const baseOf = useRef<unknown>(null);
  const base = useRef<EditBase | null>(null);
  // Der Stand der letzten Übernahme, ohne die eigenen Speicherungen seither: Dagegen fällt auf, was wieder dazukam.
  const seen = useRef<EditBase | null>(null);
  if (baseOf.current !== surface.key) {
    baseOf.current = surface.key;
    base.current = heads ? editBase({ blocks: initialBlocks.length ? surface.document() : [], raw: initialBlocks, heads }) : null;
    seen.current = base.current;
  }

  // Eingespieltes, das auf die Tipp-Pause wartet. `sent`: was der Editor zeigte, als er es sandte (`answer`) oder zu laden begann.
  const waiting = useRef<{ answer: boolean; sent: BlockJson[]; merged: Pick<MergedDocument, 'blocks' | 'heads'> } | null>(null);
  const pause = useRef<ReturnType<typeof setTimeout> | null>(null);
  const typedAt = useRef(-Infinity);
  // Änderungen am Dokument, die keine Eingaben sind.
  const adopting = useRef(false);
  const quietly = (change: () => void) => {
    adopting.current = true;
    try {
      change();
    } finally {
      adopting.current = false;
    }
  };
  // Zählt Speicherungen und Übernahmen: Was davor geladen wurde, ist danach überholt.
  const turn = useRef(0);
  const saving = useRef<Promise<void> | null>(null);

  // Änderungen von außen, die das Backend schon gespeichert hat (`outside`).
  const changes = useRef<(() => void)[]>([]);

  /** Kam alles, was seit `before` anders ist, von eigenen Wahlen? Was der Editor davon zeigt, ist erledigt. */
  const chosen = useRef((_before: BlockJson[]): boolean => false);
  chosen.current = (before) => {
    if (!ownChoices?.current.length) return false;
    const shown = ownChoices.current.flatMap(({ id, block }) => {
      const there = view.current.get(id);
      const choice = { id, block: block && view.current.asShown([{ ...block, id, children: [] }], [])[0] };
      return (choice.block ? there && blockKey(there) === blockKey(choice.block) : !there) ? [choice] : [];
    });
    ownChoices.current = ownChoices.current.filter((c) => !shown.some((s) => s.id === c.id));
    return shown.length > 0 && onlyChoices(before, view.current.document(), shown);
  };

  /** Übernimmt, was wartet, sobald es nicht stört, und danach die Änderungen von außen. Sonst versucht es das später wieder. */
  const adopt = useRef(() => {});
  adopt.current = () => {
    if (pause.current) clearTimeout(pause.current);
    pause.current = null;
    // Eine laufende Speicherung bringt den neueren Stand mit und stößt danach wieder an.
    if (saving.current || gone.current || !(waiting.current || changes.current.length)) return;
    const typing = changes.current.length ? 0 : ADOPT_PAUSE_MS - (performance.now() - typedAt.current);
    const wait = view.current.busy() ? ADOPT_PAUSE_MS : typing;
    if (wait > 0) {
      pause.current = setTimeout(() => adopt.current(), wait);
      return;
    }
    if (waiting.current && base.current) {
      const { answer, sent, merged } = waiting.current;
      waiting.current = null;
      turn.current++;
      try {
        const live = view.current.document();
        const blocks = view.current.asShown(merged.blocks, live);
        const { steps, kept } = liveMerge(sent, live, blocks, answer ? null : base.current.pairs);
        if (steps.length) quietly(() => view.current.apply(steps));
        const own = steps.length > 0 && chosen.current(live);
        base.current = mergedBase(base.current, { blocks, raw: merged.blocks, heads: merged.heads }, kept);
        const over = adoptedOver(seen.current ?? base.current, base.current);
        seen.current = base.current;
        cbs.current.onAdopted?.(steps.length > 0, own ? null : over);
      } catch (e) {
        // Nicht darstellbar: Die Paare bleiben, also überschreibt die nächste Speicherung nichts davon.
        cbs.current.onError?.(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
      }
    }
    if (!changes.current.length) return;
    changes.current.splice(0).forEach((change) => change());
    // Auch speichern, wenn sie schon dastanden: Erst dann stehen sie nicht mehr aus (open_docs.rs).
    dirty.current = true;
    void flush.current(false);
  };
  const outside = useRef((change: () => void) => {
    changes.current.push(change);
    adopt.current();
  });
  const given = useRef((_blocks: BlockJson[]): SaveBase | null => null);
  given.current = (blocks) => base.current && saveBase({ ...base.current, meta: titleBase?.current.heads ?? base.current.meta }, blocks);

  const save = useRef(async (_deferred: boolean) => {});
  save.current = async (deferred) => {
    if (!base.current) return;
    const { pairs } = base.current;
    quietly(() =>
      view.current.beforeSave?.((b) => {
        const before = pairs.get(b.id)?.before;
        return !!before && blockKey(before) === blockKey(b);
      }),
    );
    dirty.current = false;
    turn.current++;
    const blocks = view.current.document();
    const from = given.current(blocks)!;
    try {
      const result = await api.saveDocument(documentId, toSend(base.current, blocks), from);
      base.current = savedBase(base.current, blocks, from, result);
      waiting.current = result.merged ? { answer: true, sent: blocks, merged: result.merged } : null;
      if (result.merged) cbs.current.onMerged?.(result.merged);
      if (!dirty.current) markSaved(`doc:${documentId}`);
      // Nichts geändert (z. B. getippt und wieder gelöscht): nichts neu zu laden.
      const changed = result.created.length + result.updated.length + result.deleted.length > 0 || result.structureChanged;
      if (changed) cbs.current.onSaved?.(deferred);
    } catch (e) {
      dirty.current = true;
      markFailed(`doc:${documentId}`);
      if (documentNotFound(e)) cbs.current.onGone?.();
      else reportFailure(`doc:${documentId}`, () => cbs.current.onError?.(t('Speichern fehlgeschlagen: {e}', { e: String(e) })));
    }
  };

  // Eine Speicherung nach der anderen: Erst die Antwort sagt der nächsten, wovon sie ausgeht.
  const again = useRef<{ deferred: boolean } | null>(null);
  const flush = useRef((_deferred = true): Promise<void> => Promise.resolve());
  flush.current = (deferred = true) => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    if (saving.current) {
      again.current = { deferred: deferred && (again.current?.deferred ?? true) };
      return saving.current;
    }
    if (!dirty.current) return Promise.resolve();
    const run = async () => {
      for (let next: { deferred: boolean } | null = { deferred }; next && dirty.current; next = again.current) {
        again.current = null;
        await save.current(next.deferred);
      }
      again.current = null;
      saving.current = null;
      if (gone.current && dirty.current) cbs.current.onLost?.(plainText(view.current.document()));
      adopt.current();
    };
    const running = run();
    saving.current = running;
    return trackSave(running, documentId);
  };

  useEffect(() => {
    if (!flushRef) return;
    flushRef.current = () => flush.current();
    return () => {
      flushRef.current = null;
    };
  }, [flushRef]);

  useEffect(() => {
    if (!unsavedRef) return;
    unsavedRef.current = (sending) => (dirty.current || (sending && saving.current) ? plainText(view.current.document()) : null);
    return () => {
      unsavedRef.current = null;
    };
  }, [unsavedRef]);

  useEffect(() => {
    if (!onLive) return;
    onLive({
      refresh: async (load) => {
        for (;;) {
          await flush.current();
          if (saving.current) continue; // `adopt` hat gleich die nächste begonnen: Ob sie gelingt, ist offen
          const [seen, sent, clean] = [turn.current, view.current.document(), !dirty.current];
          const doc = await load();
          if (turn.current !== seen) continue; // inzwischen gespeichert oder übernommen
          if (clean) {
            waiting.current = { answer: false, sent, merged: doc };
            adopt.current();
          }
          return { doc, clean: clean && !dirty.current };
        }
      },
    });
    return () => onLive(null);
  }, [onLive]);

  // Vor dem Beenden der App bzw. Verstecken des Fensters sofort speichern (lib/pendingSaves).
  useEffect(() => registerFlusher(() => flush.current()), []);

  useEffect(() => {
    const save = () => void flush.current();
    // Läuft noch eine Speicherung, käme die nächste zu spät: gleich mitschicken. Schlimmstenfalls bleibt eine Fassung wählbar.
    const unload = () => {
      const blocks = view.current.document();
      const from = saving.current && dirty.current && given.current(blocks);
      if (from) api.saveDocument(documentId, toSend(base.current!, blocks), from).catch(() => {});
      save();
    };
    window.addEventListener('beforeunload', unload);
    document.addEventListener('visibilitychange', save);
    gone.current = false;
    return () => {
      gone.current = true;
      window.removeEventListener('beforeunload', unload);
      if (pause.current) clearTimeout(pause.current);
      document.removeEventListener('visibilitychange', save);
      save(); // beim Verlassen des Dokuments sofort speichern
    };
  }, [api, documentId, surface.key]);

  const current = useRef(documentId);
  current.current = documentId;
  const handle = useRef<Saving>({
    adopting: () => adopting.current,
    changed: () => {
      typedAt.current = performance.now();
      dirty.current = true;
      markPending(`doc:${current.current}`);
      if (timer.current) clearTimeout(timer.current);
      timer.current = setTimeout(() => void flush.current(), SAVE_DELAY_MS);
    },
    fromOutside: (change) => outside.current(change),
    saveNow: () => {
      dirty.current = true;
      return flush.current(false);
    },
  });
  return handle.current;
}
