# Open items

As of 13.12.2026, after phase 4, the system-wide quick note, background mode (F1), access for AI
agents (MCP), people (ARCHITECTURE.md 6.10), the UI rework, and the task view with due dates
(F13), reminders (F14), autostart (F9), tasks on document cards (F15), documents side by side
(F3), per-block history (F2), removed blocks in the history (F6), "Go to date" (F5) and folder
selection for export (F4). Newly planned: library location, backups and attachments
(ARCHITECTURE.md 6.11, F21–F23). Settings as a page of their own (UI.md 7d), including the agent
port in the UI (previously the open item "Change the agent port in the UI").
The four planned phases (see [ARCHITECTURE.md](ARCHITECTURE.md), section 10) are done. This
document lists what is missing, what is deliberately simplified and what has not been verified.

> UI labels are given in English; the app itself speaks English and German (F24, implemented
> 15.12.2026).

## 0. Next after the 0.1.0 release (16.12.2026)

Weile 0.1.0 is published as a pre-release (unsigned). Still to do around releases, in suggested
order; details in the sections named.

1. **Test Windows and Linux on real machines** with a TEST build (Bundle workflow, environment
   "test"): install, first start (SmartScreen on Windows), tray, quick note, reminders, backup and
   restore, attachments, language switch. So far only macOS was tested (section 3).
2. **Signing** (section 3): Windows via the SignPath Foundation (free for open source; the
   foundation appears as publisher; needs a published release, which now exists, and a code
   signing policy page in the repository), macOS via the Apple Developer Program (99 USD/year)
   with notarization. Then sign in `release.yml`.
3. **Native-speaker review of the English texts** (`src/i18n/en.ts`, `tr!` in Rust, MCP output).
4. **Smaller release items:**
   - `SHA256SUMS.txt` of 0.1.0 still lists the two removed `linuxdeploy-…` files (harmless with
     `--ignore-missing`); fixed for later releases.
   - License file in the installers (`bundle.licenseFile`, section 3).
   - No in-app updater; users download new versions themselves.
   - `macos-26` runner is hard-coded in both workflows (section 3).
5. **Open language gaps** (section 2c): system language detection on Windows/Linux, macOS app menu
   after a switch, open note windows switch only when reopened, stored „Ohne Namen“.
6. **Release 0.2.0** (prepared 16.12.2026: versions, dated changelog with an upgrade warning at
   the top; since 17.12.2026 it also contains `list_tasks`, `list_tags`, the access log and the
   MCP write tools with separate permissions, and with them schema 10; on 17.12.2026 the changelog
   was redated and extended by everything since: graph, unlinked mentions, calendar subscriptions
   (schema 11), task sorting and layout). The update from 0.1.0 is
   verified on the core level: a library created by the 0.1.0
   code opens with 0.2.0, is migrated from schema 6 to 8 (now 9) with a backup
   (`backups/…-vor-migration.db`), and notes, tasks, their states and history are kept; 0.1.0
   then refuses the library with "schema 8, this version knows 6" and leaves it unchanged
   (repeated on 17.12.2026 with schema 9: 6 → 9 with backup, data kept, the log works; schema 10
   only through the migration tests, not yet with a 0.1.0 library). **Not verified:** the same in
   the installed app, Kanban and topics in the real app (sections 2d, 2e), and the MCP write tools
   with a real agent (section 4b). After the merge: tag `v0.2.0` (docs/RELEASING.md step 4), check the draft, publish.
   Known detail: the backup file name is German (`vor-migration`) in either UI language.
7. **Build script for macOS** (`scripts/macos-build-from-source.sh`, section 3): run it once on a
   real Mac, first without and then with `--ref v0.2.0` (after the tag), and fix what fails.
   `scripts/windows-build-from-source.ps1` ran twice on a real Windows machine (21.12.2026); still
   to try: an update to a newer version and Windows PowerShell 5.1.
8. **Mentioning people is still cumbersome** (feedback 16.12.2026). So far only the `@` menu was
   regrouped (People, Topics, Documents, then "Create"). Not yet clarified what exactly is
   cumbersome (finding the person, typing the name, creating new ones, or the trigger character);
   ask before building more. Since 17.12.2026 names typed as plain text are suggested for linking
   (section 2g); since 17.12.2026 also attendees of calendar events (section 2h). Ideas: match on first-name initials and company, recently mentioned
   people first, people suggested from the document's context (sidebar).

## 0a. Done since 0.1.0 (16.12.2026, in 0.2.0)

