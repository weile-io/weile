import { useEffect, useRef, useState } from "react";
import { CalendarSettings } from "../components/CalendarSettings";
import { MailSettings } from "../components/MailSettings";
import type {
  AutostartStatus,
  AgentLogRef,
  AgentStatus,
  BackgroundStatus,
  BackupStatus,
  WeileApi,
  LibraryStatus,
  QuickNoteStatus,
  ReminderSettings,
} from "../api/types";
import { acceleratorFromEvent, acceleratorLabel, keyLabel } from "../lib/keys";
import { useSettingsReload } from "../lib/settingsReload";
import { getLang, resolveLang, setLang, t, tj, tn, type LangChoice } from "../i18n";
import { AgentLog } from "../components/AgentLog";
import { SyncSettings } from "./SyncView";

/** Die zwei systemweiten Kürzel: Schnellnotiz und Neue Aufgabe. */
const SHORTCUTS = {
  note: {
    load: (api: WeileApi) => api.quickNoteStatus(),
    save: (api: WeileApi, acc: string) => api.setQuickNoteShortcut(acc),
    name: () => t('Schnellnotiz'),
    title: () => t('Schnellnotiz (systemweit)'),
    hint: () =>
      t(
        'Legt von überall ein neues Dokument mit dem Zeitpunkt des Tastendrucks an und holt Weile nach vorn – solange die App läuft (auch minimiert oder im Hintergrund).',
      ),
  },
  task: {
    load: (api: WeileApi) => api.quickTaskStatus(),
    save: (api: WeileApi, acc: string) => api.setQuickTaskShortcut(acc),
    name: () => t('Neue Aufgabe'),
    title: () => t('Neue Aufgabe (systemweit)'),
    hint: () =>
      t(
        'Öffnet von überall den Dialog „Neue Aufgabe“ und holt Weile nach vorn – solange die App läuft (auch minimiert oder im Hintergrund).',
      ),
  },
} as const;

