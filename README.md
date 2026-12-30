# Weile

*[weile.io](https://weile.io)*

A desktop app for notes where **time** is the point of reference: every document hangs on an
anchor time, the timeline is the home view, and each document shows what happened around it in
time. Every block has its own version history.

> **Language:** The app speaks **English and German**. It follows the system language (German on
> German-language systems, English everywhere else); Settings → General → Language changes it.
> Dates can be typed in either language, whatever the UI language. UI labels below are given in
> English, with the German original in parentheses where it helps.

Stack: **Tauri 2 · Rust · SQLite · React + TypeScript · BlockNote**.
Background and decisions: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/UI.md](docs/UI.md). What is missing or unverified:
[docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md).

## Status (phase 4 + quick note + background mode + AI agents + people + tasks + side by side + block history)

- Timeline grouped by day with a time axis drawn to scale; clicking the axis creates a document at
  that point in time.
- New document with "+ New" („+ Neu“) or `Ctrl/⌘ + N`; the cursor is placed in the editor right away.
- The anchor time is shown as a large heading; change it by typing in English or German
  ("yesterday 3pm", "Mon 9:00", "2 hours ago", "Dec 3 14:00"; „gestern 15 Uhr“, „vor 2 Stunden“).
- Optional title, BlockNote editor with autosave.
- `@` links to another document, `#` sets a tag.
- Navigation: `Esc` back to the timeline, `Ctrl/⌘ + [` / `]` back/forward.
- Backend (in `crates/weile-core`, fully tested): block history with reconstruction at any point
  in time, documents close in time and edited in parallel, backlinks, full-text search, trash with
  permanent deletion.
- Context sidebar in the document: "Close in time" (time window ±1 h … ±1 month, remembered),
  "Edited in parallel", "Backlinks". Click shows a preview, double-click opens.
- History: a slider across all saved states; earlier states are read-only, with changes against
  the previous state highlighted (removed blocks struck through at their old position),
  "Restore this state".
- Per-block history: a clock at the left edge of a block (or `Ctrl/⌘ + Shift + H`) shows every
  version of that block with a word diff; a single version can be restored.
- "Go to" in the command palette: `Ctrl/⌘ + K`, then e.g. „gestern“ (yesterday), „3.11.“ or
  „letzten Montag“ (last Monday) jumps to that day in the timeline.
- Search at the top of the timeline (words as prefixes, `#tag` as a filter). Hits are highlighted
  in the text and marked on the time axis.
- Command palette `Ctrl/⌘ + K`: find and open documents, commands (new, timeline, trash, export).
- Delete with "Undo", trash with restore and permanent deletion.
- Attachments: dropping files onto the timeline creates a note (time = capture or modification
  date of the file); dropping or pasting into a note inserts them there. Images, PDF, audio/video
  and text/code are displayed; everything else as a card with "Open".
- Automatic database backups (daily and before every update, verified with `integrity_check`,
  kept 7 days / 4 weeks / 12 months) with restore under "…" → Backups (its own view, also in the
  command palette); target folder selectable (default `backups/` next to the database).
- Second backup location against disk failure: every backup (with attachments) is also copied,
  verified, to a second folder such as a cloud folder; a warning appears if no copy is newer than
  3 days. "Library location" → "Create library from backup …" restores a library from such a
  file, e.g. on a new computer.
- Export to a selectable folder (system dialog, remembers the choice; initially Downloads):
  `json/` (lossless, with history, people under `json/personen/`), `markdown/` (with YAML front
  matter and Obsidian links), `anhaenge/` (the attachment files) and `personen.vcf`. The vCard-only
  export goes to the same folder.
- Settings as a page of their own (`Ctrl/⌘ + ,`, "…" → Settings, command palette): General
  (background, autostart, quick-note shortcut), Tasks (reminders), Data (library location and
  backup folder, with links to their own views), AI agents (including port).
- Keyboard shortcuts labelled for the platform (⌘ or Ctrl). Overview with `Ctrl/⌘ + /`;
  `/` jumps to the timeline search field.
