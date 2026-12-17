import { useEffect, useState } from 'react';
import type { BlockVersion, WeileApi } from '../api/types';
import { docLinkStore } from '../editor/docLinkStore';
import { blockText, blockTypeLabel } from '../lib/blocks';
import { wordDiff } from '../lib/diff';
import { formatDay, formatDue, formatTime } from '../lib/time';
import { t } from '../i18n';

interface Props {
  api: WeileApi;
  documentId: string;
  blockId: string;
  /** Ohne Wiederherstellen (z. B. Dokument im Papierkorb). */
  readOnly?: boolean;
  onRestore: (versionId: number) => Promise<void>;
  onClose: () => void;
}

const label = (id: string) => docLinkStore.label(id) ?? t('Dokument');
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
      (e) => alive && setFailure(t('Verlauf konnte nicht geladen werden: {e}', { e: String(e) })),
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
      setFailure(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) }));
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
    <div className="wl-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="wl-palette wl-help wl-blockhistory"
        role="dialog"
        aria-modal="true"
        aria-label={t('Verlauf dieses Blocks')}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onClose();
          }
        }}
      >
        <div className="wl-help__head">
          <h2 className="wl-help__title">{t('Verlauf dieses Blocks')}</h2>
          <button type="button" className="wl-btn wl-btn--quiet" autoFocus onClick={onClose}>
            {t('Schließen')}
          </button>
        </div>
        {failure && (
          <p className="wl-blockhistory__error" role="alert">
            {failure}
          </p>
        )}
        {versions === null && !failure && <p className="wl-hint wl-blockhistory__msg">{t('Lädt …')}</p>}
        {versions?.length === 0 && <p className="wl-hint wl-blockhistory__msg">{t('Noch keine gespeicherte Fassung.')}</p>}
        {versions && versions.length > 0 && (
          <ol className="wl-blockhistory__list" aria-label={t('Fassungen')}>
            {rows.map(({ v, prev, current }) => {
              const typeChanged = prev?.block && v.block && blockTypeLabel(prev.block) !== blockTypeLabel(v.block);
              const state = t(v.deleted ? 'Entfernt' : !prev ? 'Angelegt' : current ? 'Aktuell' : 'Geändert');
              return (
                <li
                  key={v.versionId}
                  className="wl-blockhistory__item"
                  aria-label={`${state}${v.byAgent ? `, ${t('von einem KI-Agenten')}` : ''}, ${when(v)}`}
                >
                  <div className="wl-blockhistory__meta">
                    <span className="wl-blockhistory__when">{when(v)}</span>
                    <span className={`wl-blockhistory__state wl-blockhistory__state--${v.deleted ? 'deleted' : current ? 'current' : 'old'}`}>
                      {state}
                    </span>
                    {v.block && (
                      <span className="wl-blockhistory__type">
                        {typeChanged ? `${blockTypeLabel(prev!.block!)} → ${blockTypeLabel(v.block)}` : blockTypeLabel(v.block)}
                      </span>
                    )}
                    {v.byAgent && (
                      <span className="wl-agentmark" title={t('Von einem KI-Agenten geschrieben')}>
                        {t('KI')}
                      </span>
                    )}
                  </div>
                  {!v.deleted && (
                    <p className="wl-blockhistory__text">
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
                        : textOf(v) || <span className="wl-hint">{t('(leer)')}</span>}
                    </p>
                  )}
                  {!readOnly && !current && !v.deleted && (
                    <button
                      type="button"
                      className="wl-btn wl-btn--small"
                      disabled={busy !== null}
                      onClick={() => void restore(v.versionId)}
                    >
                      {busy === v.versionId ? t('Stelle wieder her …') : t('Diese Fassung wiederherstellen')}
                    </button>
                  )}
                </li>
              );
            })}
          </ol>
        )}
        <p className="wl-hint wl-blockhistory__msg">
          {t('Änderungen innerhalb von 30 Sekunden sind zu einer Fassung zusammengefasst. Wiederherstellen ändert nur diesen Block (nicht eingerückte Blöcke darunter) und legt eine neue Fassung an.')}
        </p>
      </div>
    </div>
  );
}