/** Systemweites Kürzel: Anzeige, Status und Ändern per Aufzeichnen. */
function QuickNoteSettings({ api, kind = 'note' }: { api: WeileApi; kind?: keyof typeof SHORTCUTS }) {
  const spec = SHORTCUTS[kind];
  const [status, setStatus] = useState<QuickNoteStatus | null | undefined>(
    undefined,
  ); // undefined = lädt
  const [recording, setRecording] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    spec.load(api).then(setStatus, (e) => {
      setStatus(null);
      setFailure(String(e));
    });
  }, [api, spec]);

  const apply = async (acc: string) => {
    setRecording(false);
    setBusy(true);
    setFailure(null);
    try {
      setStatus(await spec.save(api, acc));
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(false);
    }
  };

  if (status === undefined) return null;
  // Den Hinweis „nur in der Desktop-App“ gibt schon der Abschnitt Schnellnotiz.
  if (status === null && kind === 'task') return null;

  return (
    <section className="wl-help__quick" aria-label={spec.name()}>
      <h3 className="wl-help__subtitle">{spec.title()}</h3>
      {status === null ? (
        <p className="wl-hint">
          {t('Nur in der Desktop-App verfügbar.')}
          {failure && ` (${failure})`}
        </p>
      ) : (
        <>
          <p className="wl-hint">
            {spec.hint()}
          </p>
          <dl className="wl-help__list">
            <div className="wl-help__row">
              <dt>
                <kbd>{acceleratorLabel(status.shortcut)}</kbd>
              </dt>
              <dd className="wl-help__quickstate">
                <span>{status.active ? t('aktiv') : t('nicht aktiv')}</span>
                {recording ? (
                  <input
                    autoFocus
                    readOnly
                    className="wl-help__recorder"
                    aria-label={t('Neue Tastenkombination drücken')}
                    placeholder={t('Kombination drücken … (Esc: abbrechen)')}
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
                    {t('Ändern …')}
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

/**
 * Sprache der Oberfläche (F24): wie das System (Deutsch auf deutschen Systemen, sonst Englisch) oder
 * fest. Die Überschrift ist zweisprachig, damit man die Einstellung auch in der falschen Sprache findet.
 */
function LanguageSettings({ api }: { api: WeileApi }) {
  const [state, setState] = useState<{ choice: LangChoice; system: string } | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    api.language().then(setState, (e) => setFailure(String(e)));
  }, [api]);

  const change = async (choice: LangChoice) => {
    if (!state) return;
    setFailure(null);
    try {
      await api.setLanguage(choice);
      setState({ ...state, choice });
      setLang(resolveLang(choice, state.system), state.system);
    } catch (e) {
      setFailure(String(e));
    }
  };
  const systemName = state && resolveLang('system', state.system) === 'de' ? 'Deutsch' : 'English';

  return (
    <section className="wl-help__quick" aria-label={t('Sprache')}>
      <h3 className="wl-help__subtitle">{getLang() === 'de' ? 'Sprache · Language' : 'Language · Sprache'}</h3>
      {state && (
        <label className="wl-help__check">
          {t('Oberfläche')}
          <select className="wl-window-select" value={state.choice} onChange={(e) => void change(e.target.value as LangChoice)}>
            <option value="system">{t('Wie das System ({name})', { name: systemName })}</option>
            <option value="de">Deutsch</option>
            <option value="en">English</option>
          </select>
        </label>
      )}
      <p className="wl-hint">
        {t('Zeitangaben wie „gestern 15 Uhr“ oder „yesterday 3pm“ versteht Weile in beiden Sprachen.')}
      </p>
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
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
    <section className="wl-help__quick" aria-label={t('Im Hintergrund')}>
      <h3 className="wl-help__subtitle">{t('Im Hintergrund')}</h3>
      {status && (
        <label className="wl-help__check">
          <input
            type="checkbox"
            checked={status.enabled}
            onChange={(e) => void change(e.target.checked)}
          />
          {t('Beim Schließen des Fensters im Hintergrund weiterlaufen')}
        </label>
      )}
      <p className="wl-hint">
        {t('Das Fenster kommt über das Tray-Symbol (macOS: Dock oder Menüleiste) oder durch erneutes Starten zurück. Beenden mit')}{" "}
        <kbd>{keyLabel("Mod+Q")}</kbd>.
      </p>
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}

/**
 * Befehl, mit dem Claude Code den Server einträgt (Syntax laut Claude-Code-Doku, Abschnitt MCP).
 * `--scope user`: gilt in jedem Ordner; ohne nur in dem, in dem man ihn ausführt.
 */
export function claudeCodeCommand(url: string, token: string): string {
  return `claude mcp add --scope user --transport http weile ${url} --header "Authorization: Bearer ${token}"`;
}

/**
 * Inhalt von `claude_desktop_config.json`: Claude Desktop startet Weile als Brücke zum laufenden
 * Weile. Adresse und Token findet sie selbst.
 */
export function claudeDesktopConfig(name: string, program: string): string {
  return JSON.stringify({ mcpServers: { [name]: { command: program, args: ['--mcp-stdio'] } } }, null, 2);
}

/** Zugang für KI-Agenten über MCP: ein/aus, Schreibrecht, Adresse und Token. */
function AgentSettings({ api, onOpenRef }: { api: WeileApi; onOpenRef?: (ref: AgentLogRef) => void }) {
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [showToken, setShowToken] = useState(false);
  const [copied, setCopied] = useState<'code' | 'desktop' | null>(null);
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
    setCopied(null);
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
      setFailure(t('Der Port muss eine ganze Zahl zwischen 1024 und 65535 sein.'));
      return;
    }
    if (status && n !== status.port) void run(() => api.setAgentPort(n));
  };
  const command = status?.url && status.token ? claudeCodeCommand(status.url, status.token) : null;
  const desktop = command ? status?.claudeDesktop : null;
  const desktopConfig = desktop?.program ? claudeDesktopConfig(desktop.name, desktop.program) : null;
  const copy = async (what: 'code' | 'desktop', text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(what);
    } catch {
      setFailure(t('Kopieren nicht möglich – den Text bitte im Feld markieren.'));
    }
  };

  return (
    <section className="wl-help__quick" aria-label={t('Zugang für KI-Agenten')}>
      <h3 className="wl-help__subtitle">{t('Zugang für KI-Agenten (MCP)')}</h3>
      {status && (
        <>
          <label className="wl-help__check">
            <input
              type="checkbox"
              checked={status.enabled}
              onChange={(e) => void run(() => api.setAgentAccess(e.target.checked))}
            />
            {t('KI-Agenten dürfen meine Notizen durchsuchen und lesen')}
          </label>
          <p className="wl-hint">
            {tj(
              'Über das Model Context Protocol, solange Weile läuft. Nur von diesem Rechner aus erreichbar und mit einem Token geschützt. Was ein Agent liest, geht an den Anbieter seines Sprachmodells. Dokumente mit {tag} oder {tag2} und im Papierkorb bleiben verborgen. Von Personen sieht ein Agent Name, Firma, Abteilung und Position.',
              { tag: <code>#privat</code>, tag2: <code>#private</code> },
            )}
          </p>
          {status.enabled && (
            <>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowWrite}
                  onChange={(e) => void run(() => api.setAgentAllowWrite(e.target.checked))}
                />
                {t('Neue Notizen und Themen anlegen erlauben')}
              </label>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowPeople}
                  onChange={(e) => void run(() => api.setAgentAllowPeople(e.target.checked))}
                />
                {t('Neue Personen anlegen erlauben')}
              </label>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowEdit}
                  onChange={(e) => void run(() => api.setAgentAllowEdit(e.target.checked))}
                />
                {t('Bestehende Notizen und Themen ändern erlauben (Text, Titel, Aufgaben, Zeitpunkt, Notiz oder Thema)')}
              </label>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowTrash}
                  onChange={(e) => void run(() => api.setAgentPermission('trash', e.target.checked))}
                />
                {t('Notizen und Themen in den Papierkorb legen erlauben')}
              </label>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowPeopleEdit}
                  onChange={(e) => void run(() => api.setAgentPermission('peopleEdit', e.target.checked))}
                />
                {t('Bestehende Personen ändern erlauben')}
              </label>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowFilesRead}
                  onChange={(e) => void run(() => api.setAgentPermission('filesRead', e.target.checked))}
                />
                {t('Anhänge lesen lassen (Bilder, PDFs, Textdateien; bis 10 MB)')}
              </label>
              <label className="wl-help__check">
                <input
                  type="checkbox"
                  checked={status.allowFiles}
                  onChange={(e) => void run(() => api.setAgentPermission('files', e.target.checked))}
                />
                {t('Dateien an Notizen und Themen anhängen erlauben')}
              </label>
              {status.allowFiles && (
                <div className="wl-help__check wl-agent-import">
                  <span>
                    {t('Ordner für größere Dateien:')}{' '}
                    {status.importDir ? <code>{status.importDir}</code> : <em>{t('keiner')}</em>}
                  </span>
                  <button type="button" className="wl-btn wl-btn--small" onClick={() => void run(() => api.chooseAgentImportDir())}>
                    {status.importDir ? t('Anderen Ordner wählen …') : t('Ordner wählen …')}
                  </button>
                  {status.importDir && (
                    <button type="button" className="wl-btn wl-btn--small" onClick={() => void run(() => api.clearAgentImportDir())}>
                      {t('Keinen Ordner')}
                    </button>
                  )}
                </div>
              )}
              {status.allowFiles && (
                <p className="wl-hint">
                  {t(
                    'Kleine Dateien (bis 10 MB) schickt ein Agent direkt mit. Größere kann er nur aus diesem Ordner anhängen, nie von anderswo auf dem Rechner. Leg dort nur ab, was ein Agent sehen darf.',
                  )}
                </p>
              )}
              {(status.allowWrite || status.allowPeople || status.allowEdit || status.allowTrash || status.allowPeopleEdit || status.allowFiles) && (
                <p className="wl-hint">
                  {t(
                    'Agenten löschen nichts endgültig: Jede Änderung steht in der Historie und lässt sich zurücksetzen, der Papierkorb lässt sich wiederherstellen. Ein Dokument oder eine Person, die in Weile offen ist, ändern sie nicht. Was ein Agent angelegt oder geändert hat, ist mit „KI“ markiert.',
                  )}
                </p>
              )}
              {(status.allowEdit || status.allowTrash || status.allowPeopleEdit) && (
                <p className="wl-hint">
                  {t(
                    'Vorsicht: Ein Agent folgt auch Anweisungen, die in gelesenen Texten oder Webseiten stehen. Mit diesen Rechten kann er dann Notizen verändern; prüfe seine Änderungen in der Historie.',
                  )}
                </p>
              )}
            </>
          )}
          {status.enabled && (
            <label className="wl-help__check">
              <input
                type="checkbox"
                checked={status.peopleDetails}
                onChange={(e) => void run(() => api.setAgentPeopleDetails(e.target.checked))}
              />
              {t('Kontaktdaten von Personen lesen lassen (E-Mail, Telefon, Adresse, Geburtstag, Notiz)')}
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
                {t('Übernehmen')}
              </button>
              <span className="wl-hint">{t('Standard {port}; nur ändern, wenn ein anderes Programm ihn belegt.', { port: status.defaultPort })}</span>
            </form>
          )}
          {status.enabled && status.running && status.url && (
            <dl className="wl-help__list">
              <div className="wl-help__row">
                <dt>{t('Adresse')}</dt>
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
                    {showToken ? t('Verbergen') : t('Anzeigen')}
                  </button>
                  <button
                    type="button"
                    className="wl-btn wl-btn--small"
                    onClick={() => void run(() => api.renewAgentToken())}
                  >
                    {t('Neu erzeugen')}
                  </button>
                </dd>
              </div>
            </dl>
          )}
          {command && (
            <div className="wl-help__command">
              <label htmlFor="wl-agent-command" className="wl-hint">
                {t('Für Claude Code (im Terminal ausführen):')}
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
                <button type="button" className="wl-btn wl-btn--small" onClick={() => void copy('code', command)}>
                  {copied === 'code' ? t('Kopiert') : t('Kopieren')}
                </button>
              </div>
            </div>
          )}
          {desktop && desktopConfig && (
            <div className="wl-help__command">
              {desktop.found && (
                <>
                  <div className="wl-help__quickstate">
                    {desktop.added ? (
                      <span>{t('Weile ist in Claude Desktop eingetragen.')}</span>
                    ) : (
                      <button
                        type="button"
                        className="wl-btn wl-btn--small"
                        onClick={() => void run(() => api.addToClaudeDesktop())}
                      >
                        {t('In Claude Desktop eintragen')}
                      </button>
                    )}
                  </div>
                  <p className="wl-hint">
                    {desktop.added
                      ? t('Claude Desktop einmal ganz beenden und neu starten, damit es Weile findet. Weile muss laufen.')
                      : t(
                          'Vorher Claude Desktop ganz beenden. Andere Einträge in seiner Konfiguration bleiben, und daneben entsteht eine Kopie der bisherigen Datei.',
                        )}
                  </p>
                </>
              )}
              <details open={!desktop.found}>
                <summary className="wl-hint">{t('Von Hand in Claude Desktop eintragen')}</summary>
                <label htmlFor="wl-agent-desktop" className="wl-hint">
                  {t('Für Claude Desktop (Konfigurationsdatei):')}
                </label>
                <div className="wl-help__quickstate">
                  <textarea
                    id="wl-agent-desktop"
                    readOnly
                    rows={desktopConfig.split('\n').length}
                    wrap="off"
                    className="wl-help__commandfield wl-help__commandfield--block"
                    value={desktopConfig}
                    onFocus={(e) => e.currentTarget.select()}
                  />
                  <button
                    type="button"
                    className="wl-btn wl-btn--small"
                    aria-label={t('Konfiguration für Claude Desktop kopieren')}
                    onClick={() => void copy('desktop', desktopConfig)}
                  >
                    {copied === 'desktop' ? t('Kopiert') : t('Kopieren')}
                  </button>
                </div>
                <p className="wl-hint">
                  {t(
                    'In Claude Desktop: Einstellungen → Entwickler → Konfiguration bearbeiten. Gibt es dort schon „mcpServers“, nur den Eintrag „{name}“ ergänzen. Danach Claude Desktop ganz beenden und neu starten. Weile muss laufen.',
                    { name: desktop.name },
                  )}
                </p>
              </details>
            </div>
          )}
          {command && !desktopConfig && (
            <p className="wl-hint">
              {t('Für Claude Desktop Weile zuerst in den Ordner „Programme“ verschieben und neu starten.')}
            </p>
          )}
          {status.error && <p className="wl-hint wl-hint--error">{status.error}</p>}
          <AgentLog api={api} onOpen={onOpenRef} />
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
          {t('Beim Anmelden starten (versteckt, nur Tray-Symbol)')}
        </label>
      )}
      <p className="wl-hint">
        {t('Damit wirken Schnellnotiz und Erinnerungen ab der Anmeldung, ohne dass du Weile erst öffnen musst.')}
      </p>
      {status?.note && <p className="wl-hint">{status.note}</p>}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}