- System-wide quick note with `Ctrl/⌘ + Alt + N` (configurable): a new document at the moment of
  the key press, as long as the app is running. On Linux X11 only, not Wayland.
- Tasks: every checklist item (`/` → "Checklist") is a task. The "New task" dialog
  (`Ctrl/⌘ + Shift + N`, palette `Task: …`, tray, or a configurable system-wide shortcut) creates
  one in a small note of its own or appends it to a chosen note; a due date at the end of the text
  („… bis Fr 14 Uhr“) is recognised. The view lists all open tasks
  by document; checking them off there is recorded in the document's history. Completed tasks can
  be expanded below.
- Document cards in the timeline and sidebar show open tasks and the next due date; clicking a
  task in the list jumps straight to it in the document.
- Due dates: `/` → "Due date" inserts a date („morgen“ = tomorrow, „Fr 14 Uhr“ = Fri 2 pm,
  „nächste Woche“ = next week) as a chip in the task; clicking it changes it. The task view groups
  into Overdue, Today, Upcoming and No due date, and can set due dates itself.
- Graph of notes, topics, tags and people (tab "Graph"), with filters, search and an optional time
  axis; a local graph of the open document at the top of its sidebar.
- Mail inbox (desktop, off by default): mails to a mailbox of your own become notes – subject as
  title, text with `#tags` and `- [ ]` tasks, photos and voice memos as attachments, the time the
  mail was sent as the point in time. Only from allowed senders; fetched by IMAP over TLS every 5
  minutes, then moved to the folder `Weile-Imported` on the server (nothing is deleted). The
  password stays in the system keychain. Settings → Mail inbox.
- Calendar subscriptions by ICS address (Google, Outlook, Apple, Nextcloud): events appear
  faintly in the timeline; a click creates a note with the attendees as mentions.
- Kanban board for tasks: switch the task view between List and Board with the columns Open,
  In progress, Waiting and Done; drag cards or use their menu. Done tasks can be archived by
  hand (and restored). The phase is a chip in the task text (`/` → "In progress" / "Waiting").
- Canvas: cards with text or notes, arranged freely and connected by arrows, in the timeline like a note.
- Links: save web addresses with title, description and tags in a note or in the "Links" tab. Weile gets title and description from
  the page once, when you paste the address; you can change both.
- Sync between your own computers in the same network ("…" → Sync), directly and encrypted, without a server; off until you
  turn it on. Two devices pair with a six-digit code and keep one library in step. If both changed the same place, Weile shows
  both versions and lets you choose. New since 0.2.0 and not released yet; make a backup on both devices first.
- Topics: pages without a point in time for things that hold in general (a project, a club). Own
  tab "Topics", not in the timeline; link them from a note with `@`, and the topic's sidebar lists
  the notes that mention it. A note converts into a topic and back ("…" menu).
- Two documents side by side: "Open beside" (or `Ctrl/⌘ + click`) in the context sidebar,
  `Ctrl/⌘ + Enter` in the command palette. Both are editable; ⇄ swaps them.
- Autostart at login (optional, off by default, in Settings): starts hidden with a tray icon so
  that quick note and reminders work from login.
- Reminders (desktop): a system notification when a task is due (all-day tasks at 9:00,
  configurable in Settings); clicking opens the tasks. Only while the app is running.
- People with contact details, company, department, position, addresses, birthday, links and a
  note; changes are kept with history. List grouped by company, with search and a company filter.
  Mention them in text with `@`; the person page shows all notes mentioning the person, the
  document sidebar shows the people mentioned (as they were at the anchor time). vCard import
  (2.1/3.0/4.0, duplicates are skipped) and export (3.0).
- Keeps running in the background: closing hides the window (can be turned off; you are asked the
  first time). Tray icon with "Open Weile", "New note", "Quit"; quit also with `Ctrl/⌘ + Q`.
  Starting the app a second time brings the running window to the front.
- "About Weile" (Über Weile) in the "…" menu: version, copyright, license (full text readable in
  the app) and links to the source code.
