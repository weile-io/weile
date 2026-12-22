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

- **Search:** several words must be in the same block (or in the title) (ARCHITECTURE.md 6.6).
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
  library" and "Open library in default folder", "Delete old folder", MCP after switching, the
  start-up dialogs for an unreachable location and a foreign lock, network shares,
  Windows/Linux. The lock only protects if both machines see the folder; it is not renewed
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
- **The wiring in `src-tauri/src/library.rs` (`open_at` calls `open_library_store`) was not compiled
  in the CI container** (GTK system libraries missing). It must be verified with a local build.
- If `device.json` cannot be read or is broken, a new ID is generated (and written); if writing
  fails, the library stays without a device. Harmless while sync is off; to revisit in stage 3 (a
  lost ID must then not silently become a new device).
- Restoring a backup brings back its lower `sync_seq`, so `seq` values may be reused after a
  restore. Harmless by design: a restore takes the device out of the sync group (spec section 9,
  stage 3). Stage 3 must actually implement that.

## 2k. Sync between devices, stage 2 (merging): not verified

- Implemented on 21.12.2026 (ARCHITECTURE.md 6.21a), not part of a release. Verified with tests in
  `weile-core` only (exchange, deletion, property tests); no network, no UI.
- **`src-tauri/src/lib.rs` was edited and not compiled in the CI container** (`purge`,
  `empty_trash`, `purge_person` now pass `now()`; GTK libraries missing). This deviates from the
  plan's constraint "src-tauri stays unchanged", which the change to the core signatures
  required. Must be verified with a local build.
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
- The purge question's title can be empty on a device that only holds hidden versions; the UI
  needs a placeholder (stage 4).
- The property tests (150 and 60 seeds) take about 58 s serially in debug, close to the 60 s
  target; `WEILE_SYNC_SEEDS` adjusts.
- **Spec 4.10/4.11: done in stage 3a** (union of `event_notes`, `mail_imports` and
  `reminders_sent`, calendar subscriptions row-wise; ARCHITECTURE 6.21b). `event_notes` and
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
- **Conflict rows are per block, not per field (stage 4, conflict UI):** with three concurrent
  heads, picking a version that did not touch a disputed field settles that field for the
  merged winner without asking. Likewise a `deleted` conflict shadows field conflicts among the
  live heads, and resolving it settles them implicitly. Nothing is lost (history keeps all
  versions), but the UI should offer per-field choices or keep a residual conflict row.

## 2l. Sync between devices, stage 3a (network core): not verified

- Implemented on 21.12.2026 (ARCHITECTURE.md 6.21b), not part of a release. Verified with tests in
  `weile-core` and `weile-sync` over `127.0.0.1` only (pairing, TLS, session, resume after a
  break, three devices through a middle one, joining by snapshot, attachments, check and repair).
  No UI, no mDNS, no key chain; real networks, firewalls and real devices are untested.
- **`src-tauri` and the front end were edited**, deviating from "src-tauri stays unchanged" (as in stage 2): `calendar.rs`
  (three calls now pass `now`), `second_backup.rs` (device ID, `paths()` is a 4-tuple),
  `src/api/generated.ts` (`BackupReason` "beforeSync", by hand; check with the bindings test),
  `BackupSettings.tsx` and `src/i18n/en.ts` (label "before sync"); in the final fix round
  `library.rs` (new `config_dir()`) and `backups.rs` (`restore_backup` takes `config_dir` and
  returns the new device ID). Built, linted and tested on Linux on 21.12.2026 (44 tests,
  bindings test included; the container only needed the GTK packages from `ci.yml`). Not yet
  built on Windows and macOS.
- **Removal records are final (decision U4), done in the final fix round:** `origin_device` of a
  `device_removal` record is not authenticated, so a removed (e.g. stolen) device could forge an
  "undo". `sync_removals.removed` is always 1, a record with 0 is rejected, and pairing a removed
  key is refused in both roles; re-pairing needs a **new key** ("re-pair", UI in 3b). Flip side:
  any paired device can remove any other for good (SECURITY.md).
- **Joining checks the "forgotten" mark (I3), done in the final fix round:** before the snapshot
  and before every chunk; a device removed meanwhile gets no snapshot.
- **Root comparison (U5), done in the final fix round:** short check after the first complete
  exchange of a session, then only once the vectors stayed unchanged and synced for 30 s.
- **Restore and join get a new device ID (U6), done in the final fix round:** so `seq` values are
  never reused. A session whose peer knows more of the own ID than the device itself (cloned
  database) pauses and asks to join again. Open for 3b: also create a new key after a restore;
  the old device row stays on the other devices until removed. Backups named with the old device
  ID are pruned since 3b. The new ID is written to `device.json` right
  before the library is replaced; if that fails, nothing is restored or joined (never the new
  library with the old ID). If replacing fails, the old library goes on with its own ID.
