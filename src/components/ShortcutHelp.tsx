import { useEffect, useState } from "react";
import type {
  BackgroundStatus,
  ContextApi,
  QuickNoteStatus,
} from "../api/types";
import {
  acceleratorFromEvent,
  acceleratorLabel,
  keyLabel,
  SHORTCUTS,
} from "../lib/keys";

interface Props {
  api: ContextApi;
  onClose: () => void;
}

/** Systemweites Kürzel für die Schnellnotiz: Anzeige, Status und Ändern per Aufzeichnen. */
function QuickNoteSettings({ api }: { api: ContextApi }) {
  const [status, setStatus] = useState<QuickNoteStatus | null | undefined>(
    undefined,
  ); // undefined = lädt
  const [recording, setRecording] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    api.quickNoteStatus().then(setStatus, (e) => {
      setStatus(null);
      setFailure(String(e));
    });
  }, [api]);

  const apply = async (acc: string) => {
    setRecording(false);
    setBusy(true);
    setFailure(null);
    try {
      setStatus(await api.setQuickNoteShortcut(acc));
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(false);
    }
  };

  if (status === undefined) return null;

  return (
    <section className="ctx-help__quick" aria-label="Schnellnotiz">
      <h3 className="ctx-help__subtitle">Schnellnotiz (systemweit)</h3>
      {status === null ? (
        <p className="ctx-hint">
          Nur in der Desktop-App verfügbar.{failure && ` (${failure})`}
        </p>
      ) : (
        <>
          <p className="ctx-hint">
            Legt von überall ein neues Dokument mit dem Zeitpunkt des
            Tastendrucks an und holt context nach vorn – solange die App läuft
            (auch minimiert oder im Hintergrund).
          </p>
          <dl className="ctx-help__list">
            <div className="ctx-help__row">
              <dt>
                <kbd>{acceleratorLabel(status.shortcut)}</kbd>
              </dt>
              <dd className="ctx-help__quickstate">
                <span>{status.active ? "aktiv" : "nicht aktiv"}</span>
                {recording ? (
                  <input
                    autoFocus
                    readOnly
                    className="ctx-help__recorder"
                    aria-label="Neue Tastenkombination drücken"
                    placeholder="Kombination drücken … (Esc: abbrechen)"
                    onBlur={() => setRecording(false)}
                    onKeyDown={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      if (e.key === "Escape") {
                        setRecording(false);
                        return;
                      }
                      const acc = acceleratorFromEvent(e.nativeEvent);
                      if (acc) void apply(acc);
                    }}
                  />
                ) : (
                  <button
                    type="button"
                    className="ctx-btn ctx-btn--small"
                    disabled={busy}
                    onClick={() => setRecording(true)}
                  >
                    Ändern …
                  </button>
                )}
              </dd>
            </div>
          </dl>
          {status.error && (
            <p className="ctx-hint ctx-hint--error">{status.error}</p>
          )}
          {failure && <p className="ctx-hint ctx-hint--error">{failure}</p>}
          {status.note && <p className="ctx-hint">{status.note}</p>}
        </>
      )}
    </section>
  );
}

/** Einstellung: Schließen des Fensters versteckt nur (App läuft weiter) oder beendet. */
function BackgroundSettings({ api }: { api: ContextApi }) {
  const [status, setStatus] = useState<BackgroundStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    api.backgroundStatus().then(setStatus, (e) => setFailure(String(e)));
  }, [api]);

  if (!status && !failure) return null;

  const change = async (enabled: boolean) => {
    setFailure(null);
    try {
      setStatus(await api.setRunInBackground(enabled));
    } catch (e) {
      setFailure(String(e));
    }
  };

  return (
    <section className="ctx-help__quick" aria-label="Im Hintergrund">
      <h3 className="ctx-help__subtitle">Im Hintergrund</h3>
      {status && (
        <label className="ctx-help__check">
          <input
            type="checkbox"
            checked={status.enabled}
            onChange={(e) => void change(e.target.checked)}
          />
          Beim Schließen des Fensters im Hintergrund weiterlaufen
        </label>
      )}
      <p className="ctx-hint">
        Das Fenster kommt über das Tray-Symbol (macOS: Dock oder Menüleiste)
        oder durch erneutes Starten zurück. Beenden mit{" "}
        <kbd>{keyLabel("Mod+Q")}</kbd>.
      </p>
      {failure && <p className="ctx-hint ctx-hint--error">{failure}</p>}
    </section>
  );
}

/** Übersicht der Tastenkürzel (Strg/⌘ + /). */
export function ShortcutHelp({ api, onClose }: Props) {
  return (
    <div
      className="ctx-palette__backdrop"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        className="ctx-palette ctx-help"
        role="dialog"
        aria-modal="true"
        aria-label="Tastenkürzel"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            onClose();
          }
        }}
      >
        <div className="ctx-help__head">
          <h2 className="ctx-help__title">Tastenkürzel</h2>
          <button
            type="button"
            className="ctx-btn ctx-btn--quiet"
            autoFocus
            onClick={onClose}
          >
            Schließen
          </button>
        </div>
        <dl className="ctx-help__list">
          {SHORTCUTS.map((s) => (
            <div key={s.combo + s.label} className="ctx-help__row">
              <dt>
                <kbd>{keyLabel(s.combo)}</kbd>
              </dt>
              <dd>{s.label}</dd>
            </div>
          ))}
        </dl>
        <QuickNoteSettings api={api} />
        <BackgroundSettings api={api} />
      </div>
    </div>
  );
}