- Access for AI agents via MCP (Model Context Protocol), off by default: turn it on under Settings
  (`Ctrl/⌘ + ,`) → "AI agents". Agents can search, read (including earlier states) and query the
  temporal context, look up people and, if allowed, create new notes and people. See below.

## Contributing

Bug reports, ideas and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). Please
follow the [Code of Conduct](CODE_OF_CONDUCT.md), and report security problems privately as
described in [SECURITY.md](SECURITY.md).

## Connecting AI agents (MCP)

While Weile is running, an MCP server listens on `http://127.0.0.1:47321/mcp` (this machine
only, bearer token; port configurable in Settings; TEST and DEV builds default to 47322 and 47323). Settings show the address, the token and the
ready-made command for Claude Code:

```bash
claude mcp add --scope user --transport http weile http://127.0.0.1:47321/mcp --header "Authorization: Bearer <token>"
```

For **Claude Desktop**, quit it completely, press **"Add to Claude Desktop"** in Weile's Settings and
start it again. Weile adds itself to Claude Desktop's configuration file, leaves all other entries
as they are and saves a copy of the previous file next to it. By hand (Claude Desktop: Settings →
Developer → Edit Config) it is this block, which Settings show with the right path:

```json
{
  "mcpServers": {
    "weile": { "command": "<path to Weile>", "args": ["--mcp-stdio"] }
  }
}
```

If `mcpServers` is already there, add only the `weile` entry; then quit Claude Desktop completely
and start it again. Claude Desktop starts Weile a second time without a window, as a bridge to the running app,
so nothing else has to be installed and the token stays out of the file. Weile has to be running
for the tools to work; the order of starting does not matter. On Windows, quit Claude Desktop before
updating Weile, because the bridge keeps the program file in use.

Tools: `search_notes`, `list_notes`, `read_note` (Markdown; earlier states with `at`),
`context_around` (close in time, edited in parallel, backlinks), `note_history`, `list_topics`,
`list_tasks` (phase, due date, overdue; filter by phase, due date or text), `list_tags`,
`search_people`, `read_person` (company, department, position, notes mentioning the person,
changes over time, the state at a point in time with `at`). Everything else needs its own
permission, all off by default: `create_note` and `create_topic`; `create_person`; changing
existing documents with `edit_note` (replace, insert or delete single blocks; title, point in time,
note or topic), `update_task` (phase, due date) and `append_to_note`; `move_to_trash`;
`update_person`; `read_attachment` (images, PDFs, text files up to 10 MB); `attach_file` (small
files directly, larger ones only from a folder you share with agents). Agents never delete
anything for good and never touch a document or person that is open in Weile; their changes are
separate versions in the history and are marked “KI” (“AI”) in the app. An agent also follows
instructions it finds in what it reads, so only allow editing for agents you trust.
It sees people's contact
details (email, phone, address, birthday, note) only if they have been explicitly shared.
Documents tagged `#privat` or `#private` and documents in the trash are hidden from it. Whatever an agent reads
is sent to the provider of its language model. Every call is recorded in an **access log** in
Settings: which tool, with which arguments, and which documents and people the agent received
(references only, kept for 90 days; clicking one opens it).
Details: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), section 6.9.

To try it without the app: `cargo run -p weile-mcp --example serve -- /path/to/test.db`
(prints address and token; do not point it at your real database while the app is running).

## Development

Requirements: Rust (stable), Node.js 22, and on Linux additionally
`libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`.

```bash
npm install
npm run tauri dev        # desktop app with hot reload
npm run dev              # UI only, in the browser, with in-memory sample data (no Rust)
```

By default the library (`weile.db`, `attachments/`, `backups/`) lives in the system's app data
directory; "…" → Library location (Speicherort) lets you move it to another folder or open an
existing library. The chosen location is stored in `location.json` in the app's config folder.

### Environments (DEV, TEST, PROD)

Each environment has its own identifier, and with it its own folders (library, settings), its own
single-instance lock and its own default agent port, so they can run side by side without touching
each other's data:

