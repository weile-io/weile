# Changelog

All notable changes to Weile are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, minor versions may
contain breaking changes.

How a release is made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

## [0.2.0] - 2026-12-16

> **Before updating:** this version upgrades the library to database schema 9. Weile 0.1.0 cannot
> open it afterwards (it says so and changes nothing). A backup is made automatically before the
> upgrade, in the library's `backups` folder.

### Added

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
- [`scripts/macos-build-from-source.sh`](https://github.com/weile-io/weile/blob/main/scripts/macos-build-from-source.sh)
  builds, installs and starts Weile from source on a Mac where unsigned downloads may not be
  opened, either from `main` or from a release tag (`--ref v0.2.0`). Not yet tried on a real Mac.

### Changed

- Database schema 9: `tasks.status` (schema 7), `documents.kind` (schema 8) and the agent access
  log (schema 9). Upgrading a 0.1.0 library keeps notes, tasks and history; tested with a library
  created by 0.1.0.
- MCP error messages about times are in English like all other agent output.
- Settings in narrow windows: the agent address and token no longer break character by
  character.
- The `@` menu is grouped into People, Topics and Documents; "Create new person/topic" comes last
  and only when no name matches exactly.
- Ticking a task in the task list removes its phase chip.
- Release downloads contain only the Weile installers, no longer Tauri's AppImage build tools.

### Known limitations

- Installers are still unsigned: macOS asks for approval under *Privacy & Security*, Windows
  SmartScreen warns.
- The board and topics are tested in CI and in a browser, not yet in the installed app on every
  platform; drag and drop in the system web views is unverified. Windows and Linux installers
  have still not been tried on real machines. See
  [OPEN_ITEMS.md](https://github.com/weile-io/weile/blob/main/docs/OPEN_ITEMS.md).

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
