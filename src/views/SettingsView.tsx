import { useEffect, useState } from "react";
import type {
  AutostartStatus,
  AgentStatus,
  BackgroundStatus,
  BackupStatus,
  WeileApi,
  LibraryStatus,
  QuickNoteStatus,
  ReminderSettings,
} from "../api/types";
import { acceleratorFromEvent, acceleratorLabel, keyLabel } from "../lib/keys";

/** Systemweites Kürzel für die Schnellnotiz: Anzeige, Status und Ändern per Aufzeichnen. */
function QuickNoteSettings({ api }: { api: WeileApi }) {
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
    <section className="wl-help__quick" aria-label="Schnellnotiz">
      <h3 className="wl-help__subtitle">Schnellnotiz (systemweit)</h3>
      {status === null ? (
        <p className="wl-hint">
          Nur in der Desktop-App verfügbar.{failure && ` (${failure})`}
        </p>
      ) : (
        <>
          <p className="wl-hint">
            Legt von überall ein neues Dokument mit dem Zeitpunkt des
            Tastendrucks an und holt Weile nach vorn – solange die App läuft
            (auch minimiert oder im Hintergrund).
          </p>
          <dl className="wl-help__list">
            <div className="wl-help__row">
              <dt>
                <kbd>{acceleratorLabel(status.shortcut)}</kbd>
              </dt>
              <dd className="wl-help__quickstate">
                <span>{status.active ? "aktiv" : "nicht aktiv"}</span>
                {recording ? (
                  <input
                    autoFocus
                    readOnly
                    className="wl-help__recorder"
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
                    className="wl-btn wl-btn--small"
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
            <p className="wl-hint wl-hint--error">{status.error}</p>
          )}
          {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
          {status.note && <p className="wl-hint">{status.note}</p>}
        </>
      )}
    </section>
  );
}

/** Einstellung: Schließen des Fensters versteckt nur (App läuft weiter) oder beendet. */
function BackgroundSettings({ api }: { api: WeileApi }) {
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
    <section className="wl-help__quick" aria-label="Im Hintergrund">
      <h3 className="wl-help__subtitle">Im Hintergrund</h3>
      {status && (
        <label className="wl-help__check">
          <input
            type="checkbox"
            checked={status.enabled}
            onChange={(e) => void change(e.target.checked)}
          />
          Beim Schließen des Fensters im Hintergrund weiterlaufen
        </label>
      )}
      <p className="wl-hint">
        Das Fenster kommt über das Tray-Symbol (macOS: Dock oder Menüleiste)
        oder durch erneutes Starten zurück. Beenden mit{" "}
        <kbd>{keyLabel("Mod+Q")}</kbd>.
      </p>
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}

/** Befehl, mit dem Claude Code den Server einträgt (Syntax laut Claude-Code-Doku, Abschnitt MCP). */
export function claudeCodeCommand(url: string, token: string): string {
  return `claude mcp add --transport http weile ${url} --header "Authorization: Bearer ${token}"`;
}