| Environment | Identifier | Name | Agent port | Used by |
|---|---|---|---|---|
| DEV | `io.weile.desktop.dev` | Weile Dev | 47323 | every debug build (`npm run tauri dev`), automatically |
| TEST | `io.weile.desktop.test` | Weile Test | 47322 | every release build without a flag (`npm run tauri build`), Bundle workflow by default |
| PROD | `io.weile.desktop` | Weile | 47321 | only explicitly: `--config src-tauri/tauri.prod.conf.json`, for releases |

PROD has to be asked for, so nothing built or started from a local checkout touches the installed
app or its data by accident. The window title and tray tooltip show "(DEV)" or "(TEST)".

## Tests

```bash
cargo test --workspace                     # Rust core (history, context, search, deletion …)
cargo clippy --workspace --all-targets -- -D warnings
npm test                                   # frontend (Vitest)
npm run test:coverage                      # with coverage thresholds
npm run typecheck
npx playwright install chromium            # once: browser for the browser tests
npm run test:e2e                           # layout in the browser (Playwright, demo data)
```

After changing a Rust type that the app sends to the frontend, regenerate the TypeScript types
(`cargo test` fails until you do): `WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings`.

The in-memory API that the UI tests use must behave like the Rust core: scenarios in
`testdata/conformance.json` run against both. A new behaviour of the core that the UI relies on
belongs there.

`cargo test` includes a coarse speed check on a generated library of 2 000 notes
(`crates/weile-mcp/tests/large_library.rs`). To measure properly with a large library:

```bash
cargo run --release -p weile-mcp --example bench_library -- gen /tmp/big.db   # 20 000 notes, ~2 min
cp /tmp/big.db /tmp/run.db                                                   # opening migrates and writes
cargo run --release -p weile-mcp --example bench_library -- run /tmp/run.db
```

`run` prints the time of every agent tool over HTTP and in-process, typical saves of the app, and
how long the app waits while an agent keeps calling the slowest tool.

## Building

```bash
npm run tauri build                        # TEST installer ("Weile Test") for the current system
npm run tauri build -- --config src-tauri/tauri.prod.conf.json   # PROD installer, for releases
```

CI (`.github/workflows/ci.yml`) tests pull requests on Linux, macOS and Windows (not every
push). Unsigned installers (`.deb`/`.AppImage`, `.dmg`, `.msi`/`.exe`) are built by a separate
workflow (`.github/workflows/bundle.yml`), only by hand: *Actions → Bundle → Run workflow*, with
a selectable branch and environment (TEST by default, PROD only for releases). Each platform builds on its own; if one runner is unavailable, the other
installers are still produced.

### Installing the CI builds (unsigned)

The installers are under *Actions → Bundle → run → Artifacts*.

- **macOS:** The `.dmg` is only ad-hoc signed and not notarized. After the first launch attempt,
  allow the app under *System Settings → Privacy & Security* (according to the Tauri docs this is
  needed for ad-hoc signed apps too).
- **Windows:** SmartScreen warns about unsigned installers. Continue via *More info → Run anyway*.
  This is from experience and has not been verified specifically.
- **Linux:** Install the `.deb` with `sudo apt install ./Weile_*.deb` (TEST builds:
  `./Weile\ Test_*.deb`), or make the `.AppImage` executable with `chmod +x`.

### Building from source on a Mac (instead of the installer)

Where unsigned downloads may not be opened but Rust, Node.js 22 and the Xcode Command Line Tools
are available, [`scripts/macos-build-from-source.sh`](scripts/macos-build-from-source.sh) updates
to the latest `main`, builds Weile as PROD, replaces `~/Applications/Weile.app` and starts it:

```bash
curl -fsSLO https://raw.githubusercontent.com/weile-io/weile/main/scripts/macos-build-from-source.sh
bash macos-build-from-source.sh            # source in ~/weile-src; run again to update
bash macos-build-from-source.sh --ref v0.2.0   # exactly this release instead of main
```