- Kanban board for tasks (PR #36; section 2d).
- Topics, pages without a point in time (PR #37; section 2e).
- Script to build, install and start Weile from source on macOS, including release tags and a
  check that the library is not newer than the source (PRs #38, #39; section 3).
- MCP: `list_tasks`, `list_tags` and an access log in Settings (section 4b).
- MCP writing (17.12.2026): `create_topic`, links in agent text, `update_task`, `append_to_note`;
  three separate permissions; no edits to open documents; „KI“ marks and separate agent versions
  in the history (section 4b, ARCHITECTURE.md 6.9).

## 1. Features (not yet implemented)

| # | Item | Notes |
|---|---|---|
| F7 | **Re-import of the JSON export** | The format (version 1, with full history) is designed for it, but there is no import. That is why the export is not a backup. Not to be built for now: restoring goes through database backups (F21). |
| F13 | **Agents edit open notes** | Since 17.12.2026 agents may change closed documents (`update_task`, `append_to_note`, ARCHITECTURE.md 6.9); an open one is refused. Editing an open document would need a version check on save (e.g. via `updated_at`) and a reload in the open editor on `documents-changed`. Only tackle if "close it first" gets in the way in daily use, e.g. because the main window always shows some note. |
| F15 | **People: business validity date** | The history only knows the time of editing. "Moves to sales from 1 Nov", entered after the fact, is attributed wrongly for notes before that. The fix would be an optional "valid from" per change (bitemporal); only build it if it gets in the way in daily use. |
| F16 | **People: restore a version** | The history shows changes; a "Restore this state" is missing. |
| F17 | **Merge people** | Duplicate entries (e.g. after an import with different spelling) cannot be merged; mentions would have to be re-pointed in the process. |
| F18 | **Rename companies** | Company/department are text fields; "ACME" and "Acme GmbH" count as two companies. A "rename for all people" is missing. |
| F19 | **Person photo** | vCard photos are skipped on import; Weile has no images yet at all. Needs attachments (F23). |
| F20 | **Agents change people** | Done on 17.12.2026 (PR #43): `update_person`, refused while the person page is open (section 4b). |
| F8 | **Separate quick-note window** (optional) | Deliberately not built: the note opens in the main window so that it has its context sidebar right away. Reconsider if this gets in the way in daily use. |

## 2. Deliberate simplifications / known weaknesses

- **Search:** words are matched from their beginning only, so "turnier" does not find
  "Wattturnier" (ARCHITECTURE.md 6.6).
- **Back to the timeline** restores the place and the search only there; the search fields of Topics
  and People still start empty. Checked in Chromium, not in the desktop app on macOS or Windows.
- **Markdown export:** BlockNote's `blocksToMarkdownLossy` does not indent nested child blocks
  (verified with 0.57.1). The JSON is lossless.
- **Export:** a folder instead of a ZIP; the history is always included and cannot be turned off.
- **History:** because changes within 30 s are coalesced, intermediate states within that window
  cannot be retrieved individually.
- **Trash:** never emptied automatically (decided). Permanent deletion does not affect copies of
  the database file.
- **Navigation:** anyone who reaches a permanently deleted document via "Back" sees the notice
  "was permanently deleted". The entry stays in the back history, though; it is not skipped.
- **Deleted document:** its history can be viewed, but a state can only be restored after
  bringing it back from the trash (the core refuses to save anyway).
- **`Ctrl/⌘ + K`** is caught before the editor. Whether BlockNote uses the shortcut itself (e.g.
  for links) has not been checked.
- **Tasks:** "Restore state" in the history also resets checkmarks (consistent, since the task is
  a block, but it may surprise). Tasks in documents in the trash are hidden. No shortcut: the view
  is only reachable via the header bar and the palette.
- **Tasks, checking off while a document is open:** currently not a problem, because the task
  list and a document are never open at the same time (the list waits for pending saves when it
  opens). F3 does not change that either: only a document can stand beside a document, never the
  task list. If the list ever became a column, checking off from outside would have to update the
  open editor, otherwise its next save overwrites the checkmark.
- **Folder selection for export** (F4, implemented):
  - You are asked every time; there is no "export to the last folder without asking". The dialog
    does start there, though.
  - Verified on Linux (Xvfb, the system's GTK dialog, operated via `xdotool`): choosing, export to
    the chosen folder, second dialog starts there, cancel. macOS and Windows not verified. The
    dialog follows the system language (English in the test).
  - The browser preview has no dialog; export is only simulated there, as before.
- **Go to date** (F5, implemented):
  - The date recognition is our own and covers the usual German and English patterns (English
    since F24: "yesterday", "last Monday", "Dec 3", "2 weeks ago"): „gestern“ (yesterday),
    „Mo“, „letzten Montag“ (last Monday), „letzte Woche“ (last week), „3.11.“,
    „3. November 2025“, „vor 2 Wochen“ (2 weeks ago). Not recognised are e.g.
    „Anfang Dezember“ (early December), „Weihnachten“ (Christmas) or a month on its own
    („November“).
  - Without a year, „3.11.“ always means this year, even if the day is in the future.
  - A bare number is never suggested as a target, so that searches such as "2026" are not read as
    a time.
  - Clicking the time axis at the edge still does not jump; it creates a document there (as since
    phase 1). The UI draft intended jumping.
- **Zoom levels of the time axis** (19.12.2026, implemented):
  - Clicking still creates a document. Jumping to a point in time (single click, with "create" on
    double click, or dragging the band) is the obvious next step now that the window can be
    narrow; not decided yet.
  - The window follows the band by re-centring once it leaves; there is no animation of the
    window itself. Whether that feels calm enough with real data is unverified (only checked with
    generated demo data in the browser preview).
  - Bars are scaled to the busiest week in the window, so the same week can look longer or
    shorter depending on the level.
- **Removed blocks in the history** (F6, implemented):
  - Only visible for earlier states. The last point of the slider is the editable editor; so what
    was removed in the very last step is only visible via the per-block history or after a
    further change.
  - A removed block is placed after its last predecessor that still exists. If that predecessor
    was moved at the same time, the removed block lands at the start of its list: it is visible,
    but not necessarily at its exact old position.
  - Marked only by colour and strike-through (as with "changed"); screen readers only learn the
    count via the status line, not which block it is.
  - The first save of demo data (browser preview) marks all blocks as changed, because the editor
    adds missing default properties. Real documents are always saved by the editor.
- **Per-block history** (F2, implemented):
  - Only for blocks still in the document. A deleted block no longer has a place in the editor
    where you could click the clock; the history of the whole document remains for that. They are
    visible in the time slider (F6), though, and "Restore this state" on the state before brings
    them back (but sets the whole document to that state).
  - The diff only compares the readable text. Pure formatting changes (bold, colour) appear as a
    version with no marked words; a change of block type is shown.
  - Restoring reloads the editor: undo (`Ctrl/⌘ + Z`) no longer reaches back past it, and the
    cursor jumps to the end of the block. Going back is done via another version.
  - A document in the trash does not offer the clock (the editor is read-only).
  - Verified with Rust and component tests and in the browser preview with the real BlockNote
    side menu. In the preview the in-memory API does not coalesce, so every save is a version
    there. Not verified separately in the desktop window.
- **Documents side by side** (F3, implemented):
  - While two documents are open, the context sidebar is missing. A different second document is
    chosen via the command palette (`Ctrl/⌘ + Enter`) or after closing the second column.
  - Document links in the second column open in the main document, not in the column itself.
  - Only one second document, no adjustable column width (fixed 50/50).
  - Verified with component tests and in the browser preview (typing in the second column is
    saved, swapping loads the saved state). Not verified separately in the desktop window
    (WebKitGTK). The layout uses CSS `:has()`, which WebKit supports since Safari 15.4.
- **Due dates:** a chip's status (overdue/today), the badges on document cards and the groups of
  the task view are recalculated every minute (shared clock, `src/lib/clock.ts`), so they stay
  correct even if the app stays open past midnight. All-day due dates are tied to the start of the
  day in the zone where they were set; after travelling to another zone the day may be shown
  shifted by one. There are no recurrences.
- **Reminders** (F14, implemented):
  - Only while the app is running. With autostart (F9, optional, off by default) from login;
    without it only once Weile is opened, and then missed ones arrive as one combined
    notification.
  - No "remind me later": a reminder that has been sent does not come again unless the due date
    is changed.
  - Verified only on Linux, with a mock notification service under Xvfb: the notification arrives
    once, clicking opens the task view. On Linux the sender is the name of the executable
    (`notify-rust`, not overridden by the plugin); since 13.12.2026 it is `weile` instead of
    `context-app`. The notification itself has not been triggered again with the new name.
  - **macOS** not verified. According to the plugin source, the plugin does not ask for
    permission on desktop; in the development build notifications appear as "Terminal". Whether
    macOS shows notifications from an app that is only ad-hoc signed is open; that is what the
    "Test notification" is for.
  - **Windows** not verified. According to the plugin source, a click is only reported while the
    notification is on screen, not from the Action Center; the app ID is only set for the
    installed app (not for `tauri dev`).
- **In-memory API** (browser preview and tests) is simpler than the Rust core: one state per
  save, no coalescing, search only in title and start of text. The same applies to people.
- **People search** only folds common umlauts and accents (ä, ö, ü, ß, é, ñ, ø …), not all Unicode
  characters; the frontend (browser preview) folds a little more than the Rust core.
- **Searching for people in notes** finds the name that applied at the last save or rename. A
  person's nickname, company etc. do not make a note findable.
- **Empty trash** deletes people one after another (one `VACUUM` each); with many people in the
  trash this takes a while.
- **Birthday with a two-digit year** („6.12.80“): 20YY as long as that is not in the future,
  otherwise 19YY.

## 2a. People: not verified

- **vCard exchange with real programs** (Apple Contacts, Google Contacts, Outlook, Android):
  neither importing their files nor importing our file there has been tried. Only hand-written
  examples following the RFC and Apple practice (from training knowledge) are verified.
- **File selection in the desktop app:** the vCard import uses a plain `<input type="file">`.
  That this opens the system dialog in Tauri's WebViews (WebKitGTK, WKWebView, WebView2) is
  training knowledge and has not been tried; only verified in the browser (Chromium). If not:
  switch to the dialog plugin (see F4).
- **The desktop app itself** has not been operated with people, only built; verified are the Rust
  core (`cargo test`), the UI with the in-memory API (Vitest) and the real editor in the browser
  (Playwright: `@` mention, clicking the mention, layout at 400/680/720 px).
- **Privacy:** people are third-party data. Permanent deletion removes them including their
  history from the database, but not from exports, `.vcf` files or backup copies.

## 2b. Storage: risks and not verified

- **Backups (F21):** backing up, verifying, retention, restoring and the backup before migrations
  have Rust tests; the UI has component tests. **Verified (14.12.2026, Linux/Xvfb, debug build,
  operated via `xdotool`):** "Back up now", restoring via "…" → Backups with confirmation,
  reloading the UI (timeline shows the old state, a note created later is gone, search no longer
  finds it), the backup "before restore" is created and can itself be restored (undo),
  `integrity_check` afterwards `ok`, state persists after quitting and restarting.
  **Fixed bug (14.12.2026):** an open note window was not reloaded on restore; if you typed there,
  its editor saved the whole old state and silently undid the restore for that note. Now the app
  closes all note windows before restoring and waits until they have saved (at most 5 s, otherwise
  it aborts with a notice and nothing is changed). Whatever they still save ends up in the backup
  "before restore". Verified in the real app: typed in the note window and restored immediately →
  window closed, restore persists, the typed text is in the backup before. The same applies to
  moving and switching the library (only verified with Rust tests, not in the real app). A note
  window that does not close by itself (hung frontend) has not been tried.
  **Not verified:** the folder dialog for the target folder in the real app, recovering
  attachments in the real app, the hourly check over days, the error message with quit when the
  backup before a migration fails. A backup in the same folder as the database does not protect
  against disk failure. Attachments (F23) are mirrored to `<backup folder>/attachments/` on every
  backup and recovered on restore.
- **Second backup location (F25, 21.12.2026):** copying, verifying, cleaning up only this
  library's backups (`libraryId`), the 3-day warning and "Create library from backup …" have Rust
  tests (`crates/weile-core/tests/second.rs`, `tests/library.rs`); the UI has component tests.
  **Not verified:** with a real sync service (iCloud Drive, Dropbox, OneDrive, Nextcloud), the
  dialogs in the real app, the hourly run over days. **Known limits:** Weile cannot see whether
  the sync service actually uploaded; the provider's trash keeps deleted backups (and so
  permanently deleted notes) longer than the retention says; attachments in the second folder are
  never cleaned up (as in the first); backups made before 21.12.2026 carry no library ID and are
  not copied (choosing the folder makes a fresh backup right away); with "Files on demand"
  (iCloud "Optimize storage", OneDrive) older copies may only exist online, which is fine for
  restoring but not tried. **Two running copies of the same library** (a library folder copied by
  hand, or "Create library from backup" while the old one keeps running) share one `libraryId`;
  in a shared second folder their clean-up then deletes each other's daily copies, without a
  warning. A restored library is meant to replace the old one (new computer); detecting a second
  live series is not built.
- **Attachments (F23):** core (storage, duplicates, clean-up, backups, EXIF) and UI (dropping
  onto the timeline and into a note, blocks) have tests; dropped into the browser with Chrome via
  a script: image, PDF, text and file card are displayed. **Not verified:** dropping from
  Finder/Explorer in the real app (WKWebView, WebView2, WebKitGTK), PDF display outside Chrome
  (on Linux/WebKitGTK probably no embedded PDF viewer), HEIC images, seeking in videos via the
  custom protocol, "Open" in the associated program, files close to 512 MB. The export copies the
  files referenced by the JSON (including earlier versions) or Markdown to `anhaenge/` and links
  them relatively in the Markdown; attachments only from documents in the trash are left out.
  Verified with Rust and component tests, not in the real app. Mirrored attachments in the backup
  folder are never cleaned up.
- **Library folder (F22):** copying, verifying, clean-up, lock and sync detection have Rust
  tests, the view has component tests. **Verified (13.12.2026, macOS):** moving in the real app
  (folder dialog, copy, continuing to work at the new location). **Not verified:** "Open another
  library" and "Open library in default folder", "Delete old folder", MCP after switching, network shares,
  Windows/Linux. The start-up dialogs (unreachable location, foreign lock, database that cannot be opened) were tried on
  Linux on 25.12.2026, after a fix: until then Weile ended there without a word. Windows and macOS not tried; "Choose another
  location …" not tried at all. The lock only protects if both machines see the folder; it is not renewed
  continuously. The app only recognises sync folders by known names.
- **Note windows:** component tests for opening, bringing to the front, links into the main
  window and discarding on close. **Not verified:** several windows in the real app on Windows and
  Linux; keyboard shortcuts in the note window (Ctrl/⌘+K, Esc) have no effect there. When
  restoring a backup and when switching the library, all note windows are closed (see Backups).
- **No re-import of the JSON export** (F7); restoring goes through the backups.
- **No encryption:** notes, third-party contact details and the MCP token (`agentToken`) are
  stored in plain text in the database. Deliberately so (ARCHITECTURE.md 6.9, 6.11); assumes disk
  encryption.
- **SQLite version (verified 13.12.2026):** according to sqlite.org (howtocorrupt.html 8.1,
  wal.html 11) there was a bug in resetting the WAL file from 3.7.0 to 3.51.2, fixed in 3.51.3.
  `libsqlite3-sys` 0.40.0 (feature `bundled`) ships SQLite 3.54.1 according to its `sqlite3.h`,
  so it is not affected. Check again when updating the crate.
- **Not verified:** the concrete paths of `app_data_dir` per operating system, redirection of
  "Documents" by OneDrive, BlockNote's image/file blocks (all training knowledge).

## 2c. Two UI languages (F24): not verified

- Implemented on 15.12.2026 (UI.md "Language", ARCHITECTURE.md 6.14). Verified with tests: every
  UI string has an English entry with matching placeholders, the app renders in English and
  switches in Settings, English and German date input, English formatting, Rust messages in both
  languages, MCP output in English, `#private` hides like `#privat`.
- **Verified on macOS (16.12.2026, TEST build):** switching the language in Settings, including
  the tray menu.
- **Not verified in the real app:** the system language detection with `sys-locale` on Windows
  and Linux; the macOS app menu relabelling after a switch; startup dialogs
  (library unreachable/locked) and reminders in English; the English BlockNote menus.
- **Known gaps:** open note windows switch only when reopened; the stored display name „Ohne
  Namen“ of a person without any name stays German; developer log lines (`eprintln!`) stay German.
  English wording has not been reviewed by a native speaker.

## 2d. Task board (Kanban): not verified

- Implemented on 16.12.2026 (UI.md 7a1, ARCHITECTURE.md 6.5c "Phases / board"). Verified with
  tests: phase derivation in Rust and TypeScript, migration 0007, `set_task_status` with history
  and kept due date, archiving and restoring, board via drag and drop and via the card menu,
  layout remembered; in the browser preview (Chromium): dragging a card, the chip menu in the
  editor, `/` → "Waiting", no overflow at 400/680/720 px in German and English.
- **Not verified in the real app:** drag and drop in the Tauri web views (WebKit on macOS and
  Linux, WebView2 on Windows); HTML5 drag and drop in WebKitGTK has had quirks before. The card
  menu works without dragging in any case. Not tried with a screen reader.
- **Known gaps:**
  - Ticking a task in the editor leaves an "In progress"/"Waiting" chip in place (shown faded,
    ignored); it disappears only when the phase is changed via the chip, list or board.
  - No order within a column (cards follow the documents); no custom columns or WIP limits.
  - The MCP tools neither show nor set phases (nor due dates).
  - The board loads at most 100 done tasks, the archive at most 200.

## 2e. Topics: not verified

- Implemented on 16.12.2026 (UI.md 7c1, ARCHITECTURE.md 6.16). Verified with tests: migration
  0008, timeline/near/search/suggest ordering, mention counts, conversion with history and kept
  anchor time, MCP output, the Topics tab, `@` creation and linking, the topic sidebar,
  conversion in both directions; no overflow at 400/680/720 px in German and English (Chromium
  preview).
- **Not verified in the real app** (Tauri web views on macOS, Windows, Linux).
- **Known gaps:**
  - The MCP server cannot convert notes into topics or back (it can create topics since
    17.12.2026).
  - "New topic "…"" in the `@` menu is offered unless a name matches exactly, so "@watt" offers a
    new topic although "Wattturnier" exists (shown above it). Deliberate, as for people.
  - A topic's sidebar lists only notes that link to it with `@`; a note that merely mentions the
    word does not count. Tags are a separate mechanism.
  - The quick note (`Ctrl/⌘+Alt+N`) always creates a note, never a topic.
  - No sub-topics, folders or manual order.

## 2f. Graph: not verified

- Implemented on 17.12.2026 (UI.md 7c2, ARCHITECTURE.md 6.17), not part of 0.2.0. Verified with
  tests: the core query (trash, duplicate and self-links), building, filtering, neighbourhood and
  time ticks, the Graph tab with filters, search and highlighting, the sidebar graph; in Chromium:
  drawing, hover and clicking a person, no overflow at 400/680/720 px in German and English.
- **Not verified in the real app** (Tauri web views on macOS, Windows, Linux).
- **Known gaps:**
  - Performance with large libraries (thousands of notes) not measured. When expanded, the
    sidebar loads the whole graph again after each save and computes the neighbourhood in the
    browser (collapsed by default, then it loads nothing).
  - The canvas itself cannot be used with the keyboard; the search list is the accessible way.
  - Labels can overlap when points are close; they are hidden when zoomed out.
  - The side-by-side column and note windows have no "Show in the full graph".
  - Positions are not saved; the layout differs a little each time.
  - No filter by time range, no colour groups by tag (Obsidian has both).

## 2g. Unlinked mentions: not verified

- Implemented on 17.12.2026 (ARCHITECTURE.md 6.18, UI.md 7c3), not part of 0.2.0. Verified with
  tests: matching (full name, nickname, unique first name, word boundaries, links, code, tables,
  overlapping names), linking in text and table cells with formatting kept, hiding, the person
  page; in Chromium with the real editor: a typed name is suggested and "Link" turns it into a
  mention chip.
- **Not verified in the real app** (Tauri web views).
- **Known gaps:**
  - A name split by formatting („Anna **Berger**“) is not found; neither are inflected forms („Annas Idee“), last names alone („Frau Berger“) or
    spellings without accents („Muller“ for „Müller“).
  - The first name alone can still be a false hit (e.g. „Mark“, „Rose“); "Hide" is per document.
  - The person page checks at most 40 search hits and loads each of those documents; with many
    hits, older documents can be missing. Performance with large libraries not measured.
  - The sidebar loads the document and all people again after every save.

## 2h. Calendar subscriptions: not verified

- Implemented on 17.12.2026 (ARCHITECTURE.md 6.19, UI.md 7c4), not part of 0.2.0. Verified with
  tests: the parser (time zones incl. Windows names, recurrences with COUNT/UNTIL/BYDAY/
  BYSETPOS, EXDATE, moved and cancelled occurrences, all-day events, folded lines), storage and
  links to notes, the timeline rows, the dialog (known people mentioned, ticked unknown people
  created), the sidebar and Settings; in Chromium the whole flow with the demo calendar. One real
  fetch on Linux: Google's public German holiday calendar (69 events, no warnings); a page that
  is not a calendar and an unknown Google address give readable errors.
- **Not verified:**
  - Real private calendars from Google, Outlook/Microsoft 365, iCloud and Nextcloud (secret
    addresses, Outlook's time zone names, large calendars, events moved after the first fetch).
  - The build of `aws-lc-rs` in the Windows and macOS CI jobs and installers.
  - The app in the real Tauri web views; the 30-minute refresh over hours and after sleep.
- **Known gaps:**
  - Your own addresses must be entered once (Settings → Calendar, or "That's me" in the dialog);
    until then you appear as an unknown attendee. Weile does not guess them from the calendar.
  - Not supported: `FREQ=HOURLY/MINUTELY`, `BYWEEKNO`, `BYYEARDAY`, `RANGE=THISANDFUTURE`,
    `VTIMEZONE` definitions of zones that have no IANA or known Windows name (shown as warnings).
  - The Windows time zone table is an excerpt; rare zones fall back to local time with a warning.
  - The ICS address is stored unencrypted in the library (and therefore in backups).
  - A cancelled event that already has a note disappears from the calendar list, the note stays.
  - Many events can make the timeline busy; the checkbox hides them all, not per calendar.
  - Agents (MCP) cannot read calendars.

## 2i. Mail inbox (F11): not verified

- Implemented on 19.12.2026 (ARCHITECTURE.md 6.20), not part of a release. It replaces the open
  item F11 "Transfer from a phone"; the inbox folder through a sync service and LocalSend, the
  alternatives considered there, are not built. Verified with tests: settings and their checks,
  parsing (text, HTML only, attachments with and without a name, signature and phone footers,
  `dmarc=fail`), note creation (title, time, tasks and tags, attachments, closing paragraph, no
  links into the library), the decisions (allowlist, size, forged sender, at most 50 per check),
  no duplicate after a failed move, and the IMAP commands against a scripted server over an
  in-memory pipe (login refused, `MOVE` and `COPY`/`STORE`/`UID EXPUNGE`, folders below
  `INBOX.`). The keychain only with the `keyring` mock. Settings with Vitest; the layout in
  Chromium (browser preview).
- **Not verified:**
  - A real IMAP server. The test environment blocks outgoing connections to port 993, so TLS,
    the certificate check and real providers (Posteo, mailbox.org, Fastmail, GMX/Web.de, Gmail
    and iCloud with app passwords) are untested.
  - The system keychain on macOS, Windows and Linux. On macOS an unsigned build may ask for
    keychain access again after every update; on Linux without a Secret Service provider
    (GNOME Keyring, KWallet) the password cannot be stored and Settings say so.
  - Real phone mails: iOS Mail and Gmail with photos (HEIC/JPEG), voice memos (M4A), shared web
    pages; long HTML newsletters forwarded to the inbox.
  - The app in the real Tauri web views; the 5-minute check over hours and after sleep.
- **Known gaps:**
  - No OAuth: Gmail and Outlook need an app password (Gmail only with two-step verification).
    Whether Outlook.com still allows IMAP with an app password was not checked.
  - No STARTTLS (port 143); only implicit TLS.
  - No IMAP IDLE: a mail can take up to 5 minutes to appear.
  - Text and attachments are not interleaved: all text first, then all attachments.
  - The anchor time is when the mail was sent, not when a photo was taken (EXIF is not used).
  - Note and `mail_imports` entry are written in two steps; if the app dies exactly between
    them, the mail can come a second time.
  - The status shows the sender addresses of mails not imported (third-party data in the
    library's settings); the next check overwrites them.
  - Forged senders, see ARCHITECTURE.md 6.20, "Risks that stay".

## 2j. Sync between devices, stage 1 (foundation): not verified

- Implemented on 21.12.2026 (ARCHITECTURE.md 6.21), not part of a release. Only the foundation is
  there (device ID, clock, stamped versions, change log); sync cannot be used yet. Verified with
  tests in `weile-core`: clock, migration 0016 (including a large library), stamping on all write
  paths, restore, copied database, `open_library_store` (device from `device.json`; without a
  usable config folder the store stays without a device, logged only).
- `src-tauri` builds and is tested in the container since stage 3b (it only needed the GTK packages
  from `ci.yml`). What a lost or unreadable `device.json` and a restored backup mean for the device ID
  was settled in stage 3 (ARCHITECTURE.md 6.21, open points in 2l).

## 2k. Sync between devices, stage 2 (merging): not verified

- Implemented on 21.12.2026 (ARCHITECTURE.md 6.21a), not part of a release. Verified with tests in
  `weile-core` only (exchange, deletion, property tests); no network, no UI.
- **Accepted loss (decided in stage 3a, R9):** versions covered by a tombstone or a purge answer
  can be gone everywhere after a later winning "keep" (also with contradictory offline answers).
  Wants that no connected peer can fulfil are remembered (`sync_unservable`) and asked again only
  when the versions change; no grace period.
- `answer_purge_question(keep = false)` does not call `gc_attachments`; in a group the sync
  node calls `gc_attachments_synced(true)` as soon as every paired (not removed) device has a
  synced session, has confirmed everything this device has at that moment, and has reported
  nothing this device still lacks (decision U7, done in stage 3a). Never while one device is missing, so a device
  that stays offline keeps the files everywhere (disk only grows, no data loss). The search runs
  only after something was purged since the last run (in-memory flag, set again on every start).
  A device can clean up before its peers (in a star, a leaf before the hub); attachment records
  that no block or block version references are left out of the check digest and of repair, so
  this timing never shows up as a difference. "Every paired device" means the device's own
  peers. See 2l for an attachment that is reused at about the same time.
- `covers` in incoming packages is trusted without a check against the delivered `seq` values
  (stage 3a hardened the import; see 2l for what remains).
- The property tests (150 and 60 seeds) take about 58 s serially in debug, close to the 60 s
  target; `WEILE_SYNC_SEEDS` adjusts.
- **Spec 4.10/4.11: done in stage 3a** (union of `event_notes`, `mail_imports` and
  `reminders_sent`, calendar subscriptions row-wise; ARCHITECTURE 6.21b; since stage 4 every device reminds on its own). `event_notes` and
  `mail_imports.document_id` no longer have foreign keys, so hiding or purging a document no longer
  cascades. See 2l.
- **Import cost grows with history (stage 3):** materializing parses every structure tree and
  every block version of an affected document. Measured: releasing a note with ~1,700 blocks and
  ~1,500 structure versions takes ~200–400 ms (release build), about 10× in debug. Parse only
  heads, base and orphan candidates lazily; call `reindex_linking` only when the title or
  `deleted_at` changed.
- **LCS table in `sync/tree.rs`** is `(n+1)(m+1)` `usize` (about 200 MB for 5,000 siblings).
  Trim the common prefix and suffix first (stage 3).
- **`Replaced` in `store_foreign`** (same `uid`, higher `rev`) can move a row to another
  `document_id`/`block_id` without re-materializing the old document. Validate that a
  replacement keeps its object (stage 3).
- `discard_if_empty` now only discards held notes. Empty notes left over from before the sync
  migration (never held) are no longer swept at start-up; they stay as empty notes.
- **Conflict rows are per block, not per field (still so after stage 4):** with three concurrent
  heads, picking a version that did not touch a disputed field settles that field for the
  merged winner without asking. Likewise a `deleted` conflict shadows field conflicts among the
  live heads, and resolving it settles them implicitly. Nothing is lost (history keeps all
  versions), but the dialog should offer per-field choices or keep a residual conflict row.

## 2l. Sync between devices, stage 3a (network core): not verified

- Implemented on 21.12.2026 (ARCHITECTURE.md 6.21b), not part of a release. Verified with tests in
  `weile-core` and `weile-sync` over `127.0.0.1` only (pairing, TLS, session, resume after a
  break, three devices through a middle one, joining by snapshot, attachments, check and repair).
  Real networks, firewalls and real devices are untested. The app side is in 2m.
- **Removal records are final (decision U4), done in the final fix round:** `origin_device` of a
  `device_removal` record is not authenticated, so a removed (e.g. stolen) device could forge an
  "undo". `sync_removals.removed` is always 1, a record with 0 is rejected, and pairing a removed
  key is refused in both roles; re-pairing needs a **new key** ("Create new key"). Flip side:
  any paired device can remove any other for good (SECURITY.md).
- **Restore and join get a new device ID (U6), done in the final fix round:** so `seq` values are
  never reused. A session whose peer knows more of the own ID than the device itself (cloned
  database) pauses and asks to join again. A restore also takes a new key (3b); the old device row
  stays on the other devices until someone removes it there. The new ID is written to `device.json`
  right before the library is replaced; if that fails, nothing is restored or joined (never the new
  library with the old ID). If replacing fails, the old library goes on with its own ID.
- **Device IDs per library (R12), done in 3b:** older copies are recognised on every opening
  (ARCHITECTURE.md 6.21). What remains:
  - The high-water mark lags after a crash. If a library was edited after the last mark (opening,
    switch, exit, daily backup), the app crashed, and an older copy that is still at or past that mark
    is opened next, the copy keeps the ID and both can write under it. The same holds for two equally
    new copies opened in turn with a crash before the mark is written. The session pause ("behind its
    own history") is the safety net; it only helps while the copy has fewer entries than its peers know.
  - **A whole profile set back** (Time Machine, system image, VM snapshot) takes `device.json` and the
    library back together, so nothing looks wrong. If the device writes more than it lost before it
    meets the others, the pause does not trigger either, and log entries stand for different content.
    The check finds that, cannot repair it (`Error::LogTaken`), and both devices show the difference
    and which device has to join again, until they are equal (ARCHITECTURE.md 6.21b). Not recognised
    by itself before the first check. If the entries came through a third device, one of the other two
    has to join again as well; the text says so.
  - Of two equally new copies, the one edited first keeps the ID; the other gets a new one on its next
    opening and has to be paired again. Nothing is lost.
  - Deleting `device.json` gives every library a new ID; all devices have to be paired again.
  - An older Weile version that rewrites `device.json` drops the lists; afterwards only the library
    that ran under its `deviceId` keeps its ID, the others get new ones (pair again).
    If an older copy of a library is the first one opened after that, the copy can keep the ID,
    because the mark it would be compared with is gone; the session pause is the safety net again.
  - A library used alternately by two installations (an external drive between two computers, or DEV
    and TEST) gets a new ID and loses its pairing at each change, even without an edit in between:
    each installation only trusts IDs from its own `device.json`. Accepted; nothing is lost, only
    pairing is needed again. Backups do not pile up because of it: locally the retention counts over
    all tags, in the second location foreign copies go after 12 months (6.11).
- **Purged attachment reused at about the same time (U7):** if a note with an attachment is
  purged on one device while another device reuses the same attachment in another note, a device
  that already cleaned up can end up with a reference but no metadata or file until the next
  repairing check (manual, or automatic at most every 24 h). No last copy is lost: the device
  with the reference keeps its file. A device does wait when a peer reports entries that have
  not arrived yet (`Ack.vector`); what remains is a reuse after the peer's confirmation, and
  devices that are not paired directly (star). Possible remedy: a targeted metadata request for
  referenced hashes.
- **From the final review of 3a:** M4, M6, M7 and M9 are done in 3b. M8 remains (`epochs` may get an
  entry after `forget_peer`, `forgotten` grows without bound; harmless).
- **Backups without a device tag** (made before stage 3a, or at start-up before 3b) and those of other
  devices stay in the second backup location for 12 months. In the local folder a device that is only
  known through another one (not paired directly) keeps its copies of the last seven days for sure; older
  ones count together with this device's, if both use the same folder.
- **Settings the spec does not mention: decided with stage 5** (ARCHITECTURE.md 6.21i). `calendar.myEmails` and `unlinkedHidden`
  are shared, one entry per address and per hidden name; the views (`graphLocal`, `graphView`, `tasks.*`, `timelineAxisZoom`,
  `timelineEvents`) stay on the device. The spec's `contextWindow` is the key `contextWindowHours`.
- **Attachment clean-up can stay pending (no data loss, only disk space):** after the last paired
  device is removed, until the next purge; after a purge that arrives through a repair, until the
  next change or reconnect; and for as long as any referenced file cannot be obtained from a peer.
- `leave_sync` runs last in `restore_backup`; after `migrate` would be cleaner.
- **Smaller points deferred from the task reviews of stage 3a:**
  - Tests missing: reference equality for the 5000-sibling case, long lists in the random LCS test,
    `Replaced` for kinds other than Block, rejection of `:` in reminder IDs and of `rev != 1`,
    snapshot clearing `sync_unservable`, a busy snapshot server, repair with more than 1000 keys,
    pairing takeover in the initiator role; the `too_large` and check-timeout tests are weak.
  - Merge: corrupt JSON in versions that are not read no longer fails `materialize`; orphans can
    still parse the whole history; `canonical_calendar` maps a deleted ID to a live calendar with
    the same URL; the calendar cache can be stale; a calendar's `rev` can decrease.
  - Attachments: an old file extension can be left behind; a file with the wrong
    content is not detected by the check; the "damaged" flag is kept in memory only.
  - Protocol: the last `Ack` or `Bye` can be lost on a slow link when closing; an object that is too
    large is requested again in every session; an unanswered request is only repeated after a new
    package from the same peer or a reconnect; malformed entries in an answer count as "ahead"; a
    version whose log row is missing is not restored.
  - TLS: use `ParsedCertificate` instead of `rustls-webpki`; restrict signature schemes to Ed25519.
- **Carried over from 2k, still open:** import cost grows with history (stage 2 note; short-history
  import done), LCS table size in `sync/tree.rs`, `Replaced` in `store_foreign` validation.
- **Extra crate:** `rustls-webpki` (certificate parsing for the fingerprint); `serde_json` with
  `float_roundtrip`.

## 2m. Sync between devices, stage 3b (in the app): not verified

- Implemented on 22.12.2026 (ARCHITECTURE.md 6.21b and 6.21c, UI.md 7c6), not part of a release,
  at first only in DEV and TEST builds. Verified with automated tests on Linux: two managers in one
  process over `127.0.0.1` with a keychain in memory, the interface in jsdom and Chromium, mDNS by
  hand in the container. In addition two real instances of the app were driven against each other in the
  container (own network namespace, session bus and gnome-keyring each): search, pairing, join, edits
  both ways, restart, large attachments, an open deletion question, a profile set back, restore.
- **Only on real devices:** everything in [SYNC_TESTING.md](SYNC_TESTING.md). In particular:
  - The real keychains of Windows and macOS. An ad-hoc signed build may be asked again after every
    update.
  - The macOS permission for the local network: whether the prompt appears, whether the search
    recovers after permission without a restart, and whether an ad-hoc signed build loses it with every
    update (Apple TN3179 calls tracking such builds unreliable). `Info.plist` in the finished bundle
    was not looked at; the test only checks the file.
  - The Windows firewall prompt, also without administrator rights (then block rules are created
    whatever is clicked, according to Microsoft).
  - mDNS next to the system's own service on Windows and macOS (port 5353), over real Wi-Fi, and
    sleep, wake and changing networks.
  - A join in the real app: note windows closing, reload, agent and mail pausing, second backup
    location, quitting at the code and while attachments arrive; the native dialogs around the five
    library commands (restore, create from a backup, open another one, the question about its lock,
    move). Not in the checklist: quitting while the library itself is loaded or replaced, which is over
    too quickly with a small library; that was only tried in the container.
  - Bringing the window to the front for a code; `inert`, focus and clipboard in WebView2 and
    WKWebView; the event wiring in `AppSink` (no automated test).
  - Own addresses with a real VPN, WSL, Docker or Hyper-V; the card names are from knowledge.
  - `PermissionDenied` on binding a port (Windows reserves port ranges) is tested only as a mapping.
- **Measured** (5,000 notes with 20 blocks and 3 versions each, 252 MiB, release build, 4 cores,
  `sync_bench`): computing the check values takes 0.8 s to 1.1 s depending on the machine, a full
  `integrity_check` 1.7 s, a snapshot 0.4 s. All three run over a separate read connection: during
  five checks nobody waited longer than 0.15 ms for the library (decision V3). Still under its lock:
  `missing_attachments` after every import (0.07 s), and reading and importing records when a check
  really repairs something. Without WAL (some network drives) everything runs under the lock.
- **Open deletion questions** are left out of the check on all devices until they are answered,
  together with attachments used only there. If a device lost a part of the versions such a question is
  about, the check would not notice until then. The same if it lost **all** versions the deletion did not
  know and has no others: it then shows no question while the other device shows one, and the check says
  equal until the question is answered. After "keep" on a device that already cleaned up the
  attachment, its record comes back with the next repair, not at once.
- **Answer "delete" covers more than a deletion (core, `deletion.rs`, `write_record`):** a deletion records only what this
  device has really seen of the note (`tombstone_known`), the answer "delete" to a question records its whole version
  vector (`vector_of`). With four devices an edit can therefore be deleted without its author ever seeing a question. Not
  changed; the confirmation says "possibly changes that have not arrived here yet".
- **Text kept in a note window** is unknown to the main window (each window has its own memory): a deletion there is not held up
  by it, and it is gone when that window closes. "Open in main window" keeps the window open then; closing it asks first (UI.md 3a).
- **Accepted (rulings):**
  - R13: a library used alternately by two installations loses its pairing at each change (2l).
  - R17: two equally new, never edited copies of a library share device ID and key. "Create new key"
    in one takes the key of the other, which must then be paired again. No data is lost.
  - After a new key, a restore or joining again, the other devices keep the old entry of this device
    until someone removes it there; the interface says so.
  - Restoring a backup, a new key and leaving end all pairings of this device.
  - Leaving while paused, off or unreachable reaches nobody; the names are listed for removal by hand.
  - `mdns-sd` keeps records without a size limit, only with expiry (about 4 MB for 3,000 forged ones).
    Forged announcements can hide a real device; the typed address works.
  - One device can reach the group through another, but a joining device is only paired with the one it
    joined; direct connections need pairing each pair.
  - Notes created between the last count and the replacement are replaced uncounted; they are in the
    "before sync" backup. The window is short since agent and mail rest before the count.
- **Deferred, app shell:**
  - After a failed "Create new key" the next attempt reads the keychain again. If switching on fails to
    save while a port is being retried, the retries end. An old key entry can stay behind if a pause or
    crash comes before the clean-up; nobody reads it.
  - Linux: a Secret Service provider that reports a locked keyring as empty would look like a missing
    key (unverified).
  - `Checked` compares the library once before a command, not under the lock of the write (device
    settings, mail, calendar refresh; not notes). `Db::shared()` is safe only by convention.
  - Cancelling waits for a running mail fetch (up to 20 s) and for closing windows.
  - Fetching mail pauses for a join but not for a library switch (older than sync): a fetch that is
    running during "Open another library" can put the remaining mails into the new library.
  - Quitting in the middle of a join can leave an entry on the other device without a message: signing off
    may take 5 s, quitting allows 1.9 s.
  - PROD builds carry the macOS text about syncing notes, too. A calendar subscription on a local
    address could therefore bring up that sentence.
- **Deferred, network core:**
  - No `ping` between the hello and the start of the writer: a library locked for more than 30 s at
    that moment costs a needless reconnect. A link that needs more than 30 s for one TLS record (16 KiB)
    counts as dead.
  - A peer with a new key reads as "not reachable at any address", because every failed handshake while
    dialling does; the text names the case. A library locked for long on the other side can count as rejected attempts.
  - `leave` with an unreadable library names device IDs instead of names. If the final confirmation of
    a pairing is lost, one side can miss it; pairing again repairs that.
  - A device reachable at two addresses with a slow handshake may show "not reachable" for a moment.
  - A device that vanishes without a goodbye stays in the list until its records expire (120 s).
  - A cancelled join cannot stop the other device from finishing a snapshot it is producing.
  - If a third device repairs at the same moment, a check with repair can report a difference that is
    already gone; the next check corrects it. A short check alone reports nothing (R21), except after a
    repair that failed.
  - If IPv4 fails for a join on all network cards while IPv6 works, there is no error message of its own.
  - After joining again, the old entry of the device on the others keeps its red line ("not the same
    content") until someone removes it there or the app restarts.
  - A file the user adds by hand while another device waits for the same content arrives there only
    after a reconnect.
- **Deferred, interface:**
  - If the other device notices first that its library is damaged or the versions differ, only the
    general sentence appears. For a typed address, `key_conflict` cannot say on which side the old
    entry is; the raw text does.
  - The accepting device cannot withdraw a confirmed code, only stop watching.
  - Reloading the window in the middle of a join forgets the name of the other device.
  - A system-wide quick note during a dialog brings up the window but creates nothing.
- **Deferred, tests:** the 100 and 400 ms margins in the liveness tests are tight (raise them if CI is
  flaky); the last check right before a session starts has no test of its own; losing the mDNS
  subscription after an event flood is only tested in parts.
- **Still to come:**
  1. Before a release with sync: the full run of SYNC_TESTING.md on Windows and macOS, not only the steps marked ★ (at least
     restoring a backup and changing the network too). Sync is in PROD builds since 25.12.2026, off until turned on, because the
     user wants to test there directly ("In PROD testen" in SYNC_TESTING.md). If the test shows something serious,
     `Env::sync_available` takes it out again. Going back to an older version was rehearsed with the core of 0.2.0 and of
     21.12.2026 on Linux only, not with the app on Windows or macOS. Then also reword the notice in the view "Sync".
  2. Repair stage 3, "take <device>'s state", for entries that still differ after a check. Left out
     of stage 4 (user decision V4, 22.12.2026): the message, the diagnostic and joining again stay.

## 2n. Sync between devices, stage 4 (open notes, conflicts, deletion questions): not verified

- Implemented on 24.12.2026 (ARCHITECTURE.md 6.21a and 6.21d to 6.21h, UI.md 7c6), not part of a release. Verified with automated tests, and by driving two real instances of the app (WebKitGTK) against
  each other in the container: typing at the same time in different blocks and in the same one, a note with 1,700 blocks,
  disconnecting, conflicts, deletion questions, note windows, attachments over a slow link, two notes for one
  appointment, the person page. **Nothing of it on Windows or macOS**, nor with a real input method (accents by holding a key,
  emoji, Chinese or Japanese) or over a real network: [SYNC_TESTING.md](SYNC_TESTING.md).
- **Quitting with unsaved text asks first** (ARCHITECTURE.md 6.8, UI.md 3a), and so does closing a note window. Tried on
  Linux in the real app (locked database, frozen window, hidden main window, note window). Open:
  - Not tried on Windows and macOS: whether the window with the question really comes to the front there, and the dialog of the
    system that asks if no window can. On macOS it is not known what Escape does there (first button: "Keep Weile open").
  - What stands in the open link field of the editor does not count. Text whose window crashed is unknown: the question says only
    that the window does not respond.
  - Copying in the question settles only text of the window that asks and that is kept nowhere else; other windows keep theirs.
  - On X11 without a clipboard manager, copied text is gone once Weile quits: paste it elsewhere first.
  - Logging out and shutting down do not ask (4a).
  - Switching the library or restoring a backup is refused while a note window has text that cannot be saved.
  - Whether an input method hands over its text when the window loses the focus (`src/lib/quit.ts`) was only tested with
    simulated events.
  - Quitting waits for note windows (tried on Linux, 11 of 11 with text typed just before). On Windows and macOS (⌘Q comes from the
    menu there) not tried. Logging out, shutting down and the Dock menu do not take this path (4a).
  - A save that never answers blocks the later ones. Quitting and closing the note window ask after 4 s then.
  - With "closing quits Weile", typing extremely fast (10 ms per key) and closing the window at once cut off the last 3 to 5
    characters (3 of 3 on Linux); at 30 to 60 ms per key nothing was missing (6 of 6).
  - Importing dropped files counts as a running save: until a large import ends, quitting asks after 4 s, the task list
    does not load, and opening a note in a new window waits (read in the code, not tried).
  - If the file with the device ID cannot be written on exit and there is no error output, `eprintln!` in `library.rs`
    panics; whether that blocks exiting is untested. The same call sits in the threads for reminders, calendars and backups.
- **Seen in the trial run, not changed:**
  - On the device that deleted for good, a question cannot name the note, because the title is gone there. It says so and gives the
    time of the deletion; two notes deleted within the same minute look the same. The message afterwards only counts them.
  - Typing several times in a place that is already in conflict can give several versions of the same device to choose from.
  - The same calendar added on both devices becomes one; the device whose subscription goes shows no events until its next
    fetch (up to 30 minutes, or "Fetch now").
  - Linux: a video does not play in the note (media error 4 for `weile-file://`). This is a limit of WebKitGTK for own
    schemes: a minimal program without any code of Weile fails the same way. That it works on Windows and macOS is only assumed:
    SYNC_TESTING step 14.
- **Merging, rare cases where a value wins without a question** (all devices end up equal; except for deletions the other
  value stays in the stored history):
  - Both devices enter the same value independently while one of them coalesces: a later change can win unmarked.
  - A tick that already stood there, saved together with new text, while the other device unticks unaware: unticked.
    Ticked and unticked there, only text saved here, then ticked here: ticked. A title taken back there (ARCHITECTURE 6.21a).
  - Three or more devices: a cut-off package, "Keep" and a second deletion by a device that never saw an edit can delete that
    edit without a question. The same if an empty new note was held back in between (`held.rs`, untested).
  - After "Keep", own versions that the device had deleted for good and not yet fetched again can go with a second permanent
    deletion, without a question. Accepted: the same user had them and deleted them.
  - Undoing the deletion of a block brings its conflict back, but not a question "deleted or edited" that was open at that
    moment: the deletion decided it.
  - Text the deleting device knew can go if it undoes or retypes while the other device answers "Keep".
  - Editing a version that was deleted elsewhere can bring back an older value of a field nobody touched (e.g. the type).
- **Merging, a question too many:** typing on in a text the other device is writing at that moment (within 30 s); a second
  window of the same device that ticks an old state; pairing or a new device ID while an editor is open; a tick, a
  due date and the tick taken back in the task list before the open window saves (`open_docs.rs`); a settled conflict can
  return if both devices deleted the block and one undoes it. Without pairing: one window deletes a block, the other edits it.
- **Order of blocks:** never marked. An outdated order can win; with three devices, a move can be undone
  if a block was deleted on one and edited on another device; clocks more than some minutes apart can prefer a made-up
  order after "Keep". Texts are not affected.
- **History:** while the question "deleted or edited" is open and the edit is older than the deletion, the block stands in the
  note but not in the newest point (`document_at` goes by time); restoring that point removes it, its text stays in the point of the
  edit. An edit is in no point if its device went on typing elsewhere in the note until after the deletion. With clocks hours apart, the
  newest point can show a paragraph that was deleted (older behaviour, seen in a random test at 10 hours).
- **Two windows, same line, in the normal app:** the text that was replaced stays marked as open, because there is nothing to choose
  there. If sync is switched on in that library later, all of these appear at once as "changed in two places", even long after. Nothing
  is lost, and choosing the text shown settles each one. Four collisions in one line leave four versions to choose from.
- **Two windows, no message about replaced text:** once a line was deleted in one window while it was edited in the other, later collisions
  in that line are not reported any more. The replaced text is in the history.
- **"Open in new window" from another note window** while the main window could not save that note: the main window gives the note up and
  no longer retries on its own. The text can be copied, and quitting still asks. Better would be to keep the note there until it is saved.
- **An empty note can be discarded although it just got its own window:** new note, then a double click on "Open in new window", if both
  answers arrive within a few milliseconds. Seen only in a test with simulated times; nothing typed is lost.
- **Reminders:** once per device and due date. A build before stage 4 used afterwards on the same library, or a computer with
  such a build that joins, reminds once more, in one collective message, because it does not know the new record of what was sent. The same after
  restoring a backup from before the reminder, as always.
- **Cost of deletions:** the sync status goes through every note and person ever deleted for good (`purge_questions` in
  `deletion.rs`), so it slows down as they add up: measured 54 ms with 1,000 of them, 217 ms with 4,000.
- **Two versions of Weile in one group:** while one device still runs the build before stage 4, an open note there overwrites what
  arrives. Both must be updated before the same note is edited on both, and no device should be paired anew before that. Weile
  does not check it; SYNC_TESTING.md and the changelog say so.
- **Blocks merged as a whole** (ARCHITECTURE 6.21a): if one device changes the type of a block and the other its text, and the two do not fit, one
  version is shown and the other can be picked. They cannot be combined, not even a new colour with the other's text. If typing on
  makes both fit again, the other version is offered with the text shown now (its own text stays in the history). A device that still runs an
  older build shows such a block differently until it is updated.
  If both devices change the type of the same block in turn, the versions to choose from pile up (9 at most in the random test);
  one choice settles them all. A tick here and "turn into paragraph" there give two versions that look the same, because a
  paragraph shows no tick.
- **A choice the author does not know of yet:** a chosen text is replaced when the device that wrote it types on before
  the choice has arrived there (random test, seed 53070312; older behaviour). The chosen text stays in the history.
- **A block that cannot be loaded** is shown as a paragraph with its text. This stays so for a block whose conflict was already
  settled by an older build: the update only merges again what is still open, and the library keeps the damaged form until type or text
  of that block is edited. Restoring a point of the history that contains such a block writes the damaged form again. A picture that wrongly has text shows the text, not the picture;
  its address stays in the library.
- **Merging, technical:** an older build used in between on the same library leaves results of the old rules until the next import
  (`merge_rule` is already set). A device that joins gets a copy without it, so it merges again after its update. A repair can run although own requests are still open (`check.rs`; sent twice, nothing lost).
  Unchecked: whether a complete clone of a computer can pair with the original. Not measured: saves with an outdated mark without pairing. The comment
  on the known versions in `deletion.rs` is not true for first versions from migration 0016. No test for
  `removed_by` returning `None`, nor for `notify_changed` after a decision.
- **Open note, limits:** if foreign text arrives inside something typed here, that one step can no longer be undone. If undo
  brings back several deleted blocks at once and one has returned from the other device meanwhile, both are shown.
  Undo never takes back a choice between versions; after one it can bring a deleted word into the chosen version (visible).
  Changes from elsewhere wait, without a time limit or a hint, while a menu (`#`, `@`, `/`, emoji, block menu), an input field (date, link, file) or a
  drag is open. An answer to a save that is replaced by a load can leave a block visible
  that was deleted or unticked there although "Saved" is shown (`Editor.tsx`, `liveMerge.ts`; not seen in the trial run). A task
  ticked in the list and then deleted here while saving fails comes back. `checked` on a paragraph is invisible.
- **Open person, limits:** no visible save state (an error message and automatic retry only, as before). A second save in rare cases.
  The focus is lost if the row with the cursor was removed there. A field changed again during a save while the window
  closes abruptly can leave one own older value to choose from. Spaces around an email address stay until the field is left.
- **Text kept after a failed save:** in a note window, "Copy text" does not release it if the note was deleted for good
  elsewhere (closing works). "Connect to a device" refuses while such text exists and offers
  no "Discard". Typing during a slow save can show "could not be saved" although it was; the same when typing on during "move to trash". Moving a note to the trash in a
  note window closes it without asking (unverified). No tests for the reset after a refused move to the main window and for
  the order of saving and checking.
- **Messages:** "back from the trash" is lost if the app quits within the second in which it is collected, and other messages if sync
  stops while reading fails. A view from before trashing and restoring is still accepted if nothing else changed. A new
  block from elsewhere that was also edited here in a second window reads "Changed in another window".
- **Files:** the hint cannot say whether the other device has the file. If there is no space for it here, the connection
  ends with an error (shown in the view "Sync") and is tried again at growing intervals, up to a minute; the hint then changes
  between "being loaded" and "missing" without the reason. After adding a missing file again by hand, the hint stays until the
  note is reopened. Short hints keep empty lines on narrow screens; a much longer device name makes the hint grow.
- **Notes for one appointment:** if the other note is renamed, its old title stays in the menu until the next message
  about notes or calendars.
- **Small things in the interface:** the buttons of the dialog jump at 400 px with long names; places of a person are ordered by the internal
  name of the field; printing shows the line "changed on two devices"; every write of an AI agent reloads the
  status (50 writes, 50 loads).

## 2o. Sync between devices, stage 5 (shared settings, mail inbox): not verified

- Implemented on 25.12.2026 (ARCHITECTURE.md 6.21i, UI.md 7c5 and 7d), not part of a release.
  Verified with automated tests, and with two real instances of the app on Linux: both paired with schema 18, then updated one after the
  other; settings changed in both directions, connected and disconnected; the mail inbox with a mail server made for the test; restoring
  a backup from before the update.
- **Not tried:** Windows and macOS with their keychains (among them the user name that differs only in upper and lower case on Windows), a
  real mail server, three devices, the English texts in the real app. The new message for equal version numbers was only seen in
  tests. Checklist: [SYNC_TESTING.md](SYNC_TESTING.md), steps 20 to 23.
- **Settings, limits:**
  - A faulty device that sends an invalid setting stops the sync with it: the package is refused as a whole and
    the error is shown in the view "Sync". Nothing more arrives from it until that device is repaired or removed.
  - At the first merge after the update nobody knows which value is newer: that of the device with the larger ID holds. A
    deliberately chosen 09:00 for all-day tasks always loses to another time, because it cannot be told from the default.
  - With three or more devices, deleting a note or person for good can bring one more question "Keep or delete?" than needed. After the
    migration the log alone does not always prove what the deleting device knew; in doubt Weile asks (`last_before` in `deletion.rs`).
- **Mail inbox, limits:**
  - Turning it off elsewhere takes effect only once the devices have synced. If both fetch the same mailbox before that, a mail can
    become two notes, on both devices. Weile does not merge them.
  - If it was turned off from elsewhere, but no device is paired any more when this one learns of it, it goes on
    fetching (decided: otherwise nobody would). If both fetch the same mailbox, a mail lands only on the device that comes
    first, or on both if they fetch at the same moment.
  - Restoring an older backup brings back the inbox as it was then, possibly switched on, without a word. After pairing again
    each device names the other one in the settings.
  - Only directly paired devices are listed and can be turned off. One that is known only through a third is not mentioned.
  - The notice "now off here" is kept in memory only: if Weile ends before the main window has shown it, it does not come again. The inbox
    is off, as the settings show.
  - "Will be turned off there once it is connected." stays until the next action or until the settings are left, also when it has happened.
  - If "Remove" cannot delete the password from the keychain, it says so, but there is no way to try again in Weile: the account is no longer known. The
    entry has to be deleted in the keychain (`<app identifier>.mail-inbox`).
  - Saving, leaving the settings, coming back and saving again while the first save still runs starts two saves; the one that ends last
    wins.
- **Seen in the trial run, not changed:**
  - "The backup is restored. Sync is now off on this device." stays until it is closed, even when sync is on and connected again.
  - Other notices, such as "back from the trash", may be lost right after the start in the same way as the one for the mail inbox was
    (read in the code, not tried).

## 2p. Canvas: not verified

- Operated only in Chromium under Linux (Playwright, in-memory API). In the app on macOS and Windows not tried: dragging, scrolling with a
  trackpad, and pinching on macOS, where WebKit reports its own events (`gesturechange`) that no test here covers.
- Two real devices with the same canvas open: covered only by tests of the core and of the view.
- Large canvases (several hundred cards) were not measured.
- Every key press in a card saves the whole block list after a pause, like in a note.
- Schema 19 → 20 with a library of a real user: tested with generated libraries only.

## 2q. Saved links: not verified

- Tried in the app under Linux (WebKitGTK): pasting in the tab and in a note, fetching two real pages, and opening from the tab and from a
  link in text. In the app on macOS and Windows not tried: pasting an address, and whether a click opens the browser.
- Fetching was tried against 15 real sites from a server: 7 gave a usable title. Some refuse programs (403, 429) or send a page
  that only names the service. From a private connection the result may differ.
- Behind a proxy, names that lead into the own network are not recognised (the proxy resolves them).
- Two devices that each save their first link before syncing create two topics "Linksammlung". Both work; one can be moved by hand.
- Several thousand links in the view were not measured; the list is not cut.

## 3. Platforms and distribution

- **Installers on real devices:** **macOS verified (16.12.2026)** by the project owner with the
  TEST build from the Bundle workflow (`Weile Test_0.1.0_universal.dmg`): installing, approval
  under "Privacy & Security", "Weile (TEST)" in title and tray, quick note, tray, reminders,
  backup and restore, attachments, switching between German and English including the tray
  menu. **Windows and Linux installers not tested on real devices**; the Linux app was only
  launched in Xvfb.
- **macOS:** ad-hoc signing is configured (`signingIdentity "-"`), but not checked on the
  finished `.dmg`. The first launch needs approval under "Privacy & Security".
- **Signing for distribution:** Apple Developer ID + notarization, Windows code signing. Check
  costs and procedures before implementing.
- **Windows:** the text of the SmartScreen warning and how to get past it is only experience,
  not verified.
- **Environments (ARCHITECTURE.md 6.15):** DEV/TEST/PROD identifiers have Rust tests. Verified
  on Linux (16.12.2026): a debug build creates only `~/.local/share/io.weile.desktop.dev`; a
  TEST `.deb` is package `weile-test` with `/usr/bin/weile-test` and identifier
  `io.weile.desktop.test`. **Not verified:** TEST and PROD side by side on macOS and Windows
  (separate folders, both in the tray, both autostart entries), and the Windows installer of
  "Weile Test" next to "Weile".
- **Release workflow** (`release.yml`, docs/RELEASING.md): the version/changelog check has tests
  and the draft step (collecting files, checksums, release text) was run locally with placeholder
  files; the workflow passes `actionlint`. **Not verified:** a real run from a tag (building
  without cache on all three runners, `gh release create --draft` with the files).
- **CI runners:** `macos-26` is hard-coded and must be changed as soon as GitHub retires it
  (`macos-14` was already gone).
- **Package name on Linux:** the `.deb` used to be called `context` and collided with the ConTeXt
  typesetting system. Since the rename (F12) it is named after the product, `weile`; there is no
  Debian package of that name (checked on sources.debian.org, 13.12.2026). The new package has not
  been built yet.
- **Identifier `io.weile.desktop`** (14.12.2026, ARCHITECTURE.md 6.13): whether publisher and
  homepage come through correctly in the `.deb`/Windows installer is unverified. The complete
  rename is verified with unit, component and browser tests, not in the running desktop app
  (so attachments via `weile-file://` were not looked at by hand).
- **License (15.12.2026):** AGPL-3.0-or-later (`LICENSE`, `Cargo.toml`, `package.json`). All
  dependency licenses were checked for compatibility (Rust via `cargo metadata`, npm via
  `package-lock.json`): only permissive licenses and MPL-2.0 (BlockNote, standard text without
  the "Incompatible With Secondary Licenses" notice). The "About Weile" view (UI.md 7e) shows
  copyright and license; it has component tests, a Rust test for the fixed links and was looked
  at in the browser preview. **Not verified:** opening the links in the real app (Rust command
  `open_project_link` via `tauri-plugin-opener`), and the native "About Weile" entry of the macOS
  app menu, which Tauri adds by default and which does not show the license. The view does not
  list the licenses of all bundled third-party software. Still open: the installers do not include the license file (`bundle.licenseFile` is not
  set, because the Windows installer would then show it as a page to accept, untested); contributions
  follow Tolaria's model: no CLA or DCO, contributions are licensed under the AGPL like the rest
  (inbound = outbound, stated in CONTRIBUTING.md). Consequence: code from other contributors
  cannot be offered under a different (e.g. commercial) license without their consent. The name
  and logo are excluded from the license by a note in the README; whether "Weile" is a
  registered trademark is not known here;
  the documentation has no separate license and therefore falls under the AGPL as well.
- **Building from source on macOS** (`scripts/macos-build-from-source.sh`, 16.12.2026; README
  "Building from source on a Mac"): a substitute for the unsigned `.dmg` where downloads must be
  signed but Rust and Node are available. Its logic is tested on Linux with stand-ins for the
  macOS commands (clone, update, tags, refusing local changes and diverged branches, refusing to
  install while Weile keeps running, the schema check). **Not verified on a real Mac:**
  - the path of the built app (`target/release/bundle/macos/Weile.app`) and whether
    `tauri build --bundles app` produces a launchable, ad-hoc signed app on Apple Silicon;
  - whether Weile quits on the Apple Event "quit" (the script never kills it);
  - the library path `~/Library/Application Support/io.weile.desktop` (derived from Tauri, not
    looked at), and whether `sqlite3` is present (without it the schema check is skipped silently);
  - whether a managed Mac's policy (e.g. an allowlist such as Santa) allows the self-built app at
    all; it only avoids Gatekeeper's check of downloads. Whether that is permitted is for the
    machine's administrator to decide.
  - Known gaps: the schema of the source is the number of migrations in `db.rs` (holds while
    `SCHEMA_VERSION = MIGRATIONS.len()`); no script for Linux; the first build needs
    several GB (estimate) and a few minutes.
- **Building from source on Windows** (`scripts/windows-build-from-source.ps1`, 21.12.2026; README
  "Building from source on Windows"): the same for Windows, PowerShell 5.1 and 7, installing via
  the self-built NSIS installer (`--bundles nsis`, then `/S`). Its logic is tested on Linux with
  PowerShell 7 and stand-ins (fresh clone into the default folder, update with an absolute or relative `-Dir`, tags, refusing local changes, diverged branches and
  differing tags, refusing to install while Weile keeps running, the schema check from the file
  header including `location.json`, missing MSVC toolchain or Build Tools, keeping the previous
  installer). **First run on a real Windows machine (21.12.2026, by the maintainer):** fresh
  clone, PROD build, silent install and start worked; the self-built Weile opened the existing
  library. It first failed with rustc 1.92 (`tauri-plugin-dialog`/`-fs` need 1.94); since #58 both
  scripts check this before building. A second run, started while Weile was open, also worked: the
  script waited until Weile was quit, then installed silently over the existing installation of
  the same version. **Still not verified on real Windows:**
  - which PowerShell ran (5.1 or 7) – not noted, so Windows PowerShell 5.1 is still open;
  - the exact install path (`%LOCALAPPDATA%\Weile` expected) and the uninstall entry, and the
    silent install over an older version or going back to one (`Weile-previous-setup.exe`);
  - whether the script's schema check found the library (`%APPDATA%\io.weile.desktop`, derived
    from Tauri): Weile itself opened it, which says nothing about the script's own lookup;
  - whether `aws-lc-sys` builds without CMake/NASM: it built on that machine, but whether CMake or
    NASM were installed there is not known;
  - whether a managed machine's policy (execution policy by GPO, AppLocker, WDAC) allows the script
    and the self-built app.
  - that Tauri's NSIS installer kills a running Weile in silent mode (training knowledge, not
    looked up); the script therefore refuses to install while Weile runs, so this only matters
    if Weile is started in the seconds between the check and the install;
  - going back with `.installers\Weile-previous-setup.exe`: whether the installer allows a
    downgrade in silent mode at all, and that an upgrade or downgrade keeps the library (the
    "delete app data" option is assumed to be off by default in silent mode);
  - Windows on ARM: the Build Tools component `VC.Tools.ARM64` and the installer name with
    `arm64` are derived, not tried;
  - the WebView2 check (registry keys of the Evergreen runtime, training knowledge); it only warns;
  - calling `npm.cmd`/`npx.cmd` instead of the `.ps1` shims under a strict execution policy.
  - Known gaps: Weile cannot be quit from outside, so the user must quit it from the tray (a
    `--quit` argument handled by the single-instance plugin would allow it, but only for versions
    that already have it); an `.msi` installation (per machine, Program Files) is only warned
    about, not removed; the schema check reads `user_version` from the file header and can see an
    outdated value while Weile runs and the last migration is still in the WAL (Weile itself then
    refuses the library at start and leaves it unchanged); the stand-in tests are not in the
    repository (neither are the macOS ones), so they cannot be rerun in CI; started from inside a
    Weile checkout, the script builds that checkout and switches it to `main` (or `-Ref`), which
    surprises developers who run it from their working copy.
- **Size:** the editor chunk is about 1 MB; the Linux artifact (mainly the AppImage) is 119 MiB.

## 4. Quick note (system-wide shortcut)

- **Linux X11 only**, according to the README of `global-hotkey` ("Linux (X11 Only)"). Under
  Wayland, the default of current GNOME/KDE versions (training knowledge, not verified), the
  shortcut does not work, and the app shows a notice. A possible route: the GlobalShortcuts portal
  of `xdg-desktop-portal`. Whether a usable Rust binding exists for it has not been checked.
- **Only verified under X11** (Xvfb + `xdotool`, end to end). On macOS and Windows the app is
  built and tested, but the shortcut has not been triggered by hand.
- **macOS:** ⌘⌥N is probably "New Smart Folder" in Finder (not verified). Change the shortcut if
  needed.
- **Windows:** the focus-stealing prevention may stop the app from coming to the front. It then
  only flashes in the taskbar. Not verified.

## 4a. Background mode, tray, quitting (F1, implemented)

- **Verified on Linux/X11** (Xvfb, openbox, `stalonetray`, `xdotool`, debug build, end to end):
  question on the first close, hiding, quick note with the window hidden, second close without a
  question, second start brings the window back (second process exits), tray menu "New note" and
  "Quit", `Ctrl + Q` right after typing (text is in the database), closing with the setting
  turned off quits, start without the AppIndicator library (keeps running without tray).
  The `.deb` now depends on `libayatana-appindicator3-1`.
- **Tray on Linux only verified via the XEmbed fallback** (`stalonetray`). Not verified with a
  real StatusNotifier host (KDE, GNOME with the AppIndicator extension).
- **GNOME without the AppIndicator extension** (e.g. Fedora Workstation according to Red Hat bug
  1709401, current state not rechecked): no visible tray icon. The only way back is starting
  again; under Wayland the shortcut does not work there either, so keeping running brings nothing
  for the quick note.
- **macOS not operated:** custom ⌘Q menu entry (replaces the default "Quit"), Dock click
  (`RunEvent::Reopen`), menu bar icon. Only built and tested in CI.
- **macOS: quitting via the Dock menu, logging out or shutting down** goes through `terminate:`
  and does not wait for saving. Up to 0.8 s of typing may then be missing (training knowledge and
  tao source code, not tried).
- **Windows not operated:** left click on the tray icon, right-click menu.
- **Windows: logging out or shutting down** ends the process at once, without saving: tao 0.38 answers `WM_ENDSESSION` with
  `std::process::exit(0)` and ignores `WM_QUERYENDSESSION` (`event_loop.rs`; read in the source, not tried). Up to 0.8 s of typing
  may then be missing.
- **If the AppIndicator library is missing on Linux,** the app checks beforehand (the same four
  file names as `libappindicator-sys` 0.10.0) and only logs one line; the panic remains caught as
  a fallback. Verified under Xvfb with and without the package installed.
- **Quitting waits at most 5 s** for saving; if it takes longer (very large documents, hung
  frontend), it asks (ARCHITECTURE.md 6.8). Logging out and shutting down never ask or wait longer than before.
- **Snap/Flatpak:** single instance needs additional D-Bus permissions there (plugin docs). No
  such packages are built at the moment.

## 4b. Access for AI agents (MCP)

- **Verified:** unit and HTTP tests in `crates/weile-mcp` (token, origin, foreign host, tools,
  write lock); real app on Linux/Xvfb (server starts with the app, token is generated, 401
  without token, `initialize` with token); Claude Code 2.1.340 against the example server
  (`claude mcp list` → connected, agent uses `list_notes`/`context_around`, `#privat` stays
  hidden). **Not verified:** turning it on and off via the UI in the real app, "Regenerate"
  (restart on the same port, with up to 1 s of retries), reloading the timeline in the real app,
  macOS and Windows (Linux only).
- **Claude Desktop (22.12.2026):** `weile --mcp-stdio` (ARCHITECTURE.md 6.9). Verified: tests of
  the bridge against the real HTTP server (started before Weile, new token and port, proxy, 10 MB
  attachment, broken connection) and of the program over stdin/stdout; on Linux/Xvfb the real app
  with the bridge as a second process (create and search a note, message after a crash). **Not
  verified:** with Claude Desktop itself on any system; Windows, where the release build is a GUI
  program – the Bundle workflow checks that with `scripts/check-mcp-stdio.sh`, but has not run since;
  the AppImage; App Translocation on macOS. "Add to Claude Desktop" is tested on
  files (order, formatting, permissions, links, broken files), not by clicking it in the real app;
  the Store version's location on Windows comes from user reports. Claude Desktop is said to
  overwrite its file at times (also user reports); the button then appears again. There is no button
  to remove the entry.
- **`attach_file` with content directly:** the tool promises 10 MB, but `rmcp` accepts requests of at
  most 4 MiB (HTTP 413), so about 3 MB of file. Found on 22.12.2026, older than the bridge; through
  the bridge the message misleadingly says that the call may have been carried out.
- **Known reports about Claude Code:** in individual issues the `Authorization` header is not
  sent, or Claude Code falls back to OAuth. This did not happen with 2.1.340.
- **Privacy:** whatever an agent reads leaves the machine (provider of the language model).
  Permanent deletion in Weile does not cover these copies. `#privat` only protects if the tag is
  set; notes accidentally left untagged are visible.
- **People via MCP:** without sharing contact details, an agent still sees name, company,
  department, position and which (non-private) notes mention a person. A person who only appears
  in `#privat` notes is visible as a person, the notes are not. There is no `#privat` for people.
  Note texts themselves contain contact details if you write them in; the sharing setting only
  applies to the person's fields. The people tools have not been tried with real agents (Claude
  Code), only with unit and HTTP tests.
- **"Edited in parallel"** looks like a connection for notes an agent creates in one go, but is
  only simultaneous creation. In the agent run the model classified it that way itself; the tool
  description does not explain it specifically.
- **`list_tasks`, `list_tags`, access log (17.12.2026):** unit tests (phases, due dates incl.
  all-day/overdue, filters, private documents, tag counts, UUID extraction, pruning after 90 days,
  resolving and forgetting purged documents) and HTTP tests (every call logged, failed and refused
  calls too, the documents a search returned). The log view has component tests and was looked at
  in a browser at 1100 and 400 px with sample entries. **Not verified:** with a real agent (Claude
  Code) and in the real app; how large the log gets in daily use (bounded at 2000 entries).
  **Known gaps:** search words stay in the log after the matching note is deleted; the log lists
  what was handed out, not what the agent did with it; no export of the log; the log records
  only calls that reached the server (a wrong token is refused before and not logged).
- **MCP writing (17.12.2026):** `create_topic`, `[[Title]](weile:ID)` links in agent text,
  `update_task`, `append_to_note`, separate permissions (notes/topics, people, changing), the
  registry of open documents and provenance (migration 0010). Verified with core tests (agent
  versions are never merged with the user's, `agent_changed_at`, marks on created documents and
  people), MCP unit tests (phase/due changes, refusal for open, private, unknown and empty
  requests, appending), an HTTP test through all three permissions and the open-document refusal,
  and component tests (switches, the registry: registered before loading and released only after
  the closing save, the „KI“ mark). **Not verified:** with a real agent and in the real app
  (Tauri), in particular that every way of showing a document registers it (main view, second
  pane, note window) and that closing a note window releases it. **Known gaps:**
  - A document stays locked for agents as long as its view is mounted, also while the window is
    hidden in the background. The agent gets a clear refusal and is told to ask the user.
  - Several changes in one `update_task` call (phase and due date) become two versions at the same
    time; harmless, but the history shows two entries.
  - `read_note` does not show a task's phase or due date in its Markdown (only `list_tasks` does),
    and the Markdown import knows no status or due chips: `- [ ] … due tomorrow` stays text.
  - The „KI“ mark stays after the user edits the document; it says "last changed by an agent", not
    "unreviewed".
  - Person history (`personHistory`) does not mark agent-created people per version.
- **Lock:** tools briefly hold the store's `Mutex` on a Tokio thread. With very large databases a
  search could briefly block the UI; not measured.

- **MCP editing, trash, people and files (17.12.2026, unreleased):** `edit_note`,
  `move_to_trash`, `update_person`, `read_attachment`, `attach_file`, four new permissions and the
  shared folder (ARCHITECTURE.md 6.9). Verified with MCP unit tests (block replace/insert/delete
  incl. nested blocks, everything checked before writing, title/kind/anchor, trash and restore;
  person fields, contact details only with their permission, labels kept, open person refused;
  attachments as image, text and PDF resource, hidden behind `#privat`; inline and path uploads,
  refusals for `..`, absolute paths and a symbolic link out of the shared folder), an HTTP test
  (image over the wire, the source document in the access log, all new tools refused without
  permission) and component tests (switches, folder choice, person page registers as open).
  **Not verified:** with a real agent (Claude Code, Copilot) and in the real app; whether clients
  pass a PDF resource or images on to their model (support differs between clients); the folder
  dialog.
  **Known gaps:**
  - Prompt injection: an agent that reads a manipulated page or note can be told to change or
    trash notes. Only the permissions, the history and the „KI“ marks protect against it.
  - Replaced blocks lose formatting that the Markdown cannot express (colours, alignment, bold
    inside the block); untouched blocks keep theirs.
  - Tables (17.12.2026): agents write GFM tables as real table blocks (tested against BlockNote's
    normalized form, not yet in the real app). A table is only replaced as a whole, so replacing
    one loses its column widths, colours and merged cells; reading shows no alignment.
  - Changes of title, anchor time, kind and trash are versions of the document, but document
    versions have no `by_agent` flag: a user change of the title within the merge window right
    after an agent's change merges into it. Block versions are not affected.
  - Reading a 10 MB file as Base64 takes about 13 MB in the tool result; some clients limit the
    size of tool results.
  - No restore from the trash and no permanent deletion for agents (deliberate).

## 4c. Autostart (F9, implemented)

- Default **off**; turn it on in Settings (`Ctrl/⌘ + ,`). The entry lives with the operating
  system (`tauri-plugin-autostart` 2.7.0): Linux `~/.config/autostart/Weile.desktop`, macOS a
  LaunchAgent, Windows the registry (Run key); named after the product name
  (`package_info().name`), not after the executable.
- On autostart the app runs with `--autostart` and stays hidden (window created invisible in
  `tauri.conf.json`, shown in `setup` on a normal start).
- On every start (not in the development build) an existing entry is rewritten so that it points
  to the current executable, e.g. after moving an AppImage. Consequence: if two copies are
  installed (say AppImage and `.deb`), the one started last wins.
- **Verified** on Linux with Xvfb: an outdated entry is rewritten to the current executable with
  `--autostart`; starting with `--autostart` shows no window; a second start brings the hidden
  window to the front. Not verified: the tray icon after a hidden start (Xvfb has no tray area)
  and real login to a desktop session.
- **macOS and Windows not verified.** From experience, not verified: newer macOS versions report
  "Background item added" when a LaunchAgent is created.
- **Uninstalling does not remove the entry** (the plugin has no hook for it, the installers do
  not know the entry). Turn autostart off first, otherwise an entry pointing to a missing
  executable is left behind.
- Since the rename the entry is called "Weile". An autostart entry of the former app "context"
  stays behind and must be removed by hand (turn autostart off first).

## 5. Tests and quality

- Frontend unit tests replace the BlockNote editor with a dummy. The real editor was only
  checked by hand in the browser via Playwright; an automated end-to-end test (browser or real
  app) is missing in CI.
- BlockNote is pre-1.0 (0.57.1). On updates, check ID stability again with the spike in
  `spikes/blocknote-ids/`. Keep avoiding the `@blocknote/xl-*` packages (GPL).
- As of 13.12.2026: 304 frontend tests, 19 browser tests (Playwright) and 142 Rust tests of the
  whole workspace (including `src-tauri`, `clippy` and `fmt` as in CI) green locally on Linux.
- **CI has not run since 9.12.2026:** GitHub did not start the jobs because of a billing problem
  on the account (red runs without test output). Everything since the last green run (7.12.) is
  neither tested nor built on macOS and Windows. CI now builds with `--locked`, so that an
  outdated `Cargo.lock` is noticed instead of being silently amended.