/** Zugang für KI-Agenten über MCP: ein/aus, Schreibrecht, Adresse und Token. */
function AgentSettings({ api }: { api: WeileApi }) {
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [showToken, setShowToken] = useState(false);
  const [copied, setCopied] = useState(false);
  const [port, setPort] = useState("");

  useEffect(() => {
    api.agentStatus().then(
      (s) => {
        setStatus(s);
        if (s) setPort(String(s.port));
      },
      (e) => setFailure(String(e)),
    );
  }, [api]);

  if (!status && !failure) return null;

  const run = async (f: () => Promise<AgentStatus>) => {
    setFailure(null);
    setCopied(false);
    try {
      const next = await f();
      setStatus(next);
      setPort(String(next.port));
    } catch (e) {
      setFailure(String(e));
    }
  };
  const applyPort = () => {
    const n = Number(port);
    if (!Number.isInteger(n) || n < 1024 || n > 65535) {
      setFailure("Der Port muss eine ganze Zahl zwischen 1024 und 65535 sein.");
      return;
    }
    if (status && n !== status.port) void run(() => api.setAgentPort(n));
  };
  const command = status?.url && status.token ? claudeCodeCommand(status.url, status.token) : null;
  const copy = async () => {
    if (!command) return;
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
    } catch {
      setFailure("Kopieren nicht möglich – den Befehl bitte im Feld markieren.");
    }
  };

  return (
    <section className="wl-help__quick" aria-label="Zugang für KI-Agenten">
      <h3 className="wl-help__subtitle">Zugang für KI-Agenten (MCP)</h3>
      {status && (
        <>
          <label className="wl-help__check">
            <input
              type="checkbox"
              checked={status.enabled}
              onChange={(e) => void run(() => api.setAgentAccess(e.target.checked))}
            />
            KI-Agenten dürfen meine Notizen durchsuchen und lesen
          </label>
          <p className="wl-hint">
            Über das Model Context Protocol, solange Weile läuft. Nur von diesem Rechner aus
            erreichbar und mit einem Token geschützt. Was ein Agent liest, geht an den Anbieter
            seines Sprachmodells. Dokumente mit <code>#{"privat"}</code> und im Papierkorb bleiben
            verborgen. Von Personen sieht ein Agent Name, Firma, Abteilung und Position.
          </p>
          {status.enabled && (
            <label className="wl-help__check">
              <input
                type="checkbox"
                checked={status.allowWrite}
                onChange={(e) => void run(() => api.setAgentAllowWrite(e.target.checked))}
              />
              Neue Notizen und Personen anlegen erlauben (bestehende werden nie geändert)
            </label>
          )}
          {status.enabled && (
            <label className="wl-help__check">
              <input
                type="checkbox"
                checked={status.peopleDetails}
                onChange={(e) => void run(() => api.setAgentPeopleDetails(e.target.checked))}
              />
              Kontaktdaten von Personen lesen lassen (E-Mail, Telefon, Adresse, Geburtstag, Notiz)
            </label>
          )}
          {status.enabled && (
            <form
              className="wl-help__check"
              onSubmit={(e) => {
                e.preventDefault();
                applyPort();
              }}
            >
              <label htmlFor="wl-agent-port">Port</label>
              <input
                id="wl-agent-port"
                inputMode="numeric"
                className="wl-input wl-input--port"
                value={port}
                onChange={(e) => setPort(e.target.value)}
              />
              <button
                type="submit"
                className="wl-btn wl-btn--small"
                disabled={port === String(status.port)}
              >
                Übernehmen
              </button>
              <span className="wl-hint">Standard 47321; nur ändern, wenn ein anderes Programm ihn belegt.</span>
            </form>
          )}
          {status.enabled && status.running && status.url && (
            <dl className="wl-help__list">
              <div className="wl-help__row">
                <dt>Adresse</dt>
                <dd>
                  <code>{status.url}</code>
                </dd>
              </div>
              <div className="wl-help__row">
                <dt>Token</dt>
                <dd className="wl-help__quickstate">
                  <code className="wl-help__token">
                    {showToken ? status.token : "•".repeat(12)}
                  </code>
                  <button type="button" className="wl-btn wl-btn--small" onClick={() => setShowToken((v) => !v)}>
                    {showToken ? "Verbergen" : "Anzeigen"}
                  </button>
                  <button
                    type="button"
                    className="wl-btn wl-btn--small"
                    onClick={() => void run(() => api.renewAgentToken())}
                  >
                    Neu erzeugen
                  </button>
                </dd>
              </div>
            </dl>
          )}
          {command && (
            <div className="wl-help__command">
              <label htmlFor="wl-agent-command" className="wl-hint">
                Für Claude Code (im Terminal ausführen):
              </label>
              <div className="wl-help__quickstate">
                <input
                  id="wl-agent-command"
                  readOnly
                  className="wl-help__commandfield"
                  value={showToken ? command : claudeCodeCommand(status!.url!, "•".repeat(12))}
                  onFocus={(e) => {
                    setShowToken(true);
                    e.currentTarget.select();
                  }}
                />
                <button type="button" className="wl-btn wl-btn--small" onClick={() => void copy()}>
                  {copied ? "Kopiert" : "Kopieren"}
                </button>
              </div>
            </div>
          )}
          {status.error && <p className="wl-hint wl-hint--error">{status.error}</p>}
        </>
      )}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}