With `--ref` it builds a release tag (or another branch); running it again without `--ref` returns
to `main`. Before building it compares the library's schema with the one of the chosen source and
stops if the library is newer: a library opened by a newer Weile (e.g. built from `main`) cannot
be opened by an older release.

It refuses to touch a checkout with local changes, only fast-forwards, quits a running Weile
gracefully (never kills it) and keeps the previous app in `~/weile-src/.previous-app`. PROD means
the real library, as with the installer: `main` may contain a newer database schema than the last
release, after which older versions cannot open the library (a backup is made first). Code built
locally carries no quarantine flag, so Gatekeeper does not check it like a download; whether that
satisfies a managed Mac's policy is for its administrator to say.

### Building from source on Windows (instead of the installer)

The same for Windows, where SmartScreen or a policy blocks the unsigned installer but Rust (MSVC
toolchain), Node.js 22, Git and the Visual Studio Build Tools with "Desktop development with C++"
are available: [`scripts/windows-build-from-source.ps1`](scripts/windows-build-from-source.ps1)
builds Weile as PROD, installs it silently with the self-built NSIS installer (per user, no
administrator rights, like the release `.exe`) and starts it:

```powershell
Invoke-WebRequest -UseBasicParsing https://raw.githubusercontent.com/weile-io/weile/main/scripts/windows-build-from-source.ps1 -OutFile windows-build-from-source.ps1
powershell -ExecutionPolicy Bypass -File .\windows-build-from-source.ps1              # source in %USERPROFILE%\weile-src
powershell -ExecutionPolicy Bypass -File .\windows-build-from-source.ps1 -Ref v0.2.0  # exactly this release
```

Updating, `-Ref`, the schema check and refusing local changes work as on the Mac; both scripts
also stop before building if Rust is older than the dependencies need (`rustup update stable`). Differences:
Weile cannot be quit gracefully from outside (closing only hides it in the tray), so the script
asks you to quit it from the tray and waits up to two minutes instead of quitting it; it never
kills it. The last two installers are kept in `weile-src\.installers` (run
`Weile-previous-setup.exe` to go back). The schema check reads the version from the database
file's header, so it needs no `sqlite3`. A policy that enforces the execution policy or an
application allowlist (AppLocker, WDAC) may still block the script or the built app.

### Releases

Releases are built from a version tag by `.github/workflows/release.yml`, which creates a draft
on GitHub's *Releases* page with the PROD installers and checksums; it is published by hand. Steps
in [docs/RELEASING.md](docs/RELEASING.md), changes in [CHANGELOG.md](CHANGELOG.md).

## Layout

```
crates/weile-core/   Rust core without Tauri: schema/migrations, block diff, history, context, search, people
crates/weile-mcp/    MCP server for AI agents (tools, Markdown conversion, HTTP with token)
crates/weile-mail/   mail inbox: IMAP over TLS, mail → note (without Tauri)
crates/weile-sync/   sync between devices: pairing, encrypted connection, exchange (without Tauri)
src-tauri/           Tauri shell: thin commands → weile-core
src/                 React UI
  api/               interface to the backend (Tauri) + in-memory variant for browser/tests
  editor/            BlockNote integration (the only place that knows BlockNote)
  views/, components/  timeline, document, time picker, time axis
docs/                architecture, UI, spike results
spikes/              throwaway experiments (e.g. BlockNote block ID behaviour)
```

## License

Copyright (C) 2026 Philipp Wöhrl

Weile is free software: you can redistribute it and/or modify it under the terms of the
GNU Affero General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version. See [LICENSE](LICENSE) for the full text.

Weile is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even
the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.

In short: you may use Weile for any purpose, including commercially, and share or sell copies.
If you distribute a modified version, or let others use a modified version over a network, you
must make its complete source code available under the same license. The license text is
authoritative; this summary is not legal advice.

The name "Weile" and the Weile logo are not licensed under the AGPL. You may use them to refer to
this project, but please do not use them for modified versions or other products in a way that
suggests they come from or are endorsed by the Weile project.
