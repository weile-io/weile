# Changelog

All notable changes to Weile are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, minor versions may
contain breaking changes.

How a release is made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

> **Before updating:** this version upgrades the library to database schema 21 (mail inbox, faster
> search index, searchable topic titles, sync preparation, merging, the network core, shared settings, canvas and saved links). Weile
> 0.2.0 cannot open it afterwards. Devices that sync pause until all of them have this version; nothing is lost.
> A backup is made automatically before the upgrade.

### Added

- **Saved links:** paste a web address into the new "Links" tab or an empty line of a note, and Weile saves it with the title and
  description of the page. Both can be changed, and links can have tags to filter by. The page is fetched only at that moment or with "Fetch
  again", never by sync or agents, and never from your own network. Links are covered by search, history, trash, export and sync.
- **Canvas:** arrange cards with text and existing notes freely and connect them with arrows. Created with "▾" next to
  "+ New" or "New canvas" in the palette; it stands in the timeline with its point in time like a note, and is
  covered by search, backlinks, history, trash, export and sync. Drag or scroll to move about, `Ctrl/⌘` + scroll to zoom.
- **Claude Desktop** can use the notes: "Add to Claude Desktop" in Settings → AI agents adds
  Weile to its configuration file (other entries stay, the previous file is kept as a copy); the
  block to add by hand is there too. Claude Desktop then starts Weile as a bridge (`--mcp-stdio`, no window) to the running app;
  nothing else has to be installed, and the same permissions and access log apply. A new token or
  port needs no change in Claude Desktop.
- **Second backup location** (Settings → Data → Backups, desktop): a verified copy of every
  backup, with attachments, in a second folder – typically a cloud folder (iCloud Drive, Dropbox,
  OneDrive, Nextcloud …) or another disk – so a failed disk no longer takes the backups with it.
  Copies happen after every backup, at startup and hourly; old copies are cleaned up by the same
  rule as local backups, but only this library's (each library now has a fixed ID, so several
  libraries can share one folder). If the folder is unreachable, or no copy is newer than 3 days,
  Weile warns. New in "Library location": **"Create library from backup …"** rebuilds a library
  from a backup file, for example on a new computer.
- **Mail inbox** (Settings → Mail inbox, desktop, off by default): send notes from your phone by
  mail. Weile fetches a mailbox of your own by IMAP over TLS (at startup, every 5 minutes and with
  "Fetch now") and makes every mail from an allowed sender a note: the subject becomes the title,
  the text the content (with `#tags` and `- [ ]` tasks), attachments such as photos and voice
  memos come along, and the note sits at the time the mail was sent. It ends with "By mail from …"
  and `#mail`. Afterwards the mail is moved to `Weile-Imported` on the server, mails from other
  senders to `Weile-Rejected`; nothing is deleted. Mails whose sender check (DMARC) failed at the
  mail server are not imported. The password is kept in the system keychain, not in the library.
  Only username and password (no OAuth): Gmail, iCloud and Outlook need an app password.

- **New task without a note first:** a "New task" dialog, opened from "+ Task" in the task view,
  `Ctrl/⌘ + Shift + N`, the palette (command or `Task: …`), the tray, or a system-wide shortcut
  (default `Ctrl/⌘ + Alt + Shift + N`, configurable). The task goes into a small note at that
  moment or at the end of a chosen note or topic, also one that is open in an editor: the task appears
  there live, and nothing typed in the meantime is lost. A due date at
  the end of the text („… morgen 10 Uhr“, „… by Fri“) is recognised and can be dismissed; `#tags`
  work.

- **Zoom levels for the time axis** in the timeline: Week · Month · Year · All (remembered,
  default Month). The axis shows a window of that length that follows the part of the list you
  are looking at; the list itself is not filtered. From about two months on, the axis shows one
  bar per week instead of a dot per note, so density stays readable after a year of notes.
  "All" is the previous behaviour.