/** Autostart beim Anmelden (nur Desktop). */
function AutostartSettings({ api }: { api: WeileApi }) {
  const [status, setStatus] = useState<AutostartStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api.autostartStatus().then(setStatus, (e) => setFailure(String(e)));
  }, [api]);

  if (!status && !failure) return null;

  const change = async (enabled: boolean) => {
    setFailure(null);
    setBusy(true);
    try {
      setStatus(await api.setAutostart(enabled));
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="wl-help__quick" aria-label="Autostart">
      <h3 className="wl-help__subtitle">Autostart</h3>
      {status && (
        <label className="wl-help__check">
          <input
            type="checkbox"
            checked={status.enabled}
            disabled={busy}
            onChange={(e) => void change(e.target.checked)}
          />
          Beim Anmelden starten (versteckt, nur Tray-Symbol)
        </label>
      )}
      <p className="wl-hint">
        Damit wirken Schnellnotiz und Erinnerungen ab der Anmeldung, ohne dass
        du Weile erst öffnen musst.
      </p>
      {status?.note && <p className="wl-hint">{status.note}</p>}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}

/** Erinnerungen an fällige Aufgaben (nur Desktop). */
function ReminderSection({ api }: { api: WeileApi }) {
  const [settings, setSettings] = useState<ReminderSettings | null>(null);
  const [time, setTime] = useState("");
  const [failure, setFailure] = useState<string | null>(null);
  const [tested, setTested] = useState(false);

  useEffect(() => {
    api.reminderSettings().then(
      (s) => {
        setSettings(s);
        if (s) setTime(s.allDayTime);
      },
      (e) => setFailure(String(e)),
    );
  }, [api]);

  if (!settings && !failure) return null;

  const change = async (next: ReminderSettings) => {
    setFailure(null);
    try {
      const saved = await api.setReminderSettings(next);
      setSettings(saved);
      setTime(saved.allDayTime);
    } catch (e) {
      setFailure(String(e));
      if (settings) setTime(settings.allDayTime);
    }
  };

  const test = async () => {
    setFailure(null);
    try {
      await api.testNotification();
      setTested(true);
    } catch (e) {
      setFailure(String(e));
    }
  };

  return (
    <section className="wl-help__quick" aria-label="Erinnerungen">
      <h3 className="wl-help__subtitle">Erinnerungen</h3>
      {settings && (
        <>
          <label className="wl-help__check">
            <input
              type="checkbox"
              checked={settings.enabled}
              onChange={(e) =>
                void change({ ...settings, enabled: e.target.checked })
              }
            />
            Bei Fälligkeit einer Aufgabe benachrichtigen
          </label>
          <label className="wl-help__check">
            Ganztägige Aufgaben um
            <input
              type="time"
              className="wl-input wl-input--time"
              aria-label="Uhrzeit für ganztägige Aufgaben"
              value={time}
              disabled={!settings.enabled}
              onChange={(e) => setTime(e.target.value)}
              onBlur={() =>
                time !== settings.allDayTime &&
                void change({ ...settings, allDayTime: time })
              }
            />
          </label>
          <p className="wl-hint">
            Wirkt nur, solange Weile läuft (auch im Hintergrund). Ein Klick
            auf die Meldung öffnet die Aufgaben.{" "}
            <button
              type="button"
              className="wl-btn wl-btn--small"
              onClick={() => void test()}
            >
              Probemeldung
            </button>
            {tested && " Gesendet – keine Meldung zu sehen? Dann in den Systemeinstellungen Benachrichtigungen für Weile erlauben."}
          </p>
        </>
      )}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}


/** Wo die Daten liegen: Bibliothek und Backup-Ordner, mit Weg zu den eigenen Ansichten. */
function DataSettings({
  api,
  onOpen,
}: {
  api: WeileApi;
  onOpen: (view: "library" | "backups") => void;
}) {
  const [library, setLibrary] = useState<LibraryStatus | null>(null);
  const [backups, setBackups] = useState<BackupStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    api.libraryStatus().then(setLibrary, (e) => setFailure(String(e)));
    api.backupStatus().then(setBackups, (e) => setFailure(String(e)));
  }, [api]);

  return (
    <>
      {library && (
        <section className="wl-help__quick" aria-label="Speicherort">
          <h3 className="wl-help__subtitle">Speicherort der Bibliothek</h3>
          <p className="wl-help__quickstate">
            <code className="wl-help__token">{library.dir}</code>
            {library.isDefault && <span className="wl-hint">(Standard)</span>}
          </p>
          <button
            type="button"
            className="wl-btn wl-btn--small"
            onClick={() => onOpen("library")}
          >
            Speicherort ändern …
          </button>
        </section>
      )}
      {backups && (
        <section className="wl-help__quick" aria-label="Backups">
          <h3 className="wl-help__subtitle">Backups</h3>
          <p className="wl-help__quickstate">
            <code className="wl-help__token">{backups.dir}</code>
            {backups.isDefault && <span className="wl-hint">(Standard)</span>}
          </p>
          <p className="wl-hint">
            Täglich und vor jeder Aktualisierung, aufbewahrt 7 Tage, 4 Wochen und 12 Monate.{" "}
            {backups.backups.length === 1
              ? "1 Backup vorhanden."
              : `${backups.backups.length} Backups vorhanden.`}
          </p>
          <button
            type="button"
            className="wl-btn wl-btn--small"
            onClick={() => onOpen("backups")}
          >
            Backups und Zielordner …
          </button>
        </section>
      )}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </>
  );
}