- **Device IDs per library (R12), done in 3b:** older copies are recognised on every opening
  (ARCHITECTURE.md 6.21). What remains:
  - The high-water mark lags after a crash. If a library was edited after the last mark (opening,
    switch, exit, daily backup), the app crashed, and an older copy that is still at or past that mark
    is opened next, the copy keeps the ID and both can write under it. The same holds for two equally
    new copies opened in turn with a crash before the mark is written. The session pause ("behind its
    own history") is the safety net; it only helps while the copy has fewer entries than its peers know.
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
    pairing is needed again.
- **Purged attachment reused at about the same time (U7):** if a note with an attachment is
  purged on one device while another device reuses the same attachment in another note, a device
  that already cleaned up can end up with a reference but no metadata or file until the next
  repairing check (manual, or automatic at most every 24 h). No last copy is lost: the device
  with the reference keeps its file. A device does wait when a peer reports entries that have
  not arrived yet (`Ack.vector`); what remains is a reuse after the peer's confirmation, and
  devices that are not paired directly (star). Possible remedy: a targeted metadata request for
  referenced hashes.
- **For 3b (final review):** M4 (hashing received files and `VACUUM INTO` under the store mutex)
  and M9 (sweeping leftovers on `start`, `.part` in backups) are done in 3b; files added by the
  user, an agent or a mail are hashed and written outside the mutex too (`PreparedFile`). M6 (pairing hello sends `library_id` in plaintext; compare
  a salted hash instead), M7 (`Running::status()` / `remove_peer()` take the store mutex on the
  caller's thread; document or add async variants), M8 (`epochs` may get an entry after
  `forget_peer`, `forgotten` grows without bound; harmless).
- **Backups without a device tag** (made before stage 3a, or at start-up before 3b) stay in the
  second backup location for 12 months: they could be from another device of the same library.
- **A failed join leaves the pairing in place** on both sides although the libraries differ
  (sessions are rejected for different library IDs). The UI (3b) must show this and offer to
  remove the device or join again.
- **Removed devices keep trying to connect**; the accepting side does not connect by itself after
  a new pairing. Solve with mDNS in 3b.
- **The "before sync" backup is local only** and cleaned up after 30 days; the join warning must
  say so (3b).
- **`join` swaps the store inside the shared `Mutex`**; other connections to the old library
  (MCP server) must be closed by the app before and opened again after (3b). `join` must respect
  `discard_empty_documents` and the write lock.
- **Device names from peers are only length-limited (64), not cleaned:** strip bidi control
  characters before showing them (3b). Check the locale of the pairing refusal text ("already
  paired, remove first").
- **Clock skew and rejected attempts** are available (`PeerStatus`) but not shown anywhere yet.
- **Settings the spec does not mention** are classified provisionally: `graphLocal`, `graphView`,
  `tasks.*`, `timelineAxisZoom` and `timelineEvents` stay on the device, `calendar.myEmails` and
  `unlinkedHidden` are shared, `derived_version` belongs to the database file. Confirm before
  stage 5 syncs `SHARED_SETTINGS`. `unlinkedHidden` needs care there: it is one map for all notes
  (`src/lib/unlinked.ts`), so syncing it as one value would lose one of two changes made at the
  same time on two devices, even for different notes; it has to be merged per note. The spec's `contextWindow` is the key `contextWindowHours`.
- **Stage 4:** repair stage 3 ("take <device>'s state") for objects that stay in `differing` after
  `check_now`, with UI and diagnostic export.
- **Fix before the protocol ships:** an `Ack` without `vector` is read as an empty vector and
  overwrites a known "peer is ahead" state (`msg.rs`, `#[serde(default)]`). Current builds always
  send it; make the field required or treat a missing one as "not ready".
- **Attachment clean-up can stay pending (no data loss, only disk space):** after the last paired
  device is removed, until the next purge; after a purge that arrives through a repair, until the
  next change or reconnect; and for as long as any referenced file cannot be obtained from a peer.
- `leave_sync` runs last in `restore_backup`; after `migrate` would be
  cleaner. `device::save` does not fsync.
- **Checks run in the background (3b):** check values and `integrity_check` go over a separate read
  connection, so the store mutex is only held to open it. In a large library (5,000 notes with 20
  blocks and 3 versions each, 252 MiB; release build, 4 cores Xeon 2.1 GHz; `sync_bench`) one side
  computes for about 1.1 s, and during five checks nobody waited longer than 0.15 ms for the mutex.
  Still under it: `missing_attachments` after every import (0.07 s there), and reading and importing
  the records when a check really repairs something. Without WAL (some network drives) everything
  runs under the mutex as before.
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
    `SCHEMA_VERSION = MIGRATIONS.len()`); no script for Windows or Linux; the first build needs
    several GB (estimate) and a few minutes.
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
- **Windows not operated:** left click on the tray icon, right-click menu. Whether logging out or
  shutting down is delayed by the intercepted close has not been checked.
- **If the AppIndicator library is missing on Linux,** the app checks beforehand (the same four
  file names as `libappindicator-sys` 0.10.0) and only logs one line; the panic remains caught as
  a fallback. Verified under Xvfb with and without the package installed.
- **Quitting waits at most 3 s** for saving; if it takes longer (very large documents, hung
  frontend), it quits anyway.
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
- **Claude Desktop:** custom connectors there are (training knowledge, not verified) connected
  from the provider's servers and cannot reach `127.0.0.1`. Locally it would work via the config
  file with a stdio bridge such as `mcp-remote`. Not tried.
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
