import { useEffect, useState } from 'react';
import type { BlockVersion, ContextApi } from '../api/types';
import { docLinkStore } from '../editor/docLinkStore';
import { blockText, blockTypeLabel } from '../lib/blocks';
import { wordDiff } from '../lib/diff';
import { formatDay, formatDue, formatTime } from '../lib/time';

interface Props {
  api: ContextApi;
  documentId: string;
  blockId: string;
  /** Ohne Wiederherstellen (z. B. Dokument im Papierkorb). */
  readOnly?: boolean;
  onRestore: (versionId: number) => Promise<void>;
  onClose: () => void;
}

const label = (id: string) => docLinkStore.label(id) ?? 'Dokument';
const textOf = (v: BlockVersion) =>
  v.block ? blockText(v.block, label, (at, allDay) => formatDue({ at, allDay }, Date.now())) : '';

function when(v: BlockVersion): string {
  const from = `${formatDay(v.at)}, ${formatTime(v.at)}`;
  return v.until - v.at >= 60_000 ? `${from} – ${formatTime(v.until)}` : from;
}

/** Alle Fassungen eines Blocks, neueste oben, jeweils mit Wort-Diff zur Fassung davor. */
export function BlockHistory({ api, documentId, blockId, readOnly, onRestore, onClose }: Props) {
  const [versions, setVersions] = useState<BlockVersion[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState<number | null>(null);

  useEffect(() => {
    let alive = true;
    api.blockHistory(documentId, blockId).then(
      (v) => alive && setVersions(v),
      (e) => alive && setFailure(`Verlauf konnte nicht geladen werden: ${String(e)}`),
    );
    return () => {
      alive = false;
    };
  }, [api, documentId, blockId]);

  const restore = async (versionId: number) => {
    setBusy(versionId);
    setFailure(null);
    try {
      await onRestore(versionId);
    } catch (e) {
      setFailure(`Wiederherstellen fehlgeschlagen: ${String(e)}`);
      setBusy(null);
    }
  };

  // Neueste oben; Vergleich jeweils mit der letzten vorhandenen (nicht gelöschten) Fassung davor.
  const rows = (versions ?? []).map((v, i, all) => {
    const prev = all
      .slice(0, i)
      .reverse()
      .find((p) => !p.deleted);
    return { v, prev, current: i === all.length - 1 };
  });
  rows.reverse();

  return (
    <div className="ctx-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="ctx-palette ctx-help ctx-blockhistory"
        role="dialog"
        aria-modal="true"
        aria-label="Verlauf dieses Blocks"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onClose();
          }
        }}
      >
        <div className="ctx-help__head">
          <h2 className="ctx-help__title">Verlauf dieses Blocks</h2>
          <button type="button" className="ctx-btn ctx-btn--quiet" autoFocus onClick={onClose}>
            Schließen
          </button>
        </div>
        {failure && (
          <p className="ctx-blockhistory__error" role="alert">
            {failure}
          </p>
        )}
        {versions === null && !failure && <p className="ctx-hint ctx-blockhistory__msg">Lädt …</p>}
        {versions?.length === 0 && <p className="ctx-hint ctx-blockhistory__msg">Noch keine gespeicherte Fassung.</p>}
        {versions && versions.length > 0 && (
          <ol className="ctx-blockhistory__list" aria-label="Fassungen">
            {rows.map(({ v, prev, current }) => {
              const typeChanged = prev?.block && v.block && blockTypeLabel(prev.block) !== blockTypeLabel(v.block);
              const state = v.deleted ? 'Entfernt' : !prev ? 'Angelegt' : current ? 'Aktuell' : 'Geändert';
              return (
                <li key={v.versionId} className="ctx-blockhistory__item" aria-label={`${state}, ${when(v)}`}>
                  <div className="ctx-blockhistory__meta">
                    <span className="ctx-blockhistory__when">{when(v)}</span>
                    <span className={`ctx-blockhistory__state ctx-blockhistory__state--${v.deleted ? 'deleted' : current ? 'current' : 'old'}`}>
                      {state}
                    </span>
                    {v.block && (
                      <span className="ctx-blockhistory__type">
                        {typeChanged ? `${blockTypeLabel(prev!.block!)} → ${blockTypeLabel(v.block)}` : blockTypeLabel(v.block)}
                      </span>
                    )}
                  </div>
                  {!v.deleted && (
                    <p className="ctx-blockhistory__text">
                      {prev
                        ? wordDiff(textOf(prev), textOf(v)).map((part, k) =>
                            part.kind === 'same' ? (
                              <span key={k}>{part.text}</span>
                            ) : part.kind === 'added' ? (
                              <ins key={k}>{part.text}</ins>
                            ) : (
                              <del key={k}>{part.text}</del>
                            ),
                          )
                        : textOf(v) || <span className="ctx-hint">(leer)</span>}
                    </p>
                  )}
                  {!readOnly && !current && !v.deleted && (
                    <button
                      type="button"
                      className="ctx-btn ctx-btn--small"
                      disabled={busy !== null}
                      onClick={() => void restore(v.versionId)}
                    >
                      {busy === v.versionId ? 'Stelle wieder her …' : 'Diese Fassung wiederherstellen'}
                    </button>
                  )}
                </li>
              );
            })}
          </ol>
        )}
        <p className="ctx-hint ctx-blockhistory__msg">
          Änderungen innerhalb von 30 Sekunden sind zu einer Fassung zusammengefasst. Wiederherstellen ändert nur diesen
          Block (nicht eingerückte Blöcke darunter) und legt eine neue Fassung an.
        </p>
      </div>
    </div>
  );
}