- [`scripts/windows-build-from-source.ps1`](https://github.com/weile-io/weile/blob/main/scripts/windows-build-from-source.ps1),
  the Windows counterpart of the macOS script: builds Weile from source (`main` or `-Ref v0.2.0`),
  installs it per user with the self-built installer and starts it, for machines where the
  unsigned installer may not be run. Ran on a real Windows machine, also a second time over the
  existing installation.
- Both build-from-source scripts (macOS, Windows) check before building whether the installed Rust
  is new enough for the chosen source (the `rust-version` of the dependencies, via `cargo metadata`)
  and say `rustup update stable` instead of failing in the middle of the build.

- **Sync between your own computers** ("…" → "Sync"), off until you turn it on; before that nothing listens on the network. It
  is new and not tested on real Windows and macOS computers yet, so make a backup on both first. Two computers on the same network find each other,
  pair with a six-digit code, and then keep one library in step, directly and encrypted, without a server. The computer
  that joins takes over the other one's library; its own is backed up first ("before sync"). There
  is a view "Sync" with the state, a full check with repair, pause, remove and leave, and an icon in
  the header. If the versions differ, sync waits and says which device needs the update. The same note can be open and edited on both: what changes there appears in the open note
  after a short pause in typing, without moving the cursor. If the same place was changed on two devices,
  Weile shows both versions and lets you choose. If a note or person was deleted for good on one device
  and edited on another, Weile asks
  whether to keep or delete it. A file that is missing here says so in the note and appears as soon as
  it has arrived, and a note that comes back from the trash is announced. The lists of tasks and the trash follow
  the other device too. Every device reminds you of due tasks itself; what you tick off or move on one before the other
  reminds you stays silent there. Some settings are the same on all devices: the time window of the sidebar, the
  time for all-day tasks, your own email addresses and hidden name suggestions. If you turn on the mail inbox while another
  device already fetches, Weile asks whether this one should take over, and the other one says that it stopped; server and
  password never leave the device. Update both devices before editing the same note on both, and do not pair a device anew while
  their versions differ. Checklist: docs/SYNC_TESTING.md.
- **Several notes for one calendar event:** each of them now says so and links to the others.
- **Preparation for sync:** versions are now unique across devices (device ID, clock, change
  log); no visible change. The library is upgraded to database schema 16.
- **Preparation for sync, merging:** versions can be merged between devices (tested with files, no
  network yet); permanently deleting a note or person now leaves a tombstone (only IDs, no content)
  so a later sync can tell a deletion from a missing copy. No visible change. The library is
  upgraded to database schema 17.
- **Preparation for sync, network core:** the new crate `weile-sync` lets two or three devices
  pair with a six-digit code, connect over an encrypted connection (TLS 1.3, pinned keys), join by
  snapshot, transfer attachments and check each other with repair (tested over `127.0.0.1` only).
  Calendar subscriptions, event notes, mail imports and attachment records now
  take part in the sync log. Nothing listens until sync is turned on. The
  library is upgraded to database schema 18.

### Changed

- **Back to the timeline keeps your place.** Leaving a note with Back, Close or `Esc` returns to the same
  entry in the list and to the same search, instead of the top of the full list. The "Timeline" tab
  starts at the top. Links, Topics and People keep their search, filter and place in the same way when you go back.
- **Search finds words spread over a note.** Several words no longer have to be in the same
  paragraph: they can be anywhere in the text or the title. This also applies to AI agents. The
  library format stays the same.
- The command for Claude Code in Settings now registers Weile for all folders (`--scope user`), not
  just the one it is run in.

- **Quieter, more business-like design:** cool neutral greys instead of warm ones, a more muted
  blue as the only accent colour, fine lines and flat shadows instead of coloured areas. The active
  tab, selected menu items and segmented controls are grey instead of blue; tags, due dates and
  status chips are squarer and toned down; buttons, fields and section headings are more compact.
  Light and dark mode; all text colours meet WCAG AA contrast.

### Fixed

- **Weile says why it cannot start.** If the library could not be opened (made by a newer version, folder not reachable, open on another
  computer), Weile ended without a word on Linux instead of showing the message or question. Not tried on Windows
  and macOS. The library itself was not changed.
- **Quitting no longer loses text in note windows.** Weile saved only the main window before it quit; text typed
  in a separate note window within the last second was gone. Now every window saves first (for 5 seconds at most).
  `Ctrl/⌘ + Q` works in note windows too. While they save, the windows take no input, so nothing typed then is lost, and
  a task that is just being created is still finished.
- **Weile asks before text is lost.** If something could not be saved, or a window does not respond, quitting and closing a note
  window now ask first, naming the note, with "Copy text", "Quit anyway" and "Cancel". Text in the open dialog "New task" and a
  half-typed birthday or due date count too. Until now such text was gone without a question. Also: quitting right after a start in
  the background no longer takes 5 seconds, and with thousands of notes it no longer redraws the whole list first.
- **No torn backups in the list.** If Weile was killed or the power failed while a backup was being written, a damaged file stayed in
  the list and could not be restored. A backup now appears only when it is complete and checked, also in the second backup location.
- **The same note in two windows:** after "Open in new window", Back or Forward could show the note in the main window
  too, and typing in one window then replaced text from the other without a word. Now the main window no longer
  shows a note that has its own window, however it got there, and what one window saves appears in the others at once. Should both write in the same line at the same moment, a
  message says that a text was replaced and where to find it.
- **Notes, topics and people created from a note window** appeared in the lists of the main window only later. Now they do at once.
- **A new note with nothing but an embedded picture, video or file** (a web address instead of an uploaded file) and no
  title counted as empty: Weile threw it away when it was closed or at the next start.
- **Weile could refuse to quit** if some text was not saved and the terminal it was started from had been closed.
- **A note could no longer be opened after syncing** (only builds with sync), and the whole window stayed empty. It
  happened when a line became a table, a picture, a divider or code on one device while text or a tag was added to it on
  the other. Weile now shows one version and offers the other as a whole. The update repairs most
  blocks of this kind that a library already contains. A block that still cannot be shown appears as a paragraph with its text, also in the
  export, and if a note cannot be shown at all, a message says so and the rest of the app keeps working.
- **Names in links and mentions follow at once** when a note or person is renamed, moved to the trash or restored on
  another device or by an AI agent; before, an open note kept the old name.
- **Text with a colon stays text.** Typing "12:30" or "Thema:Haus" and pressing Enter turned it into an emoji. The emoji
  picker now opens only after a space or at the start of a line.
- **A note whose last input cannot be saved is no longer moved to the trash,** because that input brought it back. A
  message says so.

- **Large libraries are fast again.** Lists of documents (timeline, search, command palette, the
  tools for AI agents) read the open tasks of every listed document in a way that went through all
  open tasks of the whole library each time. With 20 000 notes and 15 000 open tasks a search or
  the full timeline took minutes; now it takes about 0.1–1.5 seconds. Weile also keeps statistics
  for the database's query planner up to date (at startup and every hour).

- **Saving stays fast while a new library grows.** The statistics that the first start of a new
  library records said that a table of the search index had 2 rows. The hourly refresh did not
  correct them (it only looked at tables with indexes), so until Weile was restarted, the search
  index scanned that whole table whenever it tidied up, which happens every few saves. With 4 000
  notes that cost about 20 instead of 3 ms per note, with 20 000 over 100 ms. Weile now refreshes
  the statistics of every table, also after many changes in one session (an import, an agent).

- **Faster lists for AI agents.** `list_tags`, `list_notes` and `list_tasks` with `phase: done`
  now count, filter and limit in the database instead of loading every document first: with
  20 000 notes about 3–30 ms instead of 100–200 ms. The tag list in the app uses the same query.

- **Saving no longer slows down as the library grows.** Every saved paragraph had to go through
  the whole search index to remove its old text: with 20 000 notes about 50 ms per change while
  typing, and seconds to rename a note that others link to. The search text now has its own table
  with an index (schema 13); saving a change takes about 1 ms, renaming about 15 ms. The first
  start after the update converts the index once (about 2 seconds for 20 000 notes).

- **Permanently deleted notes and people leave no words behind in the library file.** Deleting
  permanently (trash, "Empty trash", deleting a person) removed the text, but the words stayed
  readable inside the file's search index until it happened to be reorganised. The search index
  is now compacted before the file is cleaned up.

- **New topics can be found by their name.** A topic created with a name ("+ New topic", or by an
  AI agent) was only found by the words in its text, not by its title, until it was renamed. The
  update adds the titles of existing topics to the search index.

- **"Edited in parallel" and search stay fast in large libraries.** "Edited in parallel" (sidebar
  and the agents' `context_around`) went through every saved version in the library (20 000
  notes: about 0.6 s); it now takes a few milliseconds. Search sorted and prepared excerpts for
  every hit before keeping the first ones; it now does that only for the hits it shows (a search
  for a very common word in 20 000 notes: 0.3 s instead of 1.5 s).

- **AI agents get answers about 40 ms sooner per call:** the agent server now sends replies
  without waiting for the network acknowledgement of the previous packet.

- **Checked tasks could come back unchecked:** checking off a task (or changing its phase or due
  date, or "Archive all") in the task list or on the board while its note was open in another
  window was overwritten by that window's editor on its next save. The open editor now takes the
  change over live; text typed into the same task meanwhile is kept.

- **Typing in notes no longer stutters.** Database commands (saving, loading, context) ran on the
  app's main thread and held up keyboard input while they worked; they now run in the background,
  still one after another in the order they were made. After a save while typing, the context
  sidebar and tags refresh after a short pause instead of right away, and not at all when the save
  changed nothing.

## [0.2.0] - 2026-12-17

> **Before updating:** this version upgrades the library to database schema 11. Weile 0.1.0 cannot
> open it afterwards (it says so and changes nothing). A backup is made automatically before the
> upgrade, in the library's `backups` folder.

### Added

- **AI agents can edit and exchange files** (MCP), each behind its own permission in Settings, all
  off by default:
  - `edit_note`: replace, insert or delete single paragraphs, list items or tasks, and change
    title, point in time and note/topic. `read_note` shows block IDs on request.
  - `move_to_trash` (never a permanent delete) and `update_person`.
  - `read_attachment`: images, PDFs and text files up to 10 MB.
  - `attach_file`: small files directly, larger ones only from a folder you share with agents.
  - Everything an agent changes is a separate version in the history and marked “AI”; open
    documents and, new, open people pages are never changed by agents.
  - Agents can write tables: a Markdown table becomes a real table in the note.

- **Graph.** A new "Graph" tab shows notes, topics, tags and people as points and their links,
  tags and mentions as lines. Filters for topics, tags, people and unconnected notes, a search
  that highlights and lists hits, and an optional time axis that orders notes by their point in
  time. The sidebar of a note or topic can show its local graph (one or two steps; collapsed
  until you open it) with a button to open it in the full graph.

- **Unlinked mentions.** When a person's name is in a note as plain text, the sidebar suggests
  linking it: "Link" turns it into a mention, "Hide" stops the suggestion for that note. The
  person page lists notes that contain the name without mentioning the person.

- **Calendar subscriptions.** Add a calendar by its ICS address (Google, Outlook, Apple,
  Nextcloud; `webcal://` works) in Settings. Weile fetches it at start and every 30 minutes and
  shows the events faintly in the timeline and in a note's sidebar. Clicking an event creates a
  note with its title, time, location and attendees: known people are mentioned, unknown ones
  can be created as people. Weile never writes to the calendar. Upgrades the library to schema 11.

- **Sorting tasks.** The task view can sort by due date (as before), newest or oldest document
  first, or by phase (In progress, Waiting, Open). The choice is remembered and also orders the
  board columns.

- **Your own email addresses** (Settings → Calendar, as many as you like, or "That's me" in the
  event dialog): you are no longer offered as an attendee of your own events.

- **Kanban board for tasks.** The task view switches between List and Board (remembered). Tasks
  have five phases: Open, In progress, Waiting, Done and Archived. Drag cards between columns or
  use their menu; archive done tasks by hand and restore them from the archive.
- Phase chip in the document („In Arbeit“ / "In progress", „Wartet“ / "Waiting", „Archiviert“ /
  "Archived") via the slash menu; clicking it changes the phase. Changes are kept in the history.
- **Topics** („Themen“): pages without a point in time for things that hold in general, such as a
  project, a club or a recurring event. They have their own tab, stay out of the timeline, and are
  linked from notes with `@`; a topic's sidebar lists the notes that mention it, by time. Tasks in
  topics work as usual. A note converts into a topic and back via the "…" menu.
- MCP tool `list_topics`; `read_note` and `context_around` say when a document is a topic.
- MCP tools `list_tasks` (phase, due date and overdue tasks; filter by phase, due date or text) and
  `list_tags`.
- **Access log for AI agents** in Settings: every tool call with time, arguments and the documents
  and people the agent received (references only, kept for 90 days); entries open the document or
  person, and the log can be cleared.
- MCP tool `create_topic` (refuses a title that already exists), and `[[Title]](weile:ID)` in text
  from an agent becomes a link to that note or topic.
- MCP tools that change existing documents, behind their own permission (off by default):
  `update_task` sets a task's phase and/or due date (`list_tasks` now gives each task's ID), and
  `append_to_note` adds Markdown at the end of a note or topic. A document that is open in Weile
  (main window, second pane or its own window) is never changed; the agent is told to ask the user
  to close it.