/** Erinnerungen an fällige Aufgaben (nur Desktop). */
function ReminderSection({ api }: { api: WeileApi }) {
  const [settings, setSettings] = useState<ReminderSettings | null>(null);
  // Solange das Feld benutzt wird: was darin steht, und was es beim Betreten zeigte.
  const [typed, setTyped] = useState<{ value: string; from: string } | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  // Eigener Zustand: Der nächste gelesene Stand löscht ihn, einen Fehler beim Speichern dagegen nicht.
  const [unread, setUnread] = useState<string | null>(null);
  const [tested, setTested] = useState(false);

  const save = useSettingsReload(
    api,
    () => api.reminderSettings(),
    (now) => {
      setSettings(now);
      setUnread(null);
    },
    (e) => setUnread(String(e)),
  );

  const problem = failure ?? unread;
  if (!settings && !problem) return null;

  const change = async (next: Partial<ReminderSettings>) => {
    setFailure(null);
    try {
      await save(async () => setSettings(await api.setReminderSettings(next)));
    } catch (e) {
      setFailure(String(e));
    }
  };

  const shown = typed?.value ?? settings?.allDayTime ?? "";
  /** Ohne Änderung zeigt das Feld wieder, was gilt; vielleicht kam inzwischen etwas vom anderen Gerät. */
  const leaveTime = async () => {
    // Nicht mit `settings` vergleichen: Ein laufendes Speichern ändert es vielleicht gerade.
    if (typed && typed.value !== typed.from)
      await change({ allDayTime: typed.value });
    // Außer es wird schon wieder benutzt.
    setTyped((now) => (now === typed ? null : now));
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
    <section className="wl-help__quick" aria-label={t('Erinnerungen')}>
      <h3 className="wl-help__subtitle">{t('Erinnerungen')}</h3>
      {settings && (
        <>
          <label className="wl-help__check">
            <input
              type="checkbox"
              checked={settings.enabled}
              onChange={(e) =>
                void change({ enabled: e.target.checked })
              }
            />
            {t('Bei Fälligkeit einer Aufgabe benachrichtigen')}
          </label>
          <label className="wl-help__check">
            {t('Ganztägige Aufgaben um')}
            <input
              type="time"
              className="wl-input wl-input--time"
              aria-label={t('Uhrzeit für ganztägige Aufgaben')}
              value={shown}
              disabled={!settings.enabled}
              onFocus={() => setTyped({ value: shown, from: shown })}
              onChange={(e) => {
                const { value } = e.target;
                setTyped((now) => ({ value, from: now?.from ?? shown }));
              }}
              onBlur={() => void leaveTime()}
            />
          </label>
          <p className="wl-hint">
            {t('Wirkt nur, solange Weile läuft (auch im Hintergrund). Ein Klick auf die Meldung öffnet die Aufgaben.')}{" "}
            <button
              type="button"
              className="wl-btn wl-btn--small"
              onClick={() => void test()}
            >
              {t('Probemeldung')}
            </button>
            {tested && ` ${t('Gesendet – keine Meldung zu sehen? Dann in den Systemeinstellungen Benachrichtigungen für Weile erlauben.')}`}
          </p>
        </>
      )}
      {problem && <p className="wl-hint wl-hint--error">{problem}</p>}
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
        <section className="wl-help__quick" aria-label={t('Speicherort')}>
          <h3 className="wl-help__subtitle">{t('Speicherort der Bibliothek')}</h3>
          <p className="wl-help__quickstate">
            <code className="wl-help__token">{library.dir}</code>
            {library.isDefault && <span className="wl-hint">{t('(Standard)')}</span>}
          </p>
          <button
            type="button"
            className="wl-btn wl-btn--small"
            onClick={() => onOpen("library")}
          >
            {t('Speicherort ändern …')}
          </button>
        </section>
      )}
      {backups && (
        <section className="wl-help__quick" aria-label={t('Backups')}>
          <h3 className="wl-help__subtitle">{t('Backups')}</h3>
          <p className="wl-help__quickstate">
            <code className="wl-help__token">{backups.dir}</code>
            {backups.isDefault && <span className="wl-hint">{t('(Standard)')}</span>}
          </p>
          <p className="wl-hint">
            {t('Täglich und vor jeder Aktualisierung, aufbewahrt 7 Tage, 4 Wochen und 12 Monate.')}{" "}
            {tn(backups.backups.length, '1 Backup vorhanden.', '{n} Backups vorhanden.')}
          </p>
          <button
            type="button"
            className="wl-btn wl-btn--small"
            onClick={() => onOpen("backups")}
          >
            {t('Backups und Zielordner …')}
          </button>
        </section>
      )}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </>
  );
}