interface Props {
  api: WeileApi;
  /** Zu Speicherort oder Backups wechseln (eigene Ansichten mit folgenreichen Aktionen). */
  onOpen: (view: "library" | "backups") => void;
}

/** Einstellungen (Strg/⌘ + ,): alles, was sich dauerhaft einstellen lässt, an einem Ort. */
export function SettingsView({ api, onOpen }: Props) {
  // Browser-Vorschau: die Desktop-Abschnitte blenden sich selbst aus, leere Gruppen per CSS.
  const [preview, setPreview] = useState(false);
  useEffect(() => {
    api.backgroundStatus().then(
      (s) => setPreview(s === null),
      () => {},
    );
  }, [api]);

  return (
    <main className="wl-trash wl-settings" aria-label="Einstellungen">
      <h1 className="wl-trash__title">Einstellungen</h1>
      {preview && (
        <p className="wl-hint">Die meisten Einstellungen gibt es nur in der Desktop-App.</p>
      )}
      <section className="wl-settings__group" aria-labelledby="wl-settings-general">
        <h2 id="wl-settings-general" className="wl-tasks__heading">Allgemein</h2>
        <BackgroundSettings api={api} />
        <AutostartSettings api={api} />
        <QuickNoteSettings api={api} />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-reminders">
        <h2 id="wl-settings-reminders" className="wl-tasks__heading">Aufgaben</h2>
        <ReminderSection api={api} />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-data">
        <h2 id="wl-settings-data" className="wl-tasks__heading">Daten</h2>
        <DataSettings api={api} onOpen={onOpen} />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-agents">
        <h2 id="wl-settings-agents" className="wl-tasks__heading">KI-Agenten</h2>
        <AgentSettings api={api} />
      </section>
      <p className="wl-hint">
        Tastenkürzel: <kbd>{keyLabel("Mod+/")}</kbd>
      </p>
    </main>
  );
}