- Whatever an agent creates or changes is marked “KI” (“AI”) on the document or person; in a
  block's history, versions written by an agent are marked too and are never merged with the
  user's own edits, so they can be undone separately.
- [`scripts/macos-build-from-source.sh`](https://github.com/weile-io/weile/blob/main/scripts/macos-build-from-source.sh)
  builds, installs and starts Weile from source on a Mac where unsigned downloads may not be
  opened, either from `main` or from a release tag (`--ref v0.2.0`). Not yet tried on a real Mac.

### Changed

- **Calmer task list.** Sections and documents show how many tasks they hold and can be
  collapsed (remembered); documents are slim rows in one card instead of a card each; the empty
  "Due …" button only appears when you point at a task or reach it with the keyboard.

- Database schema 11: `tasks.status` (schema 7), `documents.kind` (schema 8), the agent access
  log (schema 9), where agents wrote (schema 10) and calendar subscriptions (schema 11). Upgrading
  a 0.1.0 library keeps notes, tasks and history (tested with a library created by 0.1.0 up to
  schema 9; schemas 10 and 11 through the migration tests). Search texts are rebuilt once on
  first start.
- MCP error messages about times are in English like all other agent output.
- Permissions for AI agents are split: creating notes and topics, creating people, and changing
  existing documents are allowed separately. Creating people keeps the earlier setting ("create
  notes and people") until it is changed.
- Settings in narrow windows: the agent address and token no longer break character by
  character.
- The `@` menu is grouped into People, Topics and Documents; "Create new person/topic" comes last
  and only when no name matches exactly.
- Ticking a task in the task list removes its phase chip.
- Release downloads contain only the Weile installers, no longer Tauri's AppImage build tools.

### Fixed

- Links to notes or topics inserted with `@` were missing from task texts, from the heading of
  notes without a title (which shows the start of the text) and from search. They now appear
  as `@Title` and follow renames; the library is re-indexed once on first start. Links to notes
  without a title show their time (`@2026-12-16 19:40`).
- Collapsed documents in the task list that no longer have tasks are forgotten.

### Known limitations

- Installers are still unsigned: macOS asks for approval under *Privacy & Security*, Windows
  SmartScreen warns.
- The board and topics are tested in CI and in a browser, not yet in the installed app on every
  platform; drag and drop in the system web views is unverified. Windows and Linux installers
  have still not been tried on real machines. See
  [OPEN_ITEMS.md](https://github.com/weile-io/weile/blob/main/docs/OPEN_ITEMS.md).
- Calendar subscriptions are tested with a public holiday calendar, not yet with private
  Google, Outlook, iCloud or Nextcloud calendars; the subscription address is stored
  unencrypted in the library.

## [0.1.0] - 2026-12-16

First public preview. Installers are not signed yet.

### Added

- **Timeline** grouped by day with a time axis drawn to scale. Every document hangs on an anchor
  time, which you change by typing in English or German ("yesterday 3pm", „gestern 15 Uhr“).
- **Editor** (BlockNote) with autosave, optional title, links between documents (`@`) and tags
  (`#`).
- **Temporal context** in a sidebar: documents close in time, edited in parallel, and backlinks.
- **History** for every document (slider across all saved states, restore) and for every block
  (word diff, restore a single version), including removed blocks.
- **Search** with highlighted hits, a command palette (`Ctrl/⌘ + K`) with "Go to date", and two
  documents side by side.
- **Tasks** from checklist items, with due dates, a task view, and reminders as system
  notifications.
- **People** with contact details, company, department and history; mentions in notes; vCard
  import and export.
- **Attachments:** drop or paste images, PDFs, audio/video and other files; files dropped onto the
  timeline become a note at their capture time.
- **Library** in a folder of your choice, with a lock against use on two computers at once,
  automatic verified backups and restore.
- **Export** to JSON (lossless, with history), Markdown with YAML front matter, attachments and
  vCard.
- **Background mode** with a tray icon, a system-wide quick-note shortcut, and optional autostart.
- **Access for AI agents** via MCP (off by default): search, read, temporal context, people and,
  if allowed, creating notes and people. Notes tagged `#privat` or `#private` stay hidden.
- **English and German UI**, following the system language, switchable in Settings.
- **Separate environments** DEV, TEST and PROD, so development and test builds never touch the
  installed app's data.
- "About Weile" with version, copyright and the AGPL-3.0-or-later license.

### Known limitations

- Installers are unsigned: macOS asks for approval under *Privacy & Security*, Windows
  SmartScreen warns.
- Tested on a real device on **macOS** only; the Windows and Linux installers are built and
  their tests pass in CI, but they have not been tried on real machines yet. See
  [OPEN_ITEMS.md](https://github.com/weile-io/weile/blob/main/docs/OPEN_ITEMS.md) for what is missing or unverified.