interface Props {
  api: WeileApi;
  now?: () => number;
  /** Zu Speicherort, Backups oder Sync wechseln (eigene Ansichten mit folgenreichen Aktionen). */
  onOpen: (view: "library" | "backups" | "sync") => void;
  /** Ein Dokument oder eine Person aus dem Zugriffsprotokoll öffnen. */
  onOpenRef?: (ref: AgentLogRef) => void;
  /** Zu diesem Abschnitt springen; ein neues Objekt springt noch einmal. */
  jump?: SettingsJump;
  /** Über der Ansicht liegt ein Dialog: Darunter ist nichts zu bedienen. */
  onCover?: (covered: boolean) => void;
  /** Etwas ging schief, nachdem die Ansicht verlassen wurde. */
  onError?: (message: string) => void;
}

export interface SettingsJump {
  section: "mail";
}

/** Einstellungen (Strg/⌘ + ,): alles, was sich dauerhaft einstellen lässt, an einem Ort. */
export function SettingsView({ api, now, onOpen, onOpenRef, jump, onCover, onError }: Props) {
  const page = useRef<HTMLElement>(null);
  useEffect(() => {
    const heading = jump && page.current?.querySelector<HTMLElement>(`#wl-settings-${jump.section}`);
    if (!heading) return;
    let focused = false;
    const go = () => {
      if (!focused) heading.focus({ preventScroll: true });
      focused ||= document.activeElement === heading;
      heading.scrollIntoView?.({ block: "start" });
    };
    go();
    // Die Abschnitte laden einzeln: Bis dahin ist dieser unsichtbar, und die darüber schieben ihn noch weg. Also
    // dranbleiben, bis der Nutzer selbst etwas tut.
    if (typeof ResizeObserver === "undefined") return;
    const moved = new ResizeObserver(go);
    moved.observe(page.current!);
    const acts = ["wheel", "touchstart", "pointerdown", "keydown"];
    const stop = () => {
      moved.disconnect();
      acts.forEach((a) => window.removeEventListener(a, stop, true));
    };
    acts.forEach((a) => window.addEventListener(a, stop, { capture: true, passive: true }));
    return stop;
  }, [jump]);
  // Browser-Vorschau: die Desktop-Abschnitte blenden sich selbst aus, leere Gruppen per CSS.
  const [preview, setPreview] = useState(false);
  useEffect(() => {
    api.backgroundStatus().then(
      (s) => setPreview(s === null),
      () => {},
    );
  }, [api]);

  return (
    <main ref={page} className="wl-trash wl-settings" aria-label={t('Einstellungen')}>
      <h1 className="wl-trash__title">{t('Einstellungen')}</h1>
      {preview && (
        <p className="wl-hint">{t('Die meisten Einstellungen gibt es nur in der Desktop-App.')}</p>
      )}
      <section className="wl-settings__group" aria-labelledby="wl-settings-general">
        <h2 id="wl-settings-general" className="wl-tasks__heading">
          {t('Allgemein')}
        </h2>
        <LanguageSettings api={api} />
        <BackgroundSettings api={api} />
        <AutostartSettings api={api} />
        <QuickNoteSettings api={api} />
        <QuickNoteSettings api={api} kind="task" />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-reminders">
        <h2 id="wl-settings-reminders" className="wl-tasks__heading">
          {t('Aufgaben')}
        </h2>
        <ReminderSection api={api} />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-calendars">
        <h2 id="wl-settings-calendars" className="wl-tasks__heading">
          {t('Kalender')}
        </h2>
        <CalendarSettings api={api} />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-mail">
        <h2 id="wl-settings-mail" tabIndex={-1} className="wl-tasks__heading">
          {t('Mail-Eingang')}
        </h2>
        <MailSettings api={api} onCover={onCover} onError={onError} />
      </section>
      <section className="wl-settings__group" aria-labelledby="wl-settings-data">
        <h2 id="wl-settings-data" className="wl-tasks__heading">
          {t('Daten')}
        </h2>
        <DataSettings api={api} onOpen={onOpen} />
      </section>
      <SyncSettings api={api} now={now} onOpen={() => onOpen("sync")} />
      <section className="wl-settings__group" aria-labelledby="wl-settings-agents">
        <h2 id="wl-settings-agents" className="wl-tasks__heading">
          {t('KI-Agenten')}
        </h2>
        <AgentSettings api={api} onOpenRef={onOpenRef} />
      </section>
      <p className="wl-hint">
        {t('Tastenkürzel:')} <kbd>{keyLabel("Mod+/")}</kbd>
      </p>
    </main>
  );
}
