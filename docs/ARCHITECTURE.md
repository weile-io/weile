# Weile – architecture & data model (draft v0.3)

> Status: started as the design draft before any code was written; it has since been kept up to
> date with the implementation. Sections marked "implemented" describe what was built and where it
> deviates from the plan. Remaining risks are under [Risks](#8-risks), missing and unverified
> things in [OPEN_ITEMS.md](OPEN_ITEMS.md).
>
> The app's UI is available in English and German (section 6.14, F24). UI labels are given in
> English here, with the German original in parentheses where it helps.

## 1. Goal

A local desktop app for notes/documents where the **point in time** is the primary reference.

- Create a new document with **one click** (anchor time = now).
- Editing in a **block-based editor** ([BlockNote](https://www.blocknotejs.org/)).
- **Temporal context comes first:** timeline as the home view; in a document, a sidebar with what
  happened around it in time.
- **In addition,** explicit connections: links between documents and backlinks.
- **Full history per block:** for any point in time, it can be reconstructed what a document
  looked like.

Non-goals for v1: multiple users, server, mobile.
(The mail inbox, 6.20, is not sync: it only brings text and files from a phone into the
library, one way, through a mailbox the user already has.)

## 2. Decisions made

| Topic          | Decision                                                                       |
|----------------|--------------------------------------------------------------------------------|
| Platform       | Desktop app, **Tauri v2**                                                      |
| Backend        | **Rust** (Tauri core)                                                          |
| Storage        | **SQLite** (one file in the app data directory), FTS5 for full-text search. Selectable library folder with backups and attachments (6.11) |
| Frontend       | **React + TypeScript + Vite**                                                  |
| Editor         | **BlockNote** (`@blocknote/core`, `@blocknote/react`, `@blocknote/mantine`; MPL-2.0) – **no `@blocknote/xl-*` packages** (GPL-3.0/commercial) |
| Time model     | Anchor time per document (default "now", editable) **+** block history         |
| Main view      | Timeline + temporal context sidebar; links/backlinks as a complement           |

The reference for the stack is [Tolaria](https://github.com/refactoringhq/tolaria) (Tauri v2,
React, TypeScript). **Deliberate deviations** from Tolaria:

- Tolaria stores Markdown files (file system = source of truth) with a JSON cache. We store in
  **SQLite**, because temporal queries and block history are the core, and BlockNote recommends
  JSON as the only lossless format (according to its docs the Markdown export is "lossy").
- Editor as in Tolaria: BlockNote (Blok was evaluated and rejected because of low adoption, see
  [section 11](#11-editor-decision-blocknote-instead-of-blok)).
- Tolaria is AGPL-3.0 – **we do not take any code**, only ideas about the stack.

## 3. System overview

```
┌──────────────────────────── Tauri window (WebView) ─────────────────────────────┐
│ React app                                                                       │
│  ├─ TimelineView        (home view, documents by anchor time)                   │
│  ├─ DocumentView                                                                │
│  │   ├─ AnchorTimePicker                                                        │
│  │   ├─ EditorAdapter ── BlockNote (useCreateBlockNote, onChange)               │
│  │   └─ ContextSidebar  (close in time · edited at the same time · backlinks)   │
│  ├─ HistoryView         (document at time X, time slider)                       │
│  └─ api/  typed wrappers around Tauri invoke()                                  │
└───────────────────────────────┬─────────────────────────────────────────────────┘
                                │ invoke (JSON, serde)
┌───────────────────────────────▼─────────────────────────────────────────────────┐
│ Rust (src-tauri)                                                                │
│  commands/   thin Tauri commands, validation + delegation only                  │
│  service/    documents, save (diff), history (reconstruction), context, links   │
│  model/      Document, Block (serde types for BlockNote's JSON)                  │
│  db/         connection, migrations, repositories (SQL)                         │
└───────────────────────────────┬─────────────────────────────────────────────────┘
                                │
                       SQLite (WAL) – weile.db
```

**Principle:** the logic (diff, versioning, context queries) lives **in Rust**, not in the
frontend. On save, the frontend sends the complete editor state; Rust decides what has changed.
That keeps the history consistent regardless of which editor events occur, and it is testable
without a UI.

## 4. Time model

- **Storage:** all points in time as `INTEGER` = Unix milliseconds **UTC**.
- **Display time zone:** the IANA time zone is stored alongside the anchor time (`anchor_tz`,
  e.g. `Europe/Berlin`), so that "meeting at 14:00" is still shown correctly after travelling.
- **Three kinds of time, clearly separated:**
  1. `anchor_at` – the document's business point of reference (editable, default = creation
     time).
  2. `created_at` / `updated_at` – technical times (not editable).
  3. `valid_from` in the version tables – from when a state applied (history).
- Changes to the anchor time and the title are versioned too (`document_versions`), so that
  "when was the meeting rescheduled?" remains answerable.

## 5. Data model (SQLite)

IDs are **UUIDv7** as `TEXT` (sortable by time, globally unique). Block IDs come from BlockNote
and are only reliably unique within one document → blocks are addressed by
`(document_id, block_id)`.

```sql
-- Current state ---------------------------------------------------------------

CREATE TABLE documents (
  id          TEXT PRIMARY KEY,           -- UUIDv7
  title       TEXT NOT NULL DEFAULT '',
  anchor_at   INTEGER NOT NULL,           -- ms UTC
  anchor_tz   TEXT NOT NULL,              -- IANA zone
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL,
  deleted_at  INTEGER                     -- soft delete (history is kept)
);
CREATE INDEX idx_documents_anchor ON documents(anchor_at) WHERE deleted_at IS NULL;

CREATE TABLE blocks (
  document_id TEXT NOT NULL REFERENCES documents(id),
  block_id    TEXT NOT NULL,              -- ID from BlockNote
  type        TEXT NOT NULL,              -- 'paragraph', 'header', 'list', ...
  props       TEXT NOT NULL,              -- JSON (BlockNote block.props)
  content     TEXT,                       -- JSON (inline content / TableContent; NULL e.g. for images)
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id)
);

-- Structure (order + nesting) of a document as one JSON object:
-- tree of IDs only: [{ "id": "...", "children": [ ... ] }, ...] in document order.
CREATE TABLE document_structure (
  document_id TEXT PRIMARY KEY REFERENCES documents(id),
  structure   TEXT NOT NULL,              -- JSON
  updated_at  INTEGER NOT NULL
);

-- History ---------------------------------------------------------------------

CREATE TABLE block_versions (
  version_id  INTEGER PRIMARY KEY,        -- monotonic
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  op          TEXT NOT NULL CHECK (op IN ('create','update','delete')),
  type        TEXT,                       -- complete state (snapshot), not a delta
  props       TEXT,
  content     TEXT,
  valid_from  INTEGER NOT NULL,           -- ms UTC
  last_edit   INTEGER NOT NULL            -- for coalescing
);
CREATE INDEX idx_bv_block ON block_versions(document_id, block_id, valid_from);
CREATE INDEX idx_bv_time  ON block_versions(valid_from);
-- Duration of a version (migration 0014): its maximum bounds the "edited in parallel" query,
-- so that idx_bv_time can be used despite versions of any length.
CREATE INDEX idx_bv_span ON block_versions((last_edit - valid_from));

CREATE TABLE structure_versions (
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  structure   TEXT NOT NULL,              -- JSON like document_structure.structure
  valid_from  INTEGER NOT NULL,
  last_edit   INTEGER NOT NULL
);
CREATE INDEX idx_sv_doc ON structure_versions(document_id, valid_from);

CREATE TABLE document_versions (           -- title / anchor time / deletion
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  title       TEXT NOT NULL,
  anchor_at   INTEGER NOT NULL,
  anchor_tz   TEXT NOT NULL,
  deleted_at  INTEGER,
  valid_from  INTEGER NOT NULL
);

CREATE TABLE settings (                    -- simple key/value settings
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL                       -- JSON
);

-- Derived data (recalculated from `blocks` on every save) ----------------------

CREATE TABLE links (
  source_document_id TEXT NOT NULL,
  source_block_id    TEXT NOT NULL,
  target_document_id TEXT NOT NULL,
  PRIMARY KEY (source_document_id, source_block_id, target_document_id)
);
CREATE INDEX idx_links_target ON links(target_document_id);

CREATE TABLE tags (                       -- derived from `tag` inline elements
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  tag         TEXT NOT NULL,                -- normalised: lower case, without '#'
  PRIMARY KEY (document_id, block_id, tag)
);
CREATE INDEX idx_tags_tag ON tags(tag);

CREATE TABLE tasks (                      -- derived from `checkListItem` blocks (migration 0002)
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  checked     INTEGER NOT NULL,             -- props.checked
  text        TEXT NOT NULL,                -- plain text of the block without children
  checked_at  INTEGER,                      -- since when checked; NULL if open
  due_at      INTEGER,                      -- due date (migration 0003); all-day: start of day
  due_all_day INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (document_id, block_id)
);
CREATE TABLE reminders_sent (              -- reminders sent (migration 0004), not derived
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  due_at      INTEGER NOT NULL,
  sent_at     INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id, due_at)
);
CREATE INDEX idx_tasks_checked ON tasks(checked, checked_at);

-- Search text per block ('' = title); blocks_fts is its full-text index (external content,
-- kept in step by triggers). Written and deleted only via search_text (migration 0013: before,
-- blocks_fts held the text itself, and deleting by document_id/block_id scanned the whole table).
CREATE TABLE search_text (
  id          INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  text        TEXT NOT NULL
);
CREATE INDEX idx_search_text_block ON search_text(document_id, block_id);
CREATE VIRTUAL TABLE blocks_fts USING fts5(
  document_id UNINDEXED, block_id UNINDEXED, text,
  content = 'search_text', content_rowid = 'id',
  tokenize = 'unicode61 remove_diacritics 2'
);
```

Sync groundwork (migration 0016, schema 16; details in 6.21): `block_versions`,
`structure_versions`, `document_versions` and `person_versions` each have the extra columns
`uid TEXT UNIQUE`, `origin_device TEXT` (`''` = not assigned to a device), `hlc INTEGER`
(`(wall_ms << 16) | counter`), `rev INTEGER` and `bases TEXT` (JSON `[["<uid>", <rev>], …]`).
Two new tables: `sync_changes(origin_device, seq, kind, uid UNIQUE, rev, hlc)` is the change log,
`sync_seq(origin_device PRIMARY KEY, last_seq)` the high-water mark per device.

Sync merge (migration 0017, schema 17; details in 6.21): `sync_changes.kind` additionally allows
`deletion` (the table was rebuilt, content unchanged); `document_versions` and `person_versions`
get `known TEXT` (version vector at the time of a trash version, otherwise NULL). New tables:
`sync_deletions(uid PRIMARY KEY, target_kind, target_id, parent_uid, decision, known,
origin_device, hlc, at)` holds tombstones (`parent_uid` NULL) and answers to deletion questions
(`decision` `purge`/`keep`); `sync_held(document_id)` the empty new notes that are held back;
`sync_conflicts(object_kind, object_id, target, kind, winner_uid, other_uids)` the derived
conflicts (not transferred, every device computes them from the same versions).

Sync network core (migration 0018, schema 18; details in 6.21b): `sync_changes.kind` additionally
allows `calendar`, `event_note`, `mail_import`, `reminder`, `attachment` and `device_removal`.
`reminders_sent`, `mail_imports` and `attachments` get `uid`, `origin_device`, `hlc` (immutable
records, all of them in `sync_set_records(uid, kind, key, record, origin_device, hlc)`);
`calendars` gets `deleted_at`, `origin_device`, `hlc`, `rev`; `event_notes` is rebuilt with
`row_uid` (primary key), `origin_device`, `hlc` and no foreign key; `mail_imports.document_id`
loses its foreign key. New tables: `sync_peers` (paired devices: `device_id`, `name`,
`fingerprint` UNIQUE, `address`, `acked`, `last_seen`, `last_sync`, `last_error`, `app_version`,
`schema_version`, `paired_at`, `last_check`), `sync_unservable` (wants nobody can fulfil, with a
fingerprint of the versions) and `sync_removals` (removal records per key fingerprint). The three
peer tables are not transferred; the snapshot for joining empties them.

Shared settings (migration 0019, schema 19; details in 6.21i): `sync_changes.kind` additionally allows `setting`. New table
`sync_settings(key PRIMARY KEY, value, origin_device, hlc, rev)`; `value` is JSON, `null` means removed. Existing values move
there from `settings`.

Canvas (migration 0020, schema 20; details in 6.22): `documents.kind` additionally allows `canvas`. Only the column is replaced,
because other tables refer to `documents`.

### Why content per block, structure per document?

If the position were part of every block version, inserting a paragraph at the top would create a
new "move" version for **every** following block – the history would be full of noise. Therefore:

- A block's **content** → `block_versions` (real block history, as intended).
- **Order/nesting** → a small structure object per document (IDs only), versioned as a whole.
  Even for large documents it is only a few KB.

Snapshots instead of deltas: every version contains the full block content. Blocks are small;
this makes reconstruction trivial and robust. (Compression/deltas are a later optimisation, should
the DB size ever matter.)

## 6. Core flows

### 6.1 Creating a document (one click)

`create_document()` → new UUIDv7, `anchor_at = now`, `anchor_tz` = system zone, empty title, an
empty structure, first `document_versions` row. The frontend navigates straight into the editor,
focus in the first block.

### 6.1a Title

A separate, optional title field above the editor (`documents.title`, versioned via
`document_versions`). If it is empty, the timeline, sidebar and `docLink` elements show the
formatted anchor time (e.g. „Do, 6. Dez. 14:32“). The title is not part of the BlockNote
content.

### 6.2 Saving & block diff

1. BlockNote reports changes via `editor.onChange`. The frontend **debounces** (≈ 1 s after the
   last input, and when leaving the document) and sends the complete state `editor.document`
   (block tree) to Rust via `save_document(document_id, blocks)`.
   - Via `getChanges()` BlockNote also provides typed changes per block
     (`insert`/`delete`/`update`/`move`, with block ID and a `source` such as
     `local`/`paste`/`undo`). We do **not use these as the source of truth**, at most as metadata
     (e.g. "inserted by paste"). Reason: a diff in Rust against the stored state is robust against
     lost events, app crashes and editor updates.
2. Rust flattens the tree (content per block + ID structure) and, in **one transaction**:
   - For each block: compare with `blocks` (by `type`/`props`/`content`, JSON serialised
     canonically).
     - new → `create`, changed → `update`, missing → `delete`.
   - Compare the ID structure (order + `children`) with `document_structure`.
   - Update `blocks`, `document_structure`, `links`, `search_text` (and with it `blocks_fts`).
3. **Coalescing:** if the last version of the same block is an `update`/`create` with
   `now - last_edit < 30 s`, **that row is overwritten** (`props`/`content`, `last_edit`) instead
   of creating a new one. `valid_from` stays the start of the editing phase. The same for the
   structure. The window (30 s) is a setting.

### 6.3 Reconstructing the state at time T

1. Structure: last `structure_versions` row with `valid_from <= T`.
2. For each block ID in it: last `block_versions` row with `valid_from <= T` and
   `op != 'delete'`.
3. Assemble the BlockNote block tree from that → show BlockNote with `editable={false}`.

Known imprecision: because of coalescing, intermediate states within a 30 s window cannot be
retrieved. That is intended.

History points (for the slider) are the `last_edit` times of all versions; points that fall in the
middle of another (coalesced) editing phase **of the same device** are dropped, because reconstruction
there already shows the end of that phase. A version of another device that arrived meanwhile stays a
point: the end of the phase may already have overwritten it. If other devices wrote in the document,
phases overlap; `document_at` then orders finished phases by their end. The chosen structure version need
not name every block that existed then (both devices inserted while apart, or a deleted block was kept: the
merged order is only written with the next change of the order). Such blocks are added at the place they had
in the latest structure version that names them, otherwise at the end. Without versions of other
devices nothing differs from before. A `delete` is never coalesced; if another version of the same ID
follows (BlockNote undo, see `docs/spikes/blocknote-ids.md`), it is recorded as a new `create`.

When showing an earlier state, the frontend compares it with the state before:
`changedBlockIds` marks new/changed blocks, `withRemovedBlocks` (`src/lib/blocks.ts`) places the
blocks removed in that step as "ghosts" at their old position (after the last predecessor that
still exists under the same parent block; moved children are not duplicated). This only affects
the display; "Restore this state" keeps working on the backend state.

### 6.3a Per-block history

`block_history(document, block)` returns all `block_versions` rows of a block, oldest first, each
as a block without children (children have their own history) with `at` (= `valid_from`),
`until` (= `last_edit`) and `deleted`. The UI (clock in a block's side menu or
`Ctrl/⌘ + Shift + H`) shows them newest first with a word diff against the previous version
(`src/lib/diff.ts`, longest common subsequence over words; for very long blocks just "old out,
new in").

`restore_block(document, version_id)` resets the block's type, properties and content to that
version; children and position stay. It goes through `save_document`, but **without
coalescing**: otherwise a reset within 30 s of the last keystroke would overwrite exactly that
last version, and it would vanish from the history. Before opening and before resetting, the
editor saves pending changes; afterwards it is reloaded and jumps to the block. Deleted blocks
cannot be brought back this way (they no longer have a place in the editor); the history of the
whole document remains for that.

### 6.4 Temporal context (sidebar)

Three sections, all answerable from indexes:

1. **Close in time:** documents with `anchor_at` in the window ±N, sorted by
   `|anchor_at − my anchor_at|`. N is adjustable via a **selector** in the sidebar, in steps:
   ±1 h · ±3 h · ±12 h · ±1 day · ±3 days · ±1 week · ±1 month. Default ±12 h. The chosen step is
   stored globally (table `settings`), not per document.
2. **Edited at the same time:** documents that have `block_versions` with `valid_from` within the
   editing periods of the current document ("what was I working on in parallel?"). This context
   comes almost for free from the block history.
3. **Backlinks:** `links WHERE target_document_id = ?`.

### 6.4a Two documents side by side

Purely a frontend matter; the backend knows nothing about it. A document's route optionally
carries a second one (`{ view: 'doc', id, side }`). `App` then renders two `DocumentView`s side by
side. The second has its own header (Swap, Open alone, Close) instead of "Delete", and the context
sidebar is dropped for that time, because three columns would get too narrow.

- **Never the same document twice:** two editors of the same document would overwrite each other
  on save. `openSide` rejects the main document. If the second document becomes the main document
  (link, palette, "Open alone"), the second column closes.
- **Navigation:** if the main document changes (document link, palette), the second stays open.
  Timeline, Tasks and Trash end the split. Every change of the split is its own history entry;
  `Ctrl/⌘ + [` restores it.
- **Saving:** each editor saves on its own and registers with `pendingSaves`. When swapping, both
  are rebuilt and save when they are torn down.
- **Unique IDs:** the title, anchor time, due date and history fields get their `id` via `useId`,
  so that labels in both columns hit the right field.

### 6.5 Links between documents

- A custom **inline content type `docLink`** (BlockNote `createReactInlineContentSpec`,
  `content: "none"`, `props: { documentId }`), analogous to the official mentions example.
  The **current title** of the target is displayed (resolved live); only the ID is stored – so
  links do not break on rename.
- Inserted via a **suggestion menu** (`SuggestionMenuController`) with the trigger `@` (possibly
  also `[[`), which suggests documents by title search **and** temporal proximity.
- On save, Rust collects all `docLink` elements from `content` → table `links`.
- Normal web links remain BlockNote's built-in `link` inline elements (`href`).

### 6.5a Tags

- A custom **inline content type `tag`** (`props: { name }`), same technique as `docLink`. Input
  via a suggestion menu with the trigger `#`, which suggests existing tags or creates a new one.
- On save, Rust collects all `tag` elements → table `tags` (per block). Since tags are part of the
  block content, `block_versions` shows **when** a tag was set.
- Normalisation: lower case, Unicode NFC, no `#`; displayed in the original spelling of the
  inline element.
- Context: in the sidebar, documents close in time that share a tag are highlighted; in addition
  a tag view = timeline filtered to one tag.

### 6.5b Deleting

- **Trash (soft delete):** `documents.deleted_at` is set (and versioned in `document_versions`).
  The document disappears from the timeline, context, search and suggestion menus; links to it are
  shown as "deleted". Restoring resets `deleted_at`.
- **Delete permanently** (individually in the trash or "Empty trash", with confirmation): in one
  transaction remove all rows of the document from `documents`, `blocks`, `document_structure`,
  `block_versions`, `structure_versions`, `document_versions`, `links` (as source), `tags`,
  `search_text` (and with it `blocks_fts`). Incoming `links` remain visible as "target no longer exists".
- Then `PRAGMA secure_delete = ON` (set permanently) **and** `VACUUM`, so that the content also
  disappears physically from the file and the WAL. Notice to the user: backups/copies of the DB
  file are not affected.
- No automatic emptying of the trash in v1.

### 6.5c Tasks

- **A task is a block**, namely BlockNote's built-in checklist block (`checkListItem`,
  `props.checked`). There is no separate task object. That way history, context sidebar, search,
  export and trash work without extra effort, and a task always stays where it was created.
- **Without writing a note first** (19.12.2026): the dialog "New task" (`QuickTaskDialog`, UI.md
  7a1) creates a note at the moment it was opened with one `checkListItem` (`src/lib/quickTask.ts`),
  or appends that block to an existing note or topic via the command `append_blocks`
  (`Store::append_blocks`: same path as `save_document`, so history and derived tables follow).
  Appending also works while the document is open in an editor (6.9 describes the general rule
  that open documents are not changed from outside, because an editor holds its own copy and
  saves it whole). `append_blocks` first registers the blocks in `OpenDocs` as *pending* for
  every window that has the document open, then saves, then emits `blocks-appended`. The editor
  inserts blocks it does not have yet and saves at once. Until a save from a window contains the
  pending blocks (anywhere in the tree, also indented), `save_document` from that window appends
  missing ones again, so a stale save from before the event cannot drop them. Once a save from
  that window contains them, that window's state rules again (deleting them there is a deletion).
  Closing the document or the window ends the pending state. Registering before saving closes the
  gap in which a save could come in between. A save that never contains them (read-only history
  view) keeps them pending until the document is closed; that is harmless, because such views do
  not save.
- **Task changes while open** work the same way, but are kept as a *change*, not a block:
  `blocks::TaskEdit` (`Status` = tick + chip, `Due`). `merge_pending` re-applies it with
  `TaskEdit::apply` to the block as the editor has it, so text typed into the same task at the
  same time stays; it is done for a window once `TaskEdit::is_applied` holds for a save from it,
  or once the task is no longer in its state (deleted there). A later change of the same field of
  the same task replaces an earlier pending one, so "check, uncheck" does not leave the first
  pending. The editor gets `task-edited` and applies it with the same functions
  (`applyTaskEdit` in `lib/blocks.ts`). The due date at the end of the text
  is cut off with `splitDue` (suffixes of up to five words through `parseDue`, the parser of the
  due picker), so there is only one grammar for dates. The system-wide shortcut is a second
  instance of the quick-note mechanism (`quick_note::Kind::Task`, setting `quickTaskShortcut`,
  event `quick-task`), also fired by the tray entry. Considered and rejected: tasks as
  objects of their own, linked from notes. They would lose their point in time (the reason
  Weile exists), and a task both standalone and linked needs either its own history, export and
  trash next to the blocks, or a block that only shows it, with the question where it is checked
  off. The need was faster capture, which this covers.
- On save, Rust derives the table `tasks` from it, just like `links` and `tags`. `checked_at` is
  set to the save time when the task is checked and is kept through later text changes; if the
  task is reopened, it is cleared. Because of coalescing (6.2), the time is accurate to about
  30 s.
- Existing databases are taken over by the migration `0003_tasks.sql` (after `0002_people.sql`):
  text from `blocks_fts`, and for lack of better data `blocks.updated_at` as `checked_at`.
- `list_tasks`: open tasks by the document's anchor time (newest first), within a document in
  document order (from `document_structure`); then at most 100 completed ones, most recently
  checked first. Documents in the trash are left out.
- `set_task_checked` changes `props.checked` in the stored state and calls `save_document`.
  Checking off from the task list is therefore a normal edit with history.
- **Pending changes and saves with a base state** (6.21a): to the core, a pending change would be a version the
  editor has not seen, and the re-applied change its input. That gave a conflict with oneself (due date set in the
  board while typing in the task), made a task ticked elsewhere impossible to delete, and set a tick again that the
  other device had taken back. So each pending change notes the block's mark before and after it
  (`OpenDocs::note_step`, under the same library lock). If the block in `SaveBase` has the mark from before,
  `merge_pending_from` moves mark **and** `before` past the change; otherwise something else came in between, and the
  core's rules apply. If the window did not have the change yet, the result contains `merged`. `saved` and `merged` can
  then name the same mark for the block, with and without the change; `before` tells which one the editor took.
  - *When it is settled:* per window, only after a save **succeeded** and the window got a pair that contains the change.
    `merge_pending_from` notes nothing itself; `saved` or `save_failed` does so afterwards. Settling it earlier (a save
    that failed, or one that still lacked a second change) left the editor with its old pair, and unticking then read as
    "not edited" and was lost.
  - *What a window showed* is noted with the entry it sent, also after a failed save, and the change is not re-applied
    there again. If the user takes it back before the retry, the block equals its old `before` and the editor does not
    list it (an appended block is just missing); `merge_pending_from` then adds the entry to `SaveBase`. `saved` can
    therefore name blocks the editor did not list.
  - *What a window loaded:* `get_document` with `forEditor` notes the pairs handed out, as `merged` does. Otherwise a
    tick followed by anything else (unticked or edited on the other device, an older version restored) counted as unseen
    after coming back from the history view and was set again over the newer decision. Reads for other purposes omit it.
  - *Limit:* if the user takes a tick back before any save containing it reached the command, there is no such note and
    the tick stays set; `merged` shows it. That happens when a save fails before the command, and also without a failure:
    the tick arrives while another save is running and is taken back before the next one.
- **Due date** is a custom inline content type `due` (`props: { at, allDay, tz }`) in the task's
  text, built like `tag`. `at` in ms UTC, for `allDay` the start of the local day; `tz` is the
  zone in which the due date is meant (for the export). Rust derives `tasks.due_at`/`due_all_day`
  from it; if there are several `due` elements in the block, the earliest applies. A `due` in a
  normal paragraph is displayed but does not make it a task.
  - Input via the slash menu ("Due date", „Fälligkeit“), not via a trigger character of its own:
    BlockNote opens a suggestion menu at every occurrence of the character, and with `!`
    „Achtung!“ plus Enter would insert a date.
  - The text input uses the same parser as the anchor time, but directed into the future
    (`parseDue`: „Fr“ = next Friday, „3.1.“ = next 3 January, „nächste Woche“ = Monday). Without a
    time, the due date is all-day and only counts as overdue from the following day.
  - `set_task_due` replaces all `due` elements of the block with one at the end (or removes them)
    and saves via `save_document`, i.e. with history.
  - Due dates do **not appear in the timeline**: the timeline is ordered by anchor time (when
    something happened); the due date is a second time axis pointing into the future. They appear
    in the task view and as a chip in the document.
  - Markdown export: `📅 YYYY-MM-DD`, with time `📅 YYYY-MM-DD HH:MM` (the notation of the
    Obsidian plugin "Tasks", which only evaluates the date).
- **On document cards:** `DocumentMeta` carries `openTasks`, `nextDueAt` and `nextDueAllDay`
  (subqueries on `tasks` in `META_COLS`, indexed by `document_id` via the primary key). From these
  the timeline and sidebar show "☐ 2 · yesterday", red when overdue. The fields are included in
  the JSON export; they are derived and are ignored or filled with defaults when reading.
- **Jumping to a task:** the route into the document can carry a block (`block`); the editor puts
  the cursor at its end, scrolls it into the middle and highlights it for 2.5 s.
- **Reminders** (desktop only, `src-tauri/src/reminders.rs`): every 30 s a thread asks
  `Store::pending_reminders` for open tasks whose reminder time has been reached: the due time,
  for all-day tasks the configured time (default 9:00) on that day. Sent reminders are recorded
  in the setting `remindersSent` (`crates/weile-core/src/reminders.rs`), keyed by document, block **and** due date; a
  changed due date therefore reminds again. Every device reminds on its own (6.21b). Before, they were in
  `reminders_sent` (migration 0004), which is synced.
  - Several due tasks at once (e.g. after starting the app) produce **one** combined notification
    ("5 tasks due", the first three by name).
  - Recorded before showing: better a lost notification than the same one every 30 s.
  - Notifications via `tauri-plugin-notification` (2.8.1). A click (`tap`) brings the window to
    the front and sends `open-tasks` to the frontend, which opens the task view.
  - On/off is in `settings` under `reminders` (`{ enabled }`, on by default) and belongs to the device. The time for all-day
    tasks is the shared setting `reminderTime` (6.21i).
  - Only works while the app is running (also hidden in the background).
- **Phases / board** (16.12.2026): every task has one of five phases: `open`, `inProgress`,
  `pending` (waiting for someone or something), `closed`, `archived`. Like the due date, the
  phase lives in the block, not in a separate object:
  - Custom inline content type `status` (`props: { value: "inProgress" | "pending" | "archived" }`),
    shown as a chip after the text. The phase is **derived from the checkbox plus the chip**
    (`blocks::task_status`): unchecked without chip = open, unchecked + `inProgress`/`pending`
    chip = that phase, checked = closed, checked + `archived` chip = archived. The first valid
    chip in the block counts; the chip adds no text.
  - The checkbox stays authoritative. A chip that does not fit it (e.g. "In progress" on a task
    ticked in the editor) is ignored and drawn faded and struck through. Deliberately no
    automatic clean-up on ticking: that would be a second, hidden edit of the block. Ticking from
    the task list or board (`set_task_checked`) removes the chip.
  - Why a chip and not a block prop: BlockNote's `checkListItem` has a fixed `propSchema`;
    unknown props would be dropped by the editor. A chip is visible in the text, survives copy and
    paste, and the Markdown export shows it (`[In Arbeit]`).
  - Migration `0007_task_status.sql` adds `tasks.status` (derived like the rest of `tasks`;
    existing rows: checked → `closed`, else `open`). A database migrated to 0007 cannot be opened
    by 0.1.0 (it refuses newer schema versions); the backup before migrating (6.11) covers that.
  - `set_task_status` sets `props.checked` and replaces the chip (`blocks::replace_status`, same
    mechanics as `replace_due`) and saves via `save_document`, i.e. with history; a due date stays.
    `set_task_checked` is now `set_task_status(closed | open)`.
  - `list_tasks` leaves archived tasks out; `list_archived_tasks` (at most 200, most recently
    checked first) and `archive_closed_tasks` (archives every closed task, one save per document)
    serve the archive. Archiving is manual only, never automatic.
  - Not shown in the MCP Markdown (like the due date): the agent's Markdown is also read back, and a
    chip rendered as text would turn into plain text on the next write.
- Deliberately **not** in v1: priorities, recurrence, "remind me later", custom board columns,
  manual card order within a column (cards keep document order; "Done" is sorted by time of
  checking).

### 6.6 Search

FTS5 over the plain text of the blocks (extracted from BlockNote's `text` elements, tags as
`#tag`) plus the title (its own row with `block_id = ''`). Search words are matched as prefixes;
every word must occur somewhere in the document, in any block or in the title (since 25.12.2026;
before that all of them in the same block). The index did not change: each word is looked up on its
own and the documents are intersected. The excerpt comes from the block with most of the words,
then the best rank. With 20 000 generated notes and very common words, a search for several words takes up to
about 1.6 times as long as before (1.6 instead of 1.0 s for three words). Results are grouped/sorted **by anchor time** by default, not just by
relevance.
The excerpt (`snippet()`) marks hits with the control characters U+0002/U+0003. Unlike `[`/`]`,
these cannot be confused with input. The frontend turns them into `<mark>`.

### 6.7 Export (v1)

- **JSON (lossless):** a folder or ZIP with one file per document (metadata, current block tree)
  plus, optionally, the full history (`block_versions`, `structure_versions`,
  `document_versions`). Serves as an exit path; the format is designed for re-import, but an
  import is **not built** (OPEN_ITEMS.md, F7). The export is therefore **not a backup**: nothing
  has ever been restored from it. For backups see 6.11.
- **Markdown (lossy, readable):** one `.md` file per document, file name
  `YYYY-MM-DD_HHmm_<title>.md` (sortable by anchor time), YAML front matter with `id`, `title`,
  `anchor_at` (ISO 8601 with offset), `anchor_tz`, `tags`. Content via BlockNote's
  `blocksToMarkdownLossy`; beforehand `docLink` → `[[Title]]` and `tag` → `#tag` are converted.
  This makes the export usable in Obsidian and similar tools.
- **Attachments (since 13.12.2026):** Rust searches JSON (including history) and Markdown for all
  references `attachment:<sha256>` and copies those files to `anhaenge/<sha256>.<extension>`. In
  the Markdown the reference becomes `../anhaenge/<sha256>.<extension>`; in the JSON
  `attachment:<sha256>` stays, and the file name in the folder follows from it. Custom blocks
  (`pdf`, `textFile`) go into BlockNote's Markdown as a `file` block, so that the reference
  `[Name](…)` is kept. Documents in the trash are not exported, and so neither are their
  attachments.
- Export runs in Rust (writing files, ZIP); the Markdown conversion itself happens in the
  frontend, because it needs BlockNote, and is handed to Rust.
- No PDF/DOCX in v1 (the BlockNote exporters for that are `xl-*`/GPL).
- **Implementation (phase 3), deviations from the plan:**
  - Folder instead of ZIP: `<target folder>/weile-export-YYYY-MM-DD_HHmm/{json,markdown}/`. If it
    already exists, `-2`, `-3` … is appended; nothing is overwritten.
  - Target folder (F4): before every export, the backend itself opens the native folder dialog
    (`choose_export_dir`, Tauri dialog plugin, as an `async` command so that it does not block the
    main thread). It starts in the last chosen folder; the choice is stored in `settings` under
    `exportDir`. `export_all` always writes there; without a choice (or if the folder no longer
    exists) to Downloads, otherwise "Documents", otherwise home. A path from the web view is never
    accepted: `set_setting` rejects `exportDir`, and the dialog needs no JS permissions
    (`capabilities` unchanged).
  - The JSON files **always** contain the full history (format 1: document + `history` with
    `blockVersions`, `structureVersions`, `documentVersions`). Only documents outside the trash
    are exported.
  - File names and `anchor_at` follow the **time zone of the anchor time**, not the local one.
    Duplicate names (case-insensitive) get `_2`, `_3` ….
  - `docLink` becomes `[[file name|Title]]`, i.e. an Obsidian wikilink to the exported file. A
    bare `[[Title]]` would not resolve because of the date prefix in the file name. Links to
    deleted documents become „(gelöschtes Dokument)“ ("deleted document").
  - Rust checks the file and folder names (no path separators, no characters forbidden on
    Windows) and only writes once all are valid.
  - Known loss: BlockNote's Markdown export does not indent nested child blocks (tested with
    BlockNote 0.57.1). The JSON is not affected.

### 6.8 Background mode, tray and quitting

**Autostart** (`src-tauri/src/autostart.rs`): optional via `tauri-plugin-autostart`; the entry
starts the app with `--autostart`, and then the window (created invisible in `tauri.conf.json`)
stays hidden. An existing entry is updated to the current executable on every start outside the
development build. Details in OPEN_ITEMS.md, 4c.


So that the system-wide quick note works even with the window closed, the app keeps running.
Implementation in `src-tauri/src/background.rs`:

- **Closing** (`WindowEvent::CloseRequested`, intercepted with `prevent_close`): if
  `runInBackground` is on (default), the window is only hidden. On the very first close the
  frontend asks once (`background-ask`): "Keep running in the background", "Quit" or "Cancel".
  The answer is stored in the settings (`runInBackground`, `backgroundAsked`). If a second close
  arrives while the question is still open, the window is hidden without recording the question as
  answered (protection against a hung frontend). If the setting is off, closing quits the app.
- **Quitting** (tray menu, `Ctrl/⌘ + Q`, command palette, closing with the setting turned off)
  always goes through `request_quit`, from the main window and from note windows: Rust emits
  `quit-requested` to all windows. From then on each one shows "Quitting Weile …" and takes no input (an input method
  is finished first). It writes its pending changes (otherwise the editor only saves
  after 800 ms, the title after 500 ms; `src/lib/pendingSaves.ts`, `src/lib/quit.ts`), again if something was added during a slow save, waits for a note or task that
  is being created, and answers with `quit_ready`, saying whether text is left that could not be saved. Weile quits when every window has
  answered or is closed, after 5 s at the latest (`QUIT_TIMEOUT`, as long as a note window may take to
  close before a library switch). A window whose page is still loading is not waited for: it registers with `quit_listening` once
  it hears the event, and holds no text before that. Quitting again while waiting changes nothing. No new window and no quick note
  opens meanwhile, and closing the main window only hides it, because it is still saving. The result of each window (saved,
  text left, no answer) reaches one place, `finish_quit`. If everything is saved, it quits.
- **Asking before quitting** (`ask` in `background.rs`): if a window has text left or did not answer, one window is brought to
  the front, also a hidden one, and asks (`quit-question`): the one with the text, else the main window, else any that answered.
  It has 2 s to confirm that the question is visible (`quit_question_shown`); otherwise the next one asks, and at last a dialog of
  the system, so a frozen window never blocks quitting. Before that one opens, the question is withdrawn from the windows: a
  window that recovers shows no second one. The safe button comes first there and has the focus; there are three because
  the plugin reports Escape as the last button. "Quit" in the tray or menu, more than 1 s after it opened, quits. If the dialog
  came back within 200 ms, it may not have been visible, or a held key closed it: only choosing "Quit" in the tray or menu again
  within 10 s then quits without it. Cancelling and any other attempt end that, so a later attempt always shows the dialog. "Quit anyway" exits at once. "Cancel" (also Escape and closing the
  asking window) resets everything and sends `quit-cancelled`. Every attempt has a number, and an answer to an
  earlier one does not count. Meanwhile the windows try to save every 3 s and report changes, so the question always shows
  what is open now; after cancelling every 10 s, without reporting the same failure
  again. Text of a note or person that was deleted for good is no longer retried, only offered to copy; once copied it no longer
  counts. What counts is `openTexts` in `pendingSaves.ts`: failed and running saves, text kept
  after leaving a note or person, and drafts (`registerDraft`) such as the dialog "New task". A window whose save hangs answers
  after 4 s with what is open. Closing a note window asks the same way, by itself, without Rust. Logging out and shutting down
  take none of these paths.
- **macOS:** Tauri's default menu quits with ⌘Q via `terminate:` immediately, without
  `ExitRequested` (checked in the source of tao 0.38: `applicationWillTerminate` →
  `LoopDestroyed`). Therefore a custom entry "Quit Weile" with ⌘Q replaces the last entry of the
  app menu. Clicking the Dock icon (`RunEvent::Reopen`) brings the window back. The Dock icon is
  always visible (activation policy unchanged).
- **Tray icon** (Tauri feature `tray-icon`) with the menu "Open Weile", "New note", "Quit".
  Windows: left click opens the window, right click the menu. macOS: menu on click. Linux: only
  the menu, because Tauri reports no click events there ("Linux: Unsupported", Tauri guide
  *System Tray*). If the AppIndicator library is missing on Linux, `libappindicator-sys` aborts
  with a panic; it is caught, and the app keeps running without a tray.
- **Single instance** (`tauri-plugin-single-instance`, registered as the first plugin): a second
  start brings the existing window to the front instead of starting a second process on the same
  database. On Linux this goes through D-Bus; Snap/Flatpak would need additional permissions
  (plugin docs).

### 6.9 Access for AI agents (MCP)

Agents (e.g. Claude Code) access the notes via the Model Context Protocol. Crate
`crates/weile-mcp` (without Tauri, verified with `cargo test`), integrated in
`src-tauri/src/agent.rs`.

- **Transport: Streamable HTTP in the app process** instead of a separate stdio program. Decided
  because the app runs in the background anyway, and this way the `Store` (now
  `Arc<Mutex<Store>>`) is shared with the UI: no second connection to the same file, and the app
  can report an agent's changes immediately (`documents-changed` → timeline reloads). The price:
  no access without the app running. Library: `rmcp` 3.12 (official Rust SDK), with `axum`.
- **Bridge for Claude Desktop** (22.12.2026, `crates/weile-mcp/src/bridge.rs`,
  `src-tauri/src/mcp_stdio.rs`). Claude Desktop starts local servers as a program and talks to them
  over stdin/stdout; its custom connectors are connected from the provider's servers and cannot
  reach `127.0.0.1`. `weile --mcp-stdio` is that program: no window, no single instance, the library
  stays closed.
  - The tool list and instructions come from the program itself (`server::tools`, `server::info`),
    so Claude Desktop may start before Weile. Every tool call is passed on over a fresh HTTP
    connection to the running app; permissions, `#privat` and the access log stay on that side.
  - Address and token: the app writes `agent.json` to its config folder while the server runs
    (`endpoint.rs`, mode 0600 on Unix) and removes it when the server stops. It is read again for
    every call, so a new token, another port or a restart needs nothing in Claude Desktop. Rejected:
    reading them from the database (needs the library location and a second connection) and putting
    the token into Claude Desktop's file (breaks on "Regenerate").
  - A call is sent at most once. If the connection breaks after sending, the agent is told that the
    call may have been carried out; repeating it could write twice. `rmcp` would otherwise try to
    resume a broken event stream forever (`NoResume`).
  - System proxies are ignored: they cannot reach this machine and would see the token.
  - **"Add to Claude Desktop"** (`src-tauri/src/claude_desktop.rs`) writes the entry into
    `claude_desktop_config.json`. The file belongs to another program and often lists other servers,
    so only Weile's own entry under `mcpServers` changes and every other value keeps its exact text
    and order (`RawValue`); a file that is not valid JSON is reported and left alone; the previous
    version is kept as `….weile-backup`; the new one replaces it in one step with the same
    permissions. On Windows, user reports (anthropics/claude-code issues 26073, 34359) say that the
    Store version reads `%LOCALAPPDATA%\Packages\Claude_…\LocalCache\Roaming\Claude` instead of
    `%APPDATA%\Claude`; every location that exists gets the entry. According to such reports Claude
    Desktop itself sometimes overwrites the file, so Settings read the current state from it each
    time instead of remembering it. The entry is called `weile`, `weile-test` or `weile-dev`, so
    environments do not replace each other's.
  - The path in the entry is `APPIMAGE` for an AppImage; for a macOS app running from a random path (App Translocation)
    Settings ask to move it to Applications first.
  - Rejected for now: `mcp-remote` (needs Node, third-party code sees all data) and a desktop
    extension (`.mcpb`; one more package per release, would build on this bridge).
- **Off by default.** Settings `agentAccess`, `agentAllowWrite` (create notes and topics),
  `agentAllowPeople` (create people; unset = the value of `agentAllowWrite`, which covered both
  before), `agentAllowEdit` (change existing documents, off by default), `agentPort` (default 47321,
  1024–65535, changeable in Settings; a running server restarts on it; if the port is taken, the
  choice is kept and the error is shown in the status), `agentToken` (32 random bytes, generated
  when first turned on; "Regenerate" restarts the server).
- **Protection:** bound to `127.0.0.1`; `Host` check by rmcp (loopback names only, against DNS
  rebinding); every request with an `Origin` header is rejected (web pages in the browser);
  bearer token, compared in constant time. The token is stored in plain text in `settings` –
  anyone who can read the database file can read all notes anyway.
- **Tools** (output as Markdown, times as ISO 8601 in, readable with zone out):
  `search_notes`, `list_notes`, `read_note` (optional `at` = earlier state), `context_around`
  (for a document: `near`, `parallel`, `backlinks`; for a point in time: documents in the window
  by distance), `note_history`, `create_note`, `list_topics` (6.16), `list_tasks` and
  `list_tags` (17.12.2026), `create_topic`, `update_task` and `append_to_note` (17.12.2026),
  `edit_note`, `move_to_trash`, `update_person`, `read_attachment` and `attach_file` (17.12.2026,
  unreleased), plus for people (6.10) `search_people`, `read_person`, `create_person`.
- **`list_tasks`** (`crates/weile-mcp/src/tasks.rs`): tasks from `Store::list_tasks` /
  `list_archived_tasks` with phase, due date (all-day as a date; "overdue" from the day after) and
  document. `phase`: `active` (default: open, in progress, waiting), `open`, `in_progress`,
  `waiting`, `done`, `archived`; `due_before` (ISO 8601, includes overdue, excludes tasks without a
  due date); `query` (task text or document title). Active tasks with a due date first, earliest
  on top. Tasks in `#privat` documents are left out. **`list_tags`**: tags of all visible documents
  with counts; the private tags themselves are not listed.
- **Access log** (migration 0009, `weile_core::agent_log`): every tool call writes time, tool,
  arguments (JSON, cut at 500 characters), success, and the IDs found in the output (all UUIDs in
  the text, so no tool has to report them itself). Only IDs, no contents; titles and names are
  resolved when the log is read, so a permanently deleted document disappears from the log along
  with its title. A document tagged `#privat` whose ID appeared (as a link target in another note)
  is marked "private, ID only". Kept 90 days and at most 2000 entries (pruned on every write).
  The app shows it under Settings → AI agents and reloads on the event `agent-activity`; a failed
  log write never fails the tool call. **Limits:** arguments can contain search words, which stay
  in the log even after the note they matched is deleted; the log is part of the database and so
  of backups and a synced library folder; it records what the server handed out, not what the
  agent did with it. Links appear as `[[Title]](weile:ID)`, mentions as
  `[@Name](person:ID)`.
- **Writing** (17.12.2026), each kind behind its own permission: creating (`create_note`,
  `create_topic`, `create_person`) and changing existing documents (`update_task`: phase and/or due
  date of one task; `append_to_note`: Markdown appended at the end). `create_topic` refuses a
  title that a visible topic already has (case-insensitive) and names that topic instead.
- **Editing, trash, people and files** (17.12.2026, unreleased; the user asked that agents can
  edit everything and transfer files). Four more permissions, all off by default:
  `agentAllowTrash`, `agentAllowPeopleEdit`, `agentAllowFilesRead`, `agentAllowFiles`, plus
  `agentImportDir` (a folder; none by default). Changing text falls under `agentAllowEdit`.
  - **`edit_note`** (`edit.rs`): works on single blocks, not on the whole text. `read_note` with
    `block_ids: true` starts every block's line with `{#ID}`; `changes` is a list of `replace`,
    `insert_after`, `insert_before` (without `block_id`: end/start) and `delete`, applied in order
    in memory, checked completely before anything is written, then saved as **one** agent version.
    Untouched blocks keep their content, formatting and ID (so their block history continues);
    replaced blocks are rebuilt from Markdown and lose formatting the Markdown cannot express.
    Also `title`, `kind` (note/topic) and `anchor_time`. Alternative considered: search-and-replace
    on the Markdown of the whole document, rejected because re-importing it would lose formatting,
    media blocks and block IDs everywhere.
  - **`move_to_trash`**: `Store::trash` as agent; never a permanent delete. Title, anchor time,
    kind and trash changes by an agent now also set `agent_changed_at` (before, only content did).
  - **`update_person`** (`people.rs`): given fields replace the stored ones, empty strings clear
    them, lists replace whole lists (labels are kept for values that stay). Contact details can be
    changed only when the agent may also read them (`agentPeopleDetails`): otherwise it would
    overwrite values it cannot see. `PersonView` now registers in the open-documents registry like
    `DocumentView`, because it also saves the complete state and would overwrite an agent's change.
  - **`read_attachment`** (`files.rs`): only attachments referenced by the current state of a
    document visible to agents (`Store::documents_with_attachment`, so files in `#privat` notes
    stay hidden), at most 10 MB. PNG/JPEG/GIF/WebP go out as MCP image content, text files as text
    (cut at 100,000 characters), everything else (PDF, HEIC, audio …) as an embedded resource
    (Base64 blob). Whether a client passes a PDF resource on to its model is up to the client.
    `read_note` shows attachments as `[Image: name](attachment:HASH)` (PDF and text-file blocks
    were missing before).
  - **`attach_file`**: a model cannot realistically produce a large binary file as Base64 in its
    tool arguments, so there are two ways in: content directly (`content_base64` or `text`, at most
    10 MB), or a `path`. A path is accepted **only inside the folder the user shared**
    (`agentImportDir`): the path is resolved with `canonicalize` (symbolic links included) and must
    still start with the resolved folder. Without it, a manipulated agent could pull any file the
    user can read (e.g. SSH keys) into a note and so to itself. The file is read before the store
    lock is taken; the block type follows the same rules as `fileKind` in the frontend
    (`attachments::block_kind`). The log records name, path and size, never the content.
  - **Risk that stays:** prompt injection. An agent that reads a manipulated web page or note can
    be told to change or trash notes. Mitigations: separate permissions, everything versioned and
    marked „KI“, no permanent deletion, no files from outside the shared folder; the settings warn
    about it.
- **No edits while a document is open.** `save_document` always replaces the whole state, so an
  open editor would remove an agent's change on its next save. Instead of a version check with a
  reload in the editor (F13), the app keeps a registry of open documents
  (`src-tauri/src/open_docs.rs`: window → document → count). `DocumentView` registers a document
  *before* loading it (`documentOpened`) and unregisters only after the save on closing has
  finished (`whenSaved` in `lib/pendingSaves.ts`, then `documentClosed`); a destroyed window drops
  its entries. The edit tools ask `Shared::is_open` while holding the store lock and refuse with
  "the user has this document open". Ordering argument: an agent's check-and-write happens under
  the store lock; an editor's load needs that lock too and starts only after registering, so it
  either sees the agent's state or the agent sees the registration. **Price:** a document stays
  open (and locked for agents) while its view is mounted, including when the window is hidden in
  the background. Two kinds of changes from the app itself are allowed while a document is open,
  because the same registry keeps them *pending* per window until that window's editor has them
  (6.5c): appending blocks from the "New task" dialog, and task changes from the task list, the
  board and "Archive all" (`set_task_checked`/`set_task_status`/`set_task_due`/
  `archive_closed_tasks`). Until 19.12.2026 the latter wrote the stored state only, so an editor
  open in another window turned a checked task back on its next save.
- **Provenance** (migration 0010, `Store::as_agent`): everything the MCP server writes runs inside
  `as_agent`, which sets `documents.agent_created` / `people.agent_created` on creation,
  `documents.agent_changed_at` on every content change, and `by_agent` on block and structure
  versions. Agent versions are never merged with neighbouring versions in either direction
  (`Window::joins`), so the user can restore the state before an agent's change even if they
  typed in the same block seconds later. The app shows a „KI“ chip on such documents and people
  and on agent versions in the block history.
- **`#privat` / `#private`:** documents with either tag are invisible to agents (lists, search,
  context, reading, link titles). Likewise the trash.
- **Language:** instructions, tool descriptions and output are always English (6.14), including
  error texts from `weile-core`, which the server produces with `i18n::with_lang(Lang::En, …)`.
- **Markdown → blocks** when creating or appending: line formats (headings 1–6, lists with
  indentation, tasks, quote, code, GFM tables), `#tag`, `[@Name](person:ID)` and `[[Title]](weile:ID)`; a
  mention or link only if the target is visible to agents (otherwise its text stays); bold and
  similar stay as text. New blocks carry BlockNote's default
  props, so that the first opening does not create an edit.
- **Tables (17.12.2026):** a GFM table (header row, then a delimiter row such as `| --- | :-: |`)
  becomes a `table` block; without the delimiter row, `|` lines stay paragraphs (as in GFM).
  `\|` is a `|` in a cell; missing cells are filled with empty ones, surplus cells are dropped
  (GFM: the header row fixes the column count). `:-:`/`--:` set the cells' alignment. The block
  matches what BlockNote 0.57 normalizes (compared against the editor in a test run): no
  `headerRows`, like a table inserted in the editor, so the Markdown header becomes an ordinary
  first row and reads back as the header. Not supported: tables without a leading `|`, merged
  cells, alignment on reading (the agent sees `| --- |` everywhere). An agent changes a table only
  as a whole (`edit_note` `replace` of the table block).

### 6.10 People (December 2026)

Decided on 09.12.2026: people are **linked to notes**, **company and department are text fields**
on the person (with suggestions from existing values, no separate company entries), changes are
stored **with history**, plus address, birthday, web links, a free-text note and
**vCard import/export**.

- **Tables** (migration `0002_people.sql`): `people` (details as JSON in `data`, next to derived
  columns `display_name`, `sort_key`, `company`, `department`, `search_text`; trash via
  `deleted_at`), `person_versions` (complete state per version, coalesced like
  `document_versions`), `mentions` (derived per block, like `links`/`tags`).
- **Details** (`PersonData`): salutation/title, first name, last name, nickname, company,
  department, position, any number of emails, phone numbers, addresses and web links (each with a
  label), birthday (`YYYY-MM-DD` or `--MM-DD` without year), note. Rust cleans up on save
  (whitespace at the edges, empty list entries removed) and rejects invalid birthdays.
- **Mention in text:** inline element `personMention` (`props: { personId }`), inserted via the
  same `@` menu as document links (groups "People" and "Documents", plus "Create new person …").
  Only the ID is stored, the current name is displayed.
- **Name in text:** on save, Rust puts `@Name` into the start of the text and the search index.
  If the display name changes (or the person goes to the trash), the start of text and search
  index of all mentioning documents are updated (`reindex_mentions`). That way search also finds
  notes by the person's name.
- **Context:** document sidebar with a "People" section; under "Close in time", people mentioned
  in both documents are named like shared tags. The person page shows all notes mentioning the
  person (by anchor time) and the history.
- **State at the anchor time:** `document_people` additionally returns, for each mentioned
  person, their state at the document's anchor time (`person_at`). If company/department/position
  differ, the sidebar shows "then: …". **Limitation:** what counts is the time of *editing* in
  Weile, not the business date of the change (no bitemporal history). If you record a department
  change only weeks later, notes in between show the old state. If the person had not yet been
  recorded at the anchor time, there is no "then".
- **Search:** the people list and command palette search `search_text` (all words, case and
  common umlauts/accents folded, phone numbers also as digits only). Sorted by last name, first
  name (also folded: "Öztürk" sorts under O).
- **Trash:** as for documents; permanent deletion removes the person and history (with `VACUUM`).
  Mentions in documents remain and appear as "deleted person".
- **vCard** (`src/lib/vcard.ts`): a deviation from the principle "logic in Rust". Reading and
  writing happen in the frontend, so that it works the same in the desktop app and the browser
  preview and is tested with Vitest. Rust does the duplicate check on import (`import_people`:
  same first and last name, folded, or a shared email, also within one file; all in one
  transaction) and writes the file (`save_download`).
  - Reading: vCard 2.1, 3.0, 4.0; folded lines, escaping, quoted-printable (2.1), types with and
    without `TYPE=`, Apple labels (`itemN.X-ABLabel`), `ORG` → company + department(s), `ROLE` as
    a substitute for `TITLE`, `BDAY` in several notations. Photos and categories are skipped.
  - Writing: vCard 3.0 (more widespread than 4.0), lines folded after 75 bytes, custom labels as
    `X-ABLabel`, birthday without year as `BDAY;X-APPLE-OMIT-YEAR=1604:1604-MM-DD` (Apple
    convention, not standardised).
- **Export:** the full export additionally writes `json/personen/<id>.json` (with history) and
  `personen.vcf`; in the Markdown, mentions become `@Name`, and the front matter gets `people`.
- **AI agents (MCP, 6.9):** `crates/weile-mcp/src/people.rs`.
  - In `read_note` a mention appears as `[@Name](person:ID)` (person in the trash:
    `@(gelöschte Person)`). `create_note` turns it back into a mention if the ID belongs to an
    existing person, otherwise `@Name` stays as text. `context_around` names people mentioned in
    both.
  - `search_people` (without a search term: all, plus the companies with counts), `read_person`
    (role, notes mentioning the person excluding `#privat`, changes of company/department/position
    in the history, with `at` the state at a point in time), `create_person` (only with write
    permission, the same duplicate check as the vCard import).
  - **Contact details are a separate permission** (`agentPeopleDetails`, off by default): email,
    phone, address, web, birthday and note are third-party data that go to the language model's
    provider when read. An agent always sees name, company, department and position; the names
    are in the notes anyway. Without the permission `search_people` only searches these fields,
    so that e.g. a phone number cannot be guessed from hits.
  - **Create only, no changes** – for the same reason as with documents: the open person page
    saves its whole state and would overwrite an agent's change at the next keystroke
    (OPEN_ITEMS.md, F20). *Superseded on 17.12.2026 (6.9):* `update_person` changes people with
    a separate permission, and a person page that is open is registered like an open document,
    so the agent is refused while it is open.

### 6.11 Library location, backups and attachments (decided 10.12.2026, implemented 13.12.2026)

Starting point: everything lives in `weile.db` (+ `-wal`, `-shm`) in the app data directory
(at the time `io.github.pwoehrl.context`). There is no automatic backup, and the JSON export
cannot be restored (6.7). The biggest real risk is data loss, not data theft.

**Order:** (1) backups with restore → (2) selectable library folder → (3) attachments. First the
safety net, then moving and new kinds of data.

#### Library folder instead of a database file (implemented 13.12.2026, F22)

**Implementation status** (`crates/weile-core/src/library.rs`, `src-tauri/src/library.rs`,
`src/views/LibraryView.tsx`), with the decisions of 13.12.:
- View "Library location" (Speicherort) ("…" menu, command palette): path, "Show in
  Finder/Explorer", warning for sync folders, "Move …", "Open another library …", "Open library
  in default folder".
- **Moving** only into an empty folder (system files such as `.DS_Store` do not count): backup
  "before move", then `VACUUM INTO` + verification, copy attachments and backups, swap the store in
  the shared mutex (UI and MCP keep working without a restart), `location.json` with `previous`.
  The store stays locked during the copy so that nothing is lost. The old folder remains; the view
  offers "Delete old folder …" (only the database including WAL, lock, `attachments/`,
  `backups/`; other files stay).
- **Opening an existing library:** thoroughly checked (`integrity_check`, a Weile database, not
  newer), with a backup of the current one first; the previous one stays unchanged.
- **Lock file** `weile.lock` (host name, PID, time). A lock from this machine does not count
  (only one instance runs). Foreign lock: on start a dialog "Open anyway / Choose another
  location … / Quit"; when switching, a confirmation in the view. Released on quit.
- **Location unreachable** (chosen folder without `weile.db`): dialog "Try again / Choose another
  location … / Quit" in its own thread; the UI reloads once it is resolved. The default folder
  without a database counts as first use.
- Host name via `COMPUTERNAME` or the `hostname` program.


The user chooses a **folder**, not a file (like an Obsidian vault or a Lightroom catalogue).
Reason: once attachments arrive, database and files belong together. If we built "choose file"
now, we would have to build it a second time with attachments.

```
<library>/
├─ weile.db                notes, history, people, attachment metadata
├─ attachments/            immutable files, name = SHA-256 (from step 3)
│  └─ 3f/3fa9…e1.pdf
└─ backups/                default target for backups, relocatable
```

- **Where the choice is stored:** in a small file (`location.json`) in the app's config folder,
  not in the database (which cannot be found without the path). If it is missing, today's path
  applies; existing installations do not change.
- **Moving:** copy via the backup API, `PRAGMA integrity_check` on the copy, then switch. The old
  folder stays until the new one has been opened successfully once. A backup runs beforehand.
- **Opening an existing library:** check that it is a Weile database; back up before a
  migration.
- **Location unreachable** (disk unplugged, network gone): dialog "Try again / Choose another
  location / Quit". **Never silently create a new, empty database** – otherwise everything looks
  lost, and writes continue to the wrong file.
- **Sync and network folders:** detect paths of Dropbox, iCloud Drive (`Mobile Documents`),
  OneDrive and Google Drive and warn clearly, but do not forbid. Rationale:
  - According to SQLite, WAL does not work over network file systems, because all processes need
    shared memory (wal.html).
  - If the database file is separated from its WAL file, committed transactions can be lost or the
    file can be corrupted (wal.html, section 4; howtocorrupt.html 1.4).
  - Sync services transfer `weile.db`, `-wal` and `-shm` individually and with delays. That this
    causes exactly that separation is **our conclusion**; the SQLite docs do not mention cloud
    sync services.
  - On Windows "Documents" may be redirected by OneDrive (experience, not verified).
- **Two machines, one library:** a lock file next to the database with host name and time. If it
  was set by another machine, warn instead of continuing to write. Single instance (6.8) only
  protects on the same machine. Sync between devices remains a non-goal (1).

#### Backups (implemented 13.12.2026, F21)

**Implementation status** (`crates/weile-core/src/backup.rs`, `src-tauri/src/backups.rs`):
`VACUUM INTO` instead of the backup API for backing up (one file, no WAL leftovers), verification
with `integrity_check` and "is a Weile database"; faulty copies are deleted and reported. Until it is
verified the file is called `….db.tmp`, which no list shows, also in the second location: if Weile is killed in the middle, no torn
backup appears. Such leftovers go with a later backup, once they are an hour old (a younger one may belong to another computer). File
name `weile-YYYY-MM-DD_hhmmssZ-<reason>.db` (UTC). On start: back up before a migration (if that
fails, no migration happens, and the app reports it and quits), then daily if the last one is
older than 24 h; while the app is running, it checks hourly. Restoring via the backup API into
the running connection, with a backup "before restore" first, then migrations and recalculation
of the derived data; the UI reloads. Operated in a view of its own, "Backups" ("…" menu, command
palette). A backup from a newer version is rejected. Backups before migration/restore and manual
ones are additionally kept for 30 days. Target selectable via the folder dialog (setting
`backupDir`, writable by the backend only). Open: on permanent deletion, offer to clean up older
backups (so far only a notice in Settings).


- **Method:** SQLite online backup API (rusqlite feature `backup`) or `VACUUM INTO`. According to
  SQLite both produce a consistent snapshot of a running database (backup.html,
  lang_vacuum.html, howtocorrupt.html 1.2). No plain file copy: copying in the middle of a
  transaction can produce a corrupt copy (howtocorrupt.html 1.2).
- **When:** on start, if the last backup is older than 24 h, and **always before a schema
  migration** and before a move.
- **Retention:** 7 daily, 4 weekly, 12 monthly states (proposal), over all backups of the library in
  the folder whatever device tag they carry (`backup::prune_library`): a library used in turn on two
  computers gets a new device ID at each change (6.21), and each computer knows only its last ones. Left
  alone are backups of paired devices (they prune their own; the folder may be shared) as long as they
  are younger than 12 months or the newest of their device, and other libraries under a foreign tag. Of
  an unknown tag the newest also stays for a week.
- **Verification:** `PRAGMA integrity_check` on every backup; an error is shown in the app.
- **Target:** default `<library>/backups/`, freely selectable, with a notice that a backup on the
  same disk does not protect against disk failure. Unlike the database itself, a backup may live
  in a sync folder (a finished, closed file).
- **Attachments:** since they are immutable, they are only added, never copied again. A database
  backup without its attachments is incomplete.
- **Restoring in the app:** list of backups, "Restore this state"; the current state is backed up
  first. An automated test restores a backup.
- **Deletion and privacy:** backups contain permanently deleted documents and people (third-party
  data). Point this out on permanent deletion and offer to clean up older backups; the retention
  period is thus also the period after which deleted data is really gone.
- **Encryption:** not for the database for now (SQLCipher). With disk encryption turned on it
  adds little, and a lost key means all data is lost. Later optionally for backups in third-party
  folders (cloud).

#### Second backup location (implemented 21.12.2026, F25)

Goal: protection against disk failure. Backups live by default on the same disk as the library.
Design: `docs/superpowers/specs/2026-12-21-zweiter-sicherungsort-design.md` (with the discarded
alternatives: Git push, restic/rustic, a transaction log via Litestream or the SQLite session
extension).

**Implementation status** (`crates/weile-core/src/second.rs`, `src-tauri/src/second_backup.rs`,
`src/components/BackupSettings.tsx`):
- Setting `secondBackupDir` (written by the backend only, folder dialog). Not allowed: the local
  backup folder or anything inside it or inside the library.
- **Library ID** `libraryId` (UUID, created on open if missing). It is part of every backup;
  restoring an older backup without an ID keeps the current one.
- **Copying** after every backup, at startup and hourly, never in parallel and without holding the
  store lock: own backups that are missing in the second folder or differ in size are copied via
  `.tmp` + rename and verified (`integrity_check`); attachments are mirrored (only added). Backups
  without the own ID are neither copied nor deleted.
- **Clean-up** in the second folder with the same retention, restricted to the own library ID and the
  tags of this device (`backup::prune_matching`), so several libraries and devices can share one
  folder. Copies of this library with another tag or none go after 12 months; only the newest of a
  paired device stays.
- **Unreachable folder** (drive not mounted) is never created, otherwise the "second" copy would
  silently land on the local disk; attachment folders are created one level at a time, so a drive
  that disappears mid-copy is not recreated either. Error as a backup warning (the same message
  only once), caught up on the next run.
- **Order:** backups first, then clean-up, then attachments, so an attachment the sync client holds
  open does not stop the database copy. Partial copies (`weile-….db.tmp`, `attachments/**/*.tmp`)
  older than an hour are removed; younger ones may belong to another computer still copying.
- **Triggers:** after every backup (also before a move, switch or restore), at startup and hourly.
  A trigger during a run causes exactly one more run (e.g. after changing the folder). When
  switching to another library, the old library's backup "before switch" is copied in the
  background as well.
- **Folder check:** paths are resolved (symlinks) and compared without case on Windows and macOS;
  the second folder may not be inside the backup folder or library, nor the backup folder inside
  the second folder.
- **Create library from backup** clears machine-specific paths of the old computer (backup,
  export and agent import folder) and keeps the second backup location; if it fails, a folder the
  user chose is kept.
- **Stale:** no own copy newer than 3 days → warning in the backup view, and once a day as a
  backup warning.
- **Restoring on a new computer:** "Library location" → "Create library from backup …": choose a
  backup file and an empty folder; the backup is verified, stored as `weile.db`, `attachments/`
  next to the backup is copied (a notice if it is missing), then the app switches to it like
  "Open another library".
- Weile writes into the folder; uploading is the sync service's job. Whether it uploaded is not
  visible (OPEN_ITEMS 2b).

#### Attachments (implemented 13.12.2026, F23)

**Implementation status** (`crates/weile-core/src/attachments.rs`, `src-tauri/src/attachments.rs`,
`src/editor/attachments.tsx`, `src/lib/attachments.ts`):
- Storage as planned below: `<app-data>/attachments/<ab>/<sha256>.<extension>`, table
  `attachments` (migration 0006). Extension from the first file name (for "Open with …").
- **Accepting:** the frontend sends the content as raw bytes (`invoke` with `Uint8Array`), name
  and type as headers. There is no command that accepts a path. Largest file 512 MB (goes through
  memory as a whole). It is hashed and written to `attachments/.part` without the store lock
  (`PreparedFile`); under the lock it is only renamed and recorded (`Store::add_prepared`). The
  same goes for files from agents and mails. What a crash leaves there is deleted when the app opens the
  library (`Store::sweep_unfinished_attachments`), except files in use and those sync still needs.
- **Dropping:** `dragDropEnabled: false` on the window, so that HTML5 drop reaches the webview.
  In the text BlockNote handles it (`uploadFile`), next to the text the document view (at the
  end), outside a note the app (new note). Pasting from the clipboard also works in the editor.
- **Blocks:** BlockNote's `image`, `video`, `audio`; custom `pdf` (the system's embedded viewer),
  `textFile` (first 20 KB/200 lines) and `file` (card, replaces BlockNote's). Which block is
  decided by `fileBlockAccept` (the last match wins) or `fileKind` for new notes.
- **Display:** protocol `weile-file://localhost/<sha256>` (Windows:
  `http://weile-file.localhost/…`), its own thread, `Range` for audio/video (open ranges in 8 MB
  chunks), HTML only as text, response with its own CSP (`sandbox`). Allowed in the app CSP for
  `img`, `media`, `frame`, `connect`.
- **Opening in the associated program:** a copy in the temp folder (`weile-dateien/`), then
  `tauri-plugin-opener`; the storage itself stays unchanged.
- **Search:** file name and caption go into the search index and the start of text.
- **Deletion:** after documents are permanently deleted, `gc_attachments` removes files that no
  block and no version references any more (search for `attachment:<hash>` in `blocks.props` and
  `block_versions.props`).
- **Backups:** attachments are mirrored to `<backups>/attachments/` (only added). On restore,
  missing files are recovered from there. The mirror is never cleaned up: permanently deleted
  files stay there (open).
- **Anchor time** of new notes from files: EXIF `DateTimeOriginal` (with `OffsetTimeOriginal`,
  otherwise local time), otherwise the file's `lastModified`; the earliest. EXIF is read by
  `kamadak-exif` (JPEG, HEIF/HEIC, PNG, WebP, TIFF).
- **Export:** implemented since 13.12.2026, see 6.7.
- **Still open:** thumbnails, PDF full text, MCP (only sees the file name in the text).

#### Attachments – draft (images, PDFs)

- **Storage:** as files under `attachments/`, named after the SHA-256 of the content, not as a
  BLOB in SQLite. Table `attachments` (hash, original name, MIME type, size, import time); blocks
  only store the hash.
- **Why files:**
  - Immutable, content-addressed files fit the block history: old versions permanently reference
    the right content, and duplicates are stored only once.
  - The database stays small; backups stay fast (see above).
  - From about 100 KB, SQLite reads BLOBs from separate files faster than from the database
    (intern-v-extern-blob.html). Caution: measurement from 2011 with SQLite 3.7.8, reading only;
    photos and PDFs are usually above that.
  - Readable without the app; a folder of immutable files copes with sync services.
- **Attaching means copying,** not referencing the original file (which may be moved).
- **Order when saving:** write the file first, then the database entry. Orphaned files are
  removed by a clean-up run; a missing attachment is shown as such.
- **Deletion:** a file may only go once no version references it any more (not in the trash
  either). On SSDs physical removal is not guaranteed (as with `secure_delete`).
- **Display:** a custom protocol (e.g. `weile-file://<hash>`) that Rust resolves; the frontend
  gets no free file access. Hash names rule out path attacks via file names.
- **Later:** thumbnails as a cache (not in the backup), PDF text for FTS5, export to
  `attachments/` with relative links in the Markdown, MCP initially only shows name and type.
- **Unverified:** BlockNote ships image/file blocks with an upload callback (training knowledge).
- **Decisions on interaction (13.12.2026):**
  - Dropping files onto the timeline creates a new note; dropping into a note inserts them there.
  - Anchor time of the new note: the file's date – for photos the capture date (EXIF), otherwise
    the modification date.
  - Several files at once onto the timeline: one note with all of them, anchor time the earliest
    date.
  - Displayed directly: images, PDF, audio and video, text and code (shortened preview).
    Everything else as a file card (name, size); clicking opens the file in the associated
    program.

### 6.12 Rename to "Weile" (13.12.2026, F12)

- Product name and identifier: `Weile`, `io.github.pwoehrl.weile` (previously `context`,
  `io.github.pwoehrl.context`). Reason: distribution is planned, "context" is generic and
  collides with ConTeXt on Linux. International distribution → English UI (F24).
- The identifier determines the app's folders. Until 14.12.2026 Weile took over the library of
  the former app on first start (`library::adopt_previous_app`); removed with 6.13.
- Deliberately unchanged at the time, followed up with 6.13: database, lock and backup file
  names, attachment protocol, Rust crates.
- **Executable** is called `weile` since 13.12.2026 (`[[bin]]` in `src-tauri/Cargo.toml`,
  `mainBinaryName` in `tauri.conf.json`), previously `context-app`. On Linux this is the sender of
  notifications and the command in the `.deb` (`/usr/bin/weile`). Autostart entries point to the
  current executable again after a start (see OPEN_ITEMS.md 4c).
- **Renamed:** window, tray, dialogs, notifications, export folder (`weile-export-…`), vCard file
  (`weile-personen-…`), MCP server name (`weile`; an agent already registered under the name
  `context` keeps working, the name is only a local alias).
- **Logo** (F12): a dot on a time line with two rings ("close in time"), white on the accent
  colour, the dot warm yellow ("the moment"). Source `src-tauri/icons/source.svg`, all sizes via
  `npx tauri icon src-tauri/icons/source.svg -o src-tauri/icons` (without android/ios).
- **macOS menu bar** (F10): monochrome template icon `src-tauri/icons/tray-template.svg`,
  rendered as a 44×44 PNG `tray-template.png` (line, one ring, dot); macOS tints it light/dark.
  Windows and Linux show the coloured app icon in the tray.

### 6.13 Domain weile.io, complete rename (14.12.2026)

There was no production installation yet; so everything was renamed, without taking over old
data.

- **Identifier** `io.weile.desktop` (previously `io.github.pwoehrl.weile`), formed from the
  reversed domain. Not `io.weile.app`: the Tauri CLI warns about identifiers ending in `.app`,
  because on macOS that is the extension of the app bundle (training knowledge, not checked in the
  source). `desktop` leaves room for a later phone app (F11) with its own identifier.
- **Publisher** `Weile`, **homepage** `https://weile.io` (`bundle` in `tauri.conf.json`). Without
  this, Tauri uses the second segment of the identifier as publisher (manufacturer in the Windows
  installer, maintainer in the `.deb`, according to a doc comment in `tauri-utils` 2.11.0) – so far
  "github".
- **Package metadata** (`tauri.conf.json` → `bundle`): copyright `© 2026 Philipp Wöhrl` (the copyright holder, as in the README), category
  `Productivity`, short and long description in English (international distribution, F24). The
  maintainer in the `.deb` comes from `authors` in `src-tauri/Cargo.toml`:
  `Weile <contact@weile.io>`.
- **Library files:** `weile.db`, `weile.lock`, backups `weile-YYYY-MM-DD_hhmmssZ-….db`.
- **Code:** crates `weile-core`, `weile-mcp`, `weile-app` (folders `crates/weile-*`), npm package
  `weile`, CI artifacts `weile-<environment>-<OS>`, attachment protocol `weile-file://`, frontend interface
  `WeileApi`, MCP server `WeileServer`, CSS prefix `wl-` (previously `ctx-`), document links in
  the agents' Markdown `[[Title]](weile:ID)`.
- **No more takeover** of old folders (`adopt_previous_app` removed). To keep using a development
  library: "Library location" → "Open another library" does not work, because `weile.db` is
  expected there; rename `context.db` (+ `-wal`/`-shm`) to `weile.db` by hand and then open the
  folder.
- **Kept:** the domain term "context" (`ContextSidebar`, `context_around`, `contextWindow`),
  context menu (`ContextMenu`), "Model Context Protocol".
- **Repository** `weile-io/weile` (previously `pwoehrl/context`, moved on 14.12.2026).

### 6.14 Two UI languages (15.12.2026, F24)

- **Approach (gettext style):** the German text in the code stays the key. Frontend: `t(key,
  params)`, `tn(n, one, many)` for plurals and `tj(key, parts)` for React elements as placeholders
  (`src/i18n/index.ts`); English in `src/i18n/en.ts`. German needs no table, so a missing English
  entry falls back to German. A test scans all `t`/`tn`/`tj` calls in `src/` and fails on missing
  entries or mismatched placeholders. Rust: `weile_core::tr!("Deutsch {x}", "English {x}")`, like
  `format!`, next to each other in the code.
- **Why no translation library:** two languages, no translators, and a key that is the readable
  German text keeps the code as readable as before. Switch to a library (with ICU plurals) once a
  third language comes.
- **Language state:** the frontend keeps it in a module variable with `useSyncExternalStore`
  (`App` and `DocWindow` re-render on change). Rust keeps it in a process-wide atomic
  (`i18n::set_lang`), set at startup from `language.json` before the first dialog and on every
  change; `i18n::with_lang` overrides it for one thread (MCP, tests).
- **System language:** `sys-locale` in Rust, `navigator.language` in the browser preview.
- **Agents stay English** so tool descriptions can remain fixed `rmcp` attributes and agents get
  the same text on every machine.

### 6.15 Environments DEV, TEST, PROD (16.12.2026)

- **Why:** until now a development build and an installed app used the same identifier, so the
  same library, settings and single-instance lock: `tauri dev` worked on the real notes, and while
  the installed app ran, a second start only brought that app to the front.
- **Separated by identifier**, not by a sub-folder: Tauri derives `app_data_dir` and
  `app_config_dir` from it, and the single-instance plugin its lock (D-Bus name on Linux, socket
  name on macOS; checked in the sources of `tauri` 2.13.0 and `tauri-plugin-single-instance`
  2.5.5). TEST `io.weile.desktop.test` (`tauri.conf.json`, name "Weile Test", executable
  `weile-test`, so the `.deb` packages do not collide), PROD `io.weile.desktop`
  (`tauri.prod.conf.json`, merged with `--config`), DEV `io.weile.desktop.dev`.
- **PROD only when asked for:** the base configuration is TEST, so a local `tauri build` and the
  binary it produces never use the real folders; only the release path passes the PROD file.
- **DEV is automatic:** every debug build rewrites the identifier at startup
  (`env::configure` on `tauri::Context`, before the builder), so a forgotten flag can never reach
  the real library. TEST and PROD are chosen at build time (Bundle workflow input, default TEST).
- **Identifier in 6.13** (`io.weile.desktop`) is the PROD identifier.
- **Visible:** window title and tray tooltip "Weile (DEV)" / "Weile (TEST)"; the library path in
  the settings shows the folder.
- **Agent port** defaults to 47321 / 47322 / 47323 (PROD / TEST / DEV), so the MCP servers can run
  side by side; the settings hint shows the default of the running environment.
- **Not separated:** the system-wide quick-note shortcut (`Ctrl/⌘+Alt+N`) can only belong to one
  running app; the second shows "not available" in the settings and can be given another shortcut.
- **Existing data:** libraries created with earlier development builds live under the PROD
  identifier and are opened by the PROD app; DEV starts with an empty library.

### 6.16 Topics (16.12.2026)

- **Model:** `documents.kind` (`note` | `topic`, migration 0008, also in `document_versions`, so
  the history shows conversions). A topic is an ordinary document: blocks, history, tasks,
  links, tags and export work unchanged. `anchor_at` stays set but is not shown and not used for
  ordering; converting back restores the note at its old time.
- **Kept out of the timeline:** `list_documents` and `near` return notes only;
  `list_all_documents` (export) returns both. `search` and `suggest_documents` put topics first.
- **`list_topics`:** topics with the number of distinct non-deleted *notes* linking to them and
  the latest of their anchor times; ordered by max(updated_at, latest mention). The sidebar of a
  topic is built from backlinks, split by kind.
- **Creating:** `create_topic(title)` (title trimmed). The rule "an empty new document is
  discarded" applies to topics too; a named topic stays even without content, because creating one
  from `@` must leave a link target.
- **`set_kind`:** refused for trashed documents, no-op for the same kind, otherwise a new version.
- **MCP:** `list_topics` (private topics hidden like private notes); `read_note` and
  `context_around` print "topic (no anchor time)" instead of a time.

- **Text of `@` links (17.12.2026):** the core writes linked documents into the derived text
  (task texts, start of text, search) as `@Title`, like people as `@Name`; a note without a title
  as `@2026-12-16 19:40` (its point in time in its own zone, deliberately independent of the UI
  language because the text is stored), a topic without a name not at all. Renaming, a new point
  in time, switching note/topic, trash and restore of the target re-index the linking documents
  (`reindex_linking`); `DERIVED_VERSION` 3 re-indexes existing libraries once.

### 6.17 Graph (17.12.2026, unreleased)

- **What:** a graph of notes, topics, tags and people, similar to Obsidian's graph view: a global
  "Graph" tab and a local graph at the top of the context sidebar.
- **Core:** `Store::graph()` (`crates/weile-core/src/graph.rs`, command `graph`) returns in one
  call the metadata of all non-deleted documents, the non-deleted people and three lists of pairs:
  distinct links (no self-links, no links to or from the trash), tags per document and mentions per
  document. No new table or migration: everything comes from `links`, `tags` and `mentions`.
- **Frontend:** `src/lib/graph.ts` turns this into nodes and edges (`buildGraph`, filters for tags,
  people, topics and unconnected documents; a link in both directions counts once),
  `neighborhood` (BFS to depth 1 or 2, at most 120 nodes, the nearest in time first) and
  `timeTicks`. `src/components/GraphCanvas.tsx` lays it out with **d3-force** 3.0.1 (ISC, with
  d3-dispatch, d3-quadtree and d3-timer, all ISC) and draws on a `<canvas>`: pan, wheel zoom,
  dragging nodes, hover, click to open.
- **Time axis (optional):** a strong `forceX` pulls notes to the x position of their anchor time;
  topics, tags and people have no time and are only held loosely. Date lines at the bottom.
- **Why canvas and d3-force:** SVG with one element per node gets slow with thousands of nodes;
  writing a force layout ourselves is not worth it. d3-force is small and has no dependencies
  beyond the three d3 modules above. Alternatives considered: a graph library with its own
  renderer (larger, more styling to fight). *Performance with large libraries is not measured.*
- **Accessibility:** the canvas is one `role="img"` with a count; the actual way in for keyboards
  and screen readers is the search with its list of hits. Node kinds differ in **shape**, not only
  colour (circle, rounded square, diamond, ring).
- **Settings:** `graphView` (filters, time axis) and `graphLocal` (open, depth, time axis).
  The local graph starts collapsed; while collapsed it neither queries `graph` nor mounts the
  canvas or the simulation.

### 6.18 Unlinked mentions (17.12.2026, unreleased)

- **What:** names of people that appear as plain text in a document without an `@` mention,
  similar to Obsidian's "unlinked mentions". Answers the feedback "mentioning people is
  cumbersome" (OPEN_ITEMS.md 0.8) from the other side: write the name, link it afterwards.
- **Matching** (`src/lib/unlinked.ts`, frontend only, no core change):
  - full name `first last` without a prefix such as „Dr.“, case-insensitive, any whitespace
    between the words;
  - the nickname from the contact data (from 3 characters), case-insensitive;
  - the first name alone (from 3 characters, case-sensitive) only if no other person has the
    same first name (compared folded, like the people search); shown as "first name only".
  - Whole words only (Unicode letters and digits as boundaries: „Annabell“ is not „Anna“).
    Longer names claim their text first, so „Anna Berger“ does not also count as „Anna“, also
    when Anna is already mentioned.
  - Only within one text piece (not across a change of formatting), not in links, not in code
    blocks; table cells are searched.
- **One mention per document is enough:** the links between documents and people are per
  document (`mentions`), so people already mentioned are not suggested again, even if their
  name appears several more times.
- **Sidebar of a note or topic** ("In the text, but not linked"): computed from the saved state
  after every save. "Link" turns the *first* occurrence into a `personMention` through the open
  editor (`Editor` `editRef`, then saved at once), so it is an ordinary user edit with history.
  The mention then shows the display name: „Anna“ becomes „Anna Berger“ in the text. "Hide"
  stores the person per document in the shared setting `unlinkedHidden:<document>:<person>` (6.21i). Not offered in the trash, the
  history view or the second column.
- **Person page** ("Name in the text, not linked"): candidates from the full-text search for
  each name form, at most 40 documents (newest first) loaded and checked with the same rules;
  hidden pairs are left out. Clicking opens the document; linking happens in its sidebar. Not
  linked from the person page itself, because that would change documents that are not open
  (and could be open in another window).

### 6.19 Calendar subscriptions (17.12.2026, unreleased)

- **What:** subscribe to calendars by their ICS address (Google "secret address in iCal format",
  Outlook "publish calendar", Apple/Nextcloud CalDAV export links; `webcal://` becomes
  `https://`). Read-only: Weile never writes to a calendar. Events appear faint in the timeline
  and in a note's sidebar; a click creates a note for the event. Notes are never created
  automatically.
- **Fetching** (`src-tauri/src/calendar.rs`): `reqwest` with rustls, certificates from the
  operating system (`rustls-platform-verifier`), system proxy, gzip. At start and then every
  30 minutes in a background thread, plus "Fetch now" in Settings. 30 s timeout, at most 20 MB,
  the body must start with `BEGIN:VCALENDAR` (otherwise the error says the address probably
  leads to a sign-in page). Error messages never contain the address.
  - **TLS backend:** `aws-lc-rs` (rustls' default), not `ring`: rustls marks `ring` as
    deprecated from 0.23.48 on because it lacks post-quantum key exchange. `aws-lc-sys` is
    built with its prebuilt NASM objects on Windows, so no extra tool is needed there. That
    the Windows and macOS CI builds really work is not verified yet (OPEN_ITEMS 2h).
- **Parsing** (`crates/weile-core/src/ical.rs`, own code, no crate): a deliberate subset of
  RFC 5545 — see the module comment for the list. Recurrences are expanded into single events
  within a window of 366 days back and 183 days ahead (at most 5000 per calendar).
  Unsupported rules (`FREQ=HOURLY`, `BYWEEKNO`, …) keep only the first occurrence and add a
  warning, which Settings shows.
  - **Time zones:** IANA names directly; Windows names from Outlook („W. Europe Standard
    Time“) through a table taken from the CLDR mapping (an excerpt of the common zones, from
    training knowledge, not generated from the CLDR file); display names like „(UTC+01:00)
    Amsterdam, Berlin, …“ through the city; `VTIMEZONE` blocks themselves are not evaluated.
    Unknown zones count as local time and add a warning.
- **Storage** (migration `0011_calendars.sql`, schema 11): `calendars` (name, URL, last fetch,
  error, warnings), `calendar_events` (one row per occurrence, key calendar + UID + original
  start; replaced as a whole on every successful fetch, kept on errors) and `event_notes`
  (which note belongs to which occurrence; deleted with the note or the calendar).
  A moved occurrence of a series keeps its key; a moved single event (same UID) too.
- **Note from an event** (`src/components/EventNoteDialog.tsx`): title = event title, point in
  time = start, text = "Attendees: " with mentions, "Location: …". Attendees are matched to
  people by email first, then by name („Huber, Sepp“ is tried both ways). Unknown attendees are
  offered unticked; ticked ones become people with their email (label "Work"). Your own
  addresses (shared setting `calendar.myEmails:<address>`, 6.21i, any number) are left out entirely. The event's
  description is **not** copied: it often holds dial-in links and PINs.
- **Privacy:** the ICS address is a secret (whoever has it can read the calendar). It is stored
  in plain text in the library database (like everything else there) and shown shortened
  (`https://host/…`). Event texts stay local; agents (MCP) have no access to calendars.

### 6.20 Mail inbox (19.12.2026, unreleased, F11)

- **What:** the user sends mails (from a phone or anywhere) to a mailbox of their own; Weile
  fetches them by IMAP and makes every mail from an allowed sender a note. Chosen over Threema
  (the Gateway delivers incoming messages to a callback URL, so Weile would need a public
  server, plus paid credits), Signal (no bot API; an unofficial client such as presage would
  have to link to the user's account as a device and so see all their chats, and breaks when
  Signal changes its protocol) and Telegram (bot chats are not end-to-end encrypted). The
  inbox folder through a sync service (the previous favourite in F11) stays open; mail was
  preferred by the user.
- **Crate `crates/weile-mail`** (without Tauri, tested with `cargo test`):
  - `config`: settings `mailInbox` (`enabled`, `host`, `port` = 993, `username`,
    `allowedSenders`) and `mailInboxStatus` (last check, error, notes created, up to 20 mails
    not imported with sender and reason). Turning it on needs host, username, at least one
    allowed sender and a stored password; otherwise every mail would become a note.
  - `imap`: implicit TLS only (RFC 8314, port 993; no STARTTLS, so no downgrade), `async-imap`
    on Tokio, `tokio-rustls` with `aws-lc-rs` and `rustls-platform-verifier` (certificates from
    the operating system, like the calendar fetch). 60 s timeout per step. Messages are read with
    `BODY.PEEK` (not marked as read). After the import a mail is moved to `Weile-Imported`,
    a mail that is not imported to `Weile-Rejected`; nothing is ever deleted. `UID MOVE` where
    the server has `MOVE`, otherwise `UID COPY` + `\Deleted` + `UID EXPUNGE` (plain `EXPUNGE`
    without `UIDPLUS`). Servers that allow folders only below the inbox (Dovecot with the
    `INBOX.` namespace) get `INBOX.Weile-Imported`; the delimiter comes from `LIST "" ""`.
    Fixed English folder names, so that a change of UI language does not create new folders.
  - `process`: one check. First only headers, size and arrival time of all mails in the inbox
    (oldest first, at most 50 per check); the decision needs no body, so a mail from an unknown
    sender is never downloaded in full. A mail is imported when every `From` address is allowed,
    no `Authentication-Results` header says `dmarc=fail`, and it is at most 50 MB. The decision
    is repeated on the full mail.
  - `parse` (`mail-parser`): subject, text parts (HTML converted to text when there is no plain
    text), attachments with name and type (a name is made up when missing). The signature after
    `-- ` and phone footers such as „Von meinem iPhone gesendet“ at the end are removed.
  - `note`: title = subject; text through the same Markdown import as agents (`weile-mcp`), so
    `#tag`, lists and `- [ ]` tasks work, but **without** links to documents or people: a mail
    must not point into the library. Then one block per attachment, last an italic paragraph
    „Per Mail von Name <address>“ with the tag `#mail`. Anchor time = `Date` of the mail,
    otherwise the arrival on the server, otherwise now; a `Date` more than 10 minutes in the
    future or before 1990 counts as wrong. Notes from mail are **not** marked as agent content
    (they are the user's own words), but the closing paragraph tells agents that the text came
    from outside.
- **No duplicates** (migration `0012_mail_inbox.sql`, schema 12): `mail_imports` stores the
  SHA-256 of the Message-ID (without one: of the header) and the note. If the move after an
  import fails, the next check finds the key and only moves the mail. Only a hash is stored, so
  that nothing readable about the mail remains after the note is deleted for good. The key is
  computed once, from the header, and passed on to the note.
- **App** (`src-tauri/src/mail.rs`, desktop only): check 10 s after start, then every 5 minutes,
  plus "Fetch now"; one check at a time (an async mutex), because two at once could create the
  same note twice. The password lives in the system keychain (`keyring` 3: macOS Keychain,
  Windows Credential Manager, Secret Service over D-Bus in pure Rust on Linux), service
  `<app identifier>.mail-inbox` (DEV/TEST separate), account `user@host:port`; never in the
  database or a backup. Changing account or server deletes the old entry. Keychain calls run on
  the blocking pool. `set_setting` refuses `mailInbox` and `mailInboxStatus`; they change only
  through the `mail_inbox_*` commands, which normalise and check them. New notes are announced
  with `documents-changed`, so the timeline reloads.
- **With paired devices** the devices know of each other who fetches, and one can take over; see 6.21i.
- **UI** (`src/components/MailSettings.tsx`, Settings → Mail inbox): server, port, username,
  password (empty field; the placeholder says whether one is stored), allowed senders (one per
  line), on/off, "Test connection" (logs in and counts the inbox, imports nothing), "Fetch now",
  "Remove" (settings and password; notes and `mail_imports` stay). Status of the last check with
  the mails not imported and why.
- **Risks that stay:** `From` can be forged. The allowlist only keeps out mail that does not
  even try; the DMARC check only helps when the receiving server adds `Authentication-Results`
  and the sender's domain publishes DMARC. A forged mail becomes a note like any other, and an
  agent reading it could follow instructions in it (prompt injection, as in 6.9); the closing
  paragraph and `#mail` make the origin visible. The mail sits unencrypted at the provider until
  it is fetched, and stays there afterwards in `Weile-Imported`.

### 6.21 Sync between devices (stage 1: foundation, 21.12.2026, unreleased)

Nothing visible changes yet and sync cannot be used. Stage 1 only prepares the data so that
versions can later be exchanged between devices. Design:
[docs/superpowers/specs/2026-12-21-sync-design.md](superpowers/specs/2026-12-21-sync-design.md),
plan: [docs/superpowers/plans/2026-12-21-sync-etappe-1-fundament.md](superpowers/plans/2026-12-21-sync-etappe-1-fundament.md).

- **Where:** module `weile_core::sync`: `clock` (hybrid logical clock), `device` (device ID,
  `open_library_store`), `log` (`ChangeEntry`, `ChangeKind`), `stamp` (`Stamper`, `Store::with_device`);
  migration `0016_sync_foundation.sql`.
- **Device ID (per library since 3b, decision R12):** the change log is identified by
  (device ID, `seq`), so two diverged states must never write under one ID. Two places decide
  together. `<app_config_dir>/device.json` lists per `libraryId` the IDs this installation has used,
  each with the highest own `seq` seen (high-water mark, never falls):
  `{"deviceId": "<last used>", "formerIds": [...], "libraries": {"<libraryId>": [{"id": "…", "seq": 1234}]}}`
  (both levels ordered by last use; at most 20 IDs per library, 200 libraries). The library remembers
  the ID it last ran with (setting `lastDevice`, in `LIBRARY_SETTINGS`, not writable from the UI, left
  out of join snapshots; it travels with every other copy of the file).
  `device::open_library_store` is the only place that decides on opening: the library keeps its ID if
  `device.json` lists it for this library and the library is not behind the mark; otherwise it gets a
  new one and leaves the sync group, because its peers know another. No other listed ID is tried. So an
  older copy, a folder from another computer and a library made from a backup (`lastDevice` is
  emptied there) get their own ID, while moving or visiting another library changes nothing.
  Restore and join always take a new ID (`device::assign_new`). A new ID goes to `device.json` first,
  then into the library together with deleting the peers; a crash in between ends in another new ID.
  `device::record` writes the mark on opening, before every switch, restore or join, on exit and
  with the daily backup, not on every edit. After a crash it may lag behind; then the session pause
  "behind its own history" is the safety net. A library without a `libraryId` gets one while opening.
  A `device.json` from before `libraries` hands its ID to the first library opened, which keeps its
  peers; every later one gets its own. If the file cannot be read, or a new ID cannot be saved, the
  store stays without a device (`device_id() == ""`); an unreadable file is never overwritten, and a
  library made from a backup is then not opened and its folder is cleaned up. Unusable content is replaced on opening.
  Backups made while opening already carry the device tag; pruning covers the tags of all IDs listed
  for the library and of `formerIds` (`device::known_ids`, `Store::device_tags`), and in the local folder also those of nobody
  known (6.11).
- **Settings:** every key is in exactly one of `library::DEVICE_SETTINGS`, `SHARED_SETTINGS`
  (synced since stage 5, 6.21i) and `LIBRARY_SETTINGS`. The tests in
  `src-tauri/src/setting_keys.rs` read the sources of all crates, the app and the front end and
  fail for an unclassified key.
- **Stamping:** the five write paths (`write_block_version`, `write_structure_version`,
  `write_document_version`, `people::write_version`, `create_topic`) stamp through the `Stamper`
  in the `Store`: `uid` (UUIDv7), `origin_device`, `hlc`, `rev`, `bases`, plus a log entry.
  `Store::changes_since` and `Store::version_vector` read the log.
- **Rules:**
  - HLC `(wall_ms << 16) | counter`; ties are broken by `origin_device`. A new version always gets
    a higher HLC than every existing one, also after the system clock jumped back or a backup was
    restored. `Clock::observe` does not yet guard against implausible remote values (later stage).
  - `seq` is strictly increasing per device; gaps are allowed and a value is never reused, not
    even after a purge (`sync_seq` keeps the high-water mark, the purge removes only log entries).
    Exception: restoring a backup brings back the backup's lower `sync_seq`. By design (spec
    section 9) a restore takes the device out of the sync group (stage 3), so this is harmless.
  - Own versions are still coalesced within 30 s: `rev + 1` and a new, higher `seq` (same `uid`).
    Foreign versions (`origin_device` ≠ own device) are never coalesced.
  - Existing data: `uid` is a random 32-character hex string, `origin_device = ''`, HLC
    `last_edit << 16`, `bases` the previous version of the same object, `rev` 1; `seq` is
    back-filled in the order `(hlc, kind, version_id)`. `with_device` assigns unassigned versions
    to the device. A database copied to another device keeps the device of existing versions;
    new ones get the new device.
- **`kind`** in the log is exactly `block`, `structure`, `document`, `person` or `deletion`
  (`deletion` since stage 2; stage 3a adds six more, see 6.21b).

### 6.21a Sync between devices (stage 2: merging without a network, 21.12.2026, unreleased)

Still nothing visible: no UI, no MCP tool, no export change, no transport. Two or three stores of
the same library exchange change packages (in tests through files) and show the same state
afterwards, with conflict marks, trash and delete rules, digests and property tests. Plan:
[docs/superpowers/plans/2026-12-21-sync-etappe-2-zusammenfuehren.md](superpowers/plans/2026-12-21-sync-etappe-2-zusammenfuehren.md),
design: the spec above (sections 2, 3, 4.1–4.7, 4.9, 4.12, 7, 12).

- **Where:** `weile_core::sync`: `dag` (heads, common base), `fields` (field-wise merge by origin),
  `edit` (which heads an edit or a choice replaces), `basis` (saves that say which state they
  started from), `tree` (structure merge), `materialize` (current state as a function of the versions), `record`
  (read and store foreign versions), `package` (`ChangePackage`, `export_changes`,
  `import_changes`, `ImportReport`), `held` (empty new notes), `conflicts` (`sync_conflicts`,
  `resolve_conflict`), `deletion` (tombstones, deletion questions, `wanted_objects`,
  `export_objects`), `digest` (check values). Tests: `tests/sync_exchange.rs`,
  `tests/sync_deletion.rs`, `tests/sync_open_editor.rs` (open conflicts), `tests/sync_property.rs`.
- **Heads, no stored merge result:** every object (block, block order of a document, document
  metadata, person) has a version graph through `bases`. A version is superseded if another
  version of the same object names `[uid, r]` with `r ≥ rev` in its `bases`; the heads are the
  non-superseded versions. The current state is a deterministic function of the versions present:
  from the heads it is merged field by field by origin (below) or, against their common base, as a tree.
  Merging writes **no** new version; the next local edit names all heads as `bases`, or, while a
  conflict is open, only those it is about (stage 4, `edit`, below). Reason: if both devices stored a merge version, two different ones would arise that
  would have to be merged again (ping-pong). Causality only through `bases`, never through HLC or
  `seq`; the order between versions is `(hlc, origin_device, uid)`.
- **Fields by origin (`fields`, stage 4):** type, `content` and every `props` key of a block, and every field of a
  document or person, are merged separately. What counts is which version introduced a value (its *claim*), not
  which head stores it. For a version and a field: (1) without bases, or if a base is missing here, it claims the
  field; (2) otherwise it collects the claims of its bases, without those whose version is an ancestor of another
  one (a reference to an older revision does not count, as for heads); (3) if all of these have its value, it passes
  them on (not touched); (4) if they are contested and it holds the value that wins anyway, it supersedes them but
  keeps the winning claim's place in the order; (5) otherwise the claim is its own. A block deletion carries no
  claims. For a version that also has a live base ("keep") its deleted bases do not count at all, not even as
  ancestors (`ended_deletions`): what the deletion knew is not replaced by typing on. A version whose bases are all
  deletions (undo, retyping) claims every field itself. So deleting and undoing on one
  device while the other edits the block unseen ends in a marked conflict where the values differ.
  Merging does (2) over the heads: one value → that one; several → the latest claim wins and a conflict is marked
  (target: the block). `winner_uid` and `other_uids` name **heads** carrying the claims, not the claiming versions: a
  head can be picked and can be the base of the next edit. Only versions back to the point all heads share are read.
  References that close a cycle (a version later named one that knew its older revision) count as missing bases.
- **A block as a whole (`Origins::merge`, stage 4):** type and content must fit each other, or the editor cannot load the
  block (a table with the text of a paragraph). `blocks::fits` says what each block type holds: inline content, plain
  text (code), a table or nothing. If the result merged by field, or anything a choice would give, does not fit, the block counts as
  one field: the same rules (1) to (5) on all fields together, the latest open version wins exactly as it is, and
  every other one can be picked exactly as its author saw it. Text that fits both types (paragraph and heading, list, task or code)
  is still merged by field, without a conflict. A combination that stands in one of the heads always counts as
  fitting: somebody wrote it, for example in a block type this version does not know. File name, address and caption count
  as content of a file block, otherwise they would vanish unseen in a paragraph. The decision depends only on the versions
  present, so all devices make the same one.
  While a block counts as a whole, an edit replaces the heads that hold exactly the version shown. If the input would not be shown
  afterwards or a new version would not fit (the tag that caused the conflict is removed, and the other device's code block
  would fit again), one version without `bases` enters the block anew. From an older state (`basis`), changes that do not
  fit the block's present type are contested, never put into it.
  A new block type goes into `BLOCK_CONTENT` in `blocks.rs`, `src/lib/blockContent.ts` and `testdata/block_content.json`; tests
  compare all three with the editor's schema and with what BlockNote really loads.
- **What an edit replaces and stores (`edit`, stage 4):** without a marked conflict one version names all heads,
  unless a base is missing here (`Origins::provisional`; after a cut-off package, or with just two devices after "keep",
  before the history is back): until it arrives its successor counts as having changed every
  field, and one version over all heads would store such a value for good.
  With one (or in that case), each changed field replaces the heads with an open claim to the **shown** value (`Origins::carriers`, as few
  as possible), and every such head gets its own version: it names only that head, takes the changed fields from the
  input and keeps the rest as stored there (`own_fields`), so it claims nothing else. Heads whose new versions would
  be equal share one that names them all (`distinct`; also for a choice, "keep", trash and restore). This settles
  nothing, because an untouched field passes on the claims of all of them, and without it the heads would double
  whenever two devices do the same beside a conflict. The other variants stay
  pickable, and merging gives exactly the input, because the new claims are the latest. Usually this is one version;
  two if one save changes fields from two variants. `deleted_at` is the exception: trash and restore go to all heads,
  otherwise a later edit of a head that disagrees would have to claim the state again and outrank a concurrent
  restore. `Object::edit` takes the heads **with revision** the input started from, so a caller can pass what an
  editor had seen. Several versions of one action may arrive separately; each is valid on its own.
- **Saving from a known state (`basis`, stage 4):** `save_document_from`, `set_title_from` and `update_person_from` take
  a **mark** per object: the heads the caller had seen, from `document_heads`/`person_heads`. It is opaque to the
  caller; the format is that of `bases`, `[["uid", rev], …]`. If the mark equals the current heads, the save is the same
  as without one. Otherwise only the fields that differ between `before` (what the editor showed) and the input count,
  each on its own: already so → nothing; still as shown → an ordinary edit of the current heads; otherwise
  *contested* → a version that names only what the mark names, with the revisions from the mark, stores what those
  versions store now and takes only this field from the input. It is concurrent to everything unseen, so merging marks
  a conflict that the input wins. If one save has both kinds, neither is coalesced. Blocks not listed in
  `edited`/`removed` are never written or deleted, and the order only if `structure` is given.
  - *Taken back there* (blocks and people): a field that reads as shown is contested all the same if a version the
    mark does not know entered that value (`Origins::entered_by_others`), for example a tick set and removed on the
    other device while this editor ticked too. The input wins and the removal stays selectable. Without a paired
    device, versions of this device do not count: they are the same person in another window, and the edit simply
    replaces them. Those of a formerly paired device still count. Known limit: not for a document's title, because its
    contested case needs a version without `bases` more often, which would claim the date.
    Sequence: B shows the title "eins"; A sets "T", B receives it and enters "T" too (nothing written, B keeps its old
    pair); A sets "eins" again, B receives it; B saves "T!" from the old pair. "T!" wins on both devices, without a row. With
    the returned pair of title and mark, "eins" stays selectable, so a title field should always adopt it.
    Second limit, for blocks and people too: an own save in between includes what lies below it. A ticks and unticks, B
    receives both and saves only its text, then ticks: the tick replaces the removal without a row. The same happens to
    a text (A changes and restores it, B saves only its tick, then types) and on one device, if a second window makes
    the changes instead of A. The value that vanishes always equals what the editor had shown.
  - *Already so, but in the same save:* if a field is contested, the new version also takes the changed fields that
    already read as the input. Otherwise they would hang on the other device's version alone and go with it.
    Known limit: an ordinary edit cannot claim a value that already stood there. A block is
    unticked and open on B; A ticks, B receives it and saves "von B" and the tick together; A unticks before seeing
    that. Both devices then show "von B" unticked, without a row.
  - *Deletion:* names only what was seen; an unseen variant keeps the block alive (row `deleted`). An edit of a block
    deleted there brings it back. A real change (not an `edited` entry that equals its `before`) also brings back a note
    trashed there, unless `SaveBase::meta` knew that trash version.
  - *`saved`:* the marks for the next save if the editor keeps its own content. An own version written over unseen heads
    has a third element, `["uid", rev, true]`: it also contains what the editor has not seen, so it counts only for
    fields where it holds the shown value and is never the base of a deletion. Otherwise typing on would silently
    replace the unseen text.
  - *Mark and content are one pair:* the mark and what the editor showed (`before`, for a title or a person the old
    value, for the order the order it started from) describe the same state and are only ever replaced together. An old
    mark with a newer `before` describes a state that never existed, and an input can then be lost without a row.
    If nothing had to be written because a block already read as sent, `saved` names it only if its mark was the current
    one. Otherwise it is missing and keeps mark **and** `before`; the next save sends that change again together with the
    new one. Naming it with the current mark anyway was tried and lost inputs: both devices tick, the other one unticks,
    typing here then dropped this tick; and deleting the block removed a version the editor had never seen. A removed
    block that is missing in `saved` was already gone: it keeps its mark and gets `before: null`, so inserting it again
    (undo) counts as an input. `src/lib/editBase.ts` builds and replaces these pairs. `set_title_from` and `update_person_from` return the
    current content with its mark: take both or neither, also when nothing was written.
  - *Commands:* `save_document`, `set_title` and `update_person` take an optional `base`; without it they behave as
    before. `get_document` and `get_person` read content and marks under one lock. Marks never come alone:
    `set_title`/`update_person` return them with the title or the person, and `merged` contains the title that belongs
    to `heads.meta`. The in-memory API follows the visible rules per field (`src/api/memoryMarks.ts`), without a version
    graph; `testing.foreignEdit` acts as another device, `testing.conflicts` lists what stayed selectable,
    `testing.failNextSave` makes one save fail. Conflicts and deletion questions follow the core's checks
    (`src/api/memoryReview.ts`); `testing.foreignPurge` asks one, `testing.decidedThere` settles both elsewhere.
  - *A version named by the mark is missing here* (cut-off package): the new version names it anyway and stores the
    current state with the input. Until the base arrives it claims every field, afterwards those that differ from it.
    That can give one conflict more, never a loss.
  - *An input is always shown:* this is checked after merging. The rules above miss it if a version the mark names was
    continued to exactly the input while a third variant wins, or if that version was deleted and the edit brings it back
    with a later value in a field where the input was already shown. Then the save is rolled back and repeated: for the
    blocks concerned it writes one version without `bases` instead, holding the current state with all changed fields.
    It claims every field as the latest and supersedes nothing, so everything else stays selectable. Its mark carries
    the third element, and typing on continues it. The same version is written if no version of the mark that carried
    the shown value is left; one that carries another value was seen as another variant of the conflict and is never
    superseded by typing. For a title, a first version puts the version shown back to the old title and the input
    builds on it, because a version without `bases` would also claim the date. An unreadable mark is still an error.
- **Deleting a block with an open conflict, and undo (`Object::undo`, stage 4):** the deletion names all heads, so it
  decides the conflict for all devices; if the other device answers "keep", only the variants stay that
  it wrote itself without knowing the deletion.
  Undo brings the conflict back: if only deletions are heads and the reinserted block equals what merging the live bases
  of one of them shows, one version per distinct result of a choice is written, each naming the deletions, the shown one
  last. The versions hold what choosing that head would give (`fields::chosen`), not what the head stores; otherwise a
  field that was not contested would become so. Anything else is a retype: one version, which decides. The same applies
  if a base is missing here or has another revision. The merge rule knows nothing of this.
- **After an update (`refresh_merged`):** `MERGE_RULE` is the number of the merge rules; the setting `merge_rule` holds
  the one the stored state was computed with. If it is missing or older, `Store::open` and `restore_backup` merge every
  object with more than one head again, in one transaction (0.15 s for 100,000 versions). Otherwise two devices
  could show different things until something new arrived. If it fails, it is rolled back and logged, the number is
  not stored, and the library opens anyway. Read-only connections never do this. **Raise the number
  whenever the same versions would give another state or other conflict rows.**
- **Coalescing with paired devices (`Origins::extendable`):** another device may already name the current revision
  and cannot see what a later one changed. With at least one row in `sync_peers`, an edit therefore only joins
  the last version if it changes every field that version claims, and the version still claims every changed field
  afterwards. This is a writing rule only; without peers it applies only beside other heads, where the version
  could otherwise lose its claim.
- **Block order (`tree`):** the ID tree of the heads is merged against the base. A block counts as
  "changed" if it is new, has a different parent, or is not in the longest common subsequence
  (LCS) of the sibling lists (base filtered to the same parent in the head, head filtered to the
  same parent in the base; on ties the lexicographically smallest sequence of base indexes).
  Moving a block therefore does not mark its neighbours as changed. Both move the same block →
  the higher version wins. Blocks that rule 4.2 keeps (edit beats delete) but that are in no
  structure head (the deleting side wrote the only head) are added as extra "orphan" sides: they
  take the structure version with the highest `order_key` that contained the block, sort before
  all real heads and never become the primary side. Orphan sides only **insert** nodes that are
  absent from the result, they never move nodes already in it. Order conflicts are not marked
  (nothing is lost). **An order begun anew (`dag::begun_anew`):** after "keep" a device may have texts but no structure
  version. It shows the blocks by ID, and its next save writes a structure version without bases. A head whose
  history starts later than another head's and shares no version with it was built on an order nobody entered: once the
  real history is there, it only inserts its new blocks, each behind its nearest previous sibling (`TreeSide::made_up`).
  Moves made meanwhile are lost, content never. If the real history never comes, it is the only start and counts as usual.
  Several heads of the later start are first merged with each other as usual, so what those devices already showed
  stays; the result is inserted as one side. Which start is earlier is decided by `valid_from` (synced, never changed by
  coalescing, unlike `hlc`). A note synced with only a title can also start twice; inserting then keeps both orders.
  Limits: `valid_from` is the clock of the writing device, so clocks that differ by more than the time between the two
  starts swap them (order only). If the connection drops again before the structure history has arrived, later edits
  can still rest on the made-up order, and the order can stay scrambled. That two starts of a titled note share no
  blocks is an assumption, not checked; shared blocks take the place they have in the earlier start.
- **Documents and people:** title, time, kind: per field the higher version wins; only a
  concurrently differently changed title (document) or data field (person) is marked.
  Trash against edit: a concurrent edit takes the document out of the trash (reported only in
  `ImportReport.restored_from_trash`).
- **Conflicts (`sync_conflicts`):** derived data, not transferred. `kind` is `edit` or `deleted`
  (block deleted on one side, edited on the other: the edit wins, the block stays).
  `FieldConflict.others` are all heads with an open claim to a value other than the winner's. `other_uids` offers
  each distinct result once (`offered`): of the heads whose choice would give the same, the one with the smallest
  `uid`. A choice also settles the heads that are not named.
  Resolving (`resolve_conflict`) writes ordinary versions. For a block one version names all heads; it is field-wise like the merge: the new version starts from the merged state of the live
  heads and takes only the fields that the picked version contests from it (ticking a task on one
  side and a text conflict on another: picking the other text keeps the tick). In a `deleted`
  conflict picking the delete writes a delete; picking the edit repeats every live head unchanged in a version
  that also names the deletions (`Object::keep`). The shown block stays the same, and if the live heads are
  contested among themselves, an `edit` row follows; until then `ConflictView.more` names the other live versions, because deleting would hit them too. For a title or person field every head with another
  open value gets a version with only that field changed (`Object::choose`), so conflicts about other fields stay.
- **Showing and answering (`review`, stage 4):** `conflict_views` gives each side exactly as choosing it would leave
  the block, title or person field, and names the fields that differ. `question_views` gives the open deletion questions.
  Both carry a fingerprint `seen`, and `resolve_shown_conflict` and `answer_shown_question` compare it in the transaction
  that writes. The conflict row alone is not enough: a coalesced version keeps its `uid` while its content changes. It covers
  the contents of all sides and, for blocks, the mark of all heads (beside a deletion not every head is a side, but deleting would
  hit it). If it differs, or if nothing is open any more, the answer fails with `Error::Settled` and nothing is written.
  Exception: "keep" needs only the same deletion, since it takes nothing away. A question does not name a device whose edits
  the deleting device demonstrably had, because one of its own versions covered by the deletion builds on them.
  **Trash:** a choice is an edit and would take the object out of the trash on all devices. So conflicts of trashed notes and
  persons are not listed or counted (`open_conflict_count`; `sync_conflicts` still has the rows), and choosing from an older
  view fails with `Error::Settled`. After restoring they are back.
- **Which device a change came from (`last_foreign_device`, stage 4):** the caller passes the marks from before it took the
  change over, only for what became different. Every version these marks do not contain is new; the newest one from another device
  names it, and if there is none, the change was made on this device. The newest version of the object would be wrong: it is
  often the user's own save. For a block the window did not have, versions that one of this device's own builds on do not
  count: it may be back after a deletion that was undone here. The price: a new block from elsewhere that was also edited
  here in another window, before this one took it over, reads as a change from another window.
- **Packages (`package`):** `ChangePackage {format, schema_version, library_id, from_device,
  covers, entries}`; `covers` is the version vector the sender covers with it (also for held
  entries). `export_changes(known, limit)` takes log entries after the vector, by `seq` per device
  and by `hlc` between devices, so that a cut-off package never brings a version before its bases (only a base
  coalesced later comes after them); foreign entries keep `(origin_device, seq)` of the origin. `write_to` writes `<uuid>.json` through a temp file
  and rename. `import_changes` runs in one transaction and is idempotent: duplicates, a different
  order or a package cut off by `limit` (even between the block and the structure version of one
  save) give the same final state, because the state only depends on the versions present. The
  device `""` neither exports nor appears in packages. **Clock:** an entry with
  `wall_ms(hlc) > now + 1 day` makes the whole package fail (error naming the device, nothing is
  imported); up to one day is accepted and the own clock follows (`Stamper::observe`).
- **Empty new notes (`held`, rule 4.9):** a document that never had content (title, text, or a file
  block with a `url`, attachment or not) stays in `sync_held` and is not exported; only when it gets content are its versions logged again and
  become visible to the exchange. `discard_if_empty` (and the start-up sweep
  `discard_empty_documents`) only discards held notes: they were never exported and need no
  tombstone. A foreign note whose document version arrived before its blocks looks empty but is
  not held, so it stays.
- **Foreign structure versions** are checked on import: a structure with a duplicated block id
  (same check as a local save) makes the whole package fail.
- **Deletion (`deletion`):** permanent deletion (`purge`, `empty_trash`, `purge_person`, these now
  take `now`) leaves a **tombstone** in `sync_deletions` with the version vector `known` of the
  deleting device (ids only, no content). Versions covered by `known` are erased everywhere. If
  there are uncovered ones (an edit the deleting device never saw), nothing is erased and a
  **deletion question** arises (`purge_questions`): "purge" erases everywhere, "keep" lifts the
  tombstone. The first answer wins (smallest `(hlc, origin_device, uid)`); the state of a target is
  a function of all its deletion records. After a winning "keep" a device that had already erased
  fetches the object again: `wanted_objects` lists targets that are alive according to the
  records, have deletion records but no local versions, and `export_objects` answers.
  A version dropped on arrival while the target was deleted, or skipped by the package stream because
  the sender had erased it, may be referenced by nothing; `objects_to_request(peer)` therefore adds
  kept targets with missing log numbers in the range their deletion records cover, once per peer and
  gap (`mark_asked`; a peer that connects later is still asked). Until every paired peer was asked, a
  new tombstone for such a target claims less than the version vector (`tombstone_known`: it stops
  before the first missing number), so an edit this device never had leads to a deletion question. Its
  own numbers stay. A "keep" need not have arrived here: any deletion record of the target counts, because another
  device may already have answered. The same holds for any target with a missing base (`lacks_base`): the stream skips
  what the sender has erased, and the tombstone may still be on its way. Limits: (1) if the package was cut before the
  tombstone and no version names the skipped edit, this device cannot notice it; when a third device answered "keep"
  meanwhile, a purge here still deletes it unasked. (2) If the base is gone everywhere, every purge of the target asks
  again and may name devices without an unseen edit (moving it to the trash changes the fingerprint under which the
  base was noted as unservable).
  Gaps are skipped only if they certainly date from before the target was created: up
  to the exact `hlc` of its first version, or, once coalescing has raised that, before the millisecond of
  `valid_from`. In the second case an older gap can count too and lead to an unnecessary question.
  Limit: if C reaches B only through A and A gets the version after C asked A, only the check heals it.
  `materialize_*` first asks the **deletion gate** (`deletion::gate`), which has three outcomes:
  *erase* (deleted and no version outside the deleting device's `known`: remove versions and
  state), *hide* (deleted and only uncovered versions are left: keep the versions, show nothing
  until the deletion question is decided) and *normal* (not deleted, or covered and uncovered
  versions side by side while the question is open: merge as usual).
  `claim_unassigned` also rewrites the `""` key in the `known` vectors (shifted by the claim
  offset), because `""` must never appear in packages.
- **Check values (`digest`):** `object_digests` per object (blocks, order, document, person,
  deletion records), 256 buckets by the first byte of SHA-256 of the object key, and a root.
  `sync_digest` gives root and buckets, `differing_buckets` compares two. Derived data (search
  index, links, tags, tasks) is not compared.
- **Property tests (`sync_property.rs`):** random edits on two or three stores with a fixed seed
  (own SplitMix64, no new crate), exchange in random order, then identical roots (convergence)
  and no version lost that no deletion decision covers. `property_run/origin.rs` also compares with the true
  history of inputs, after every action and every exchange on that device: each must be shown, replaced by a later
  input or choice for the same field, or held by a version the conflict row names. 150 seeds with two and 60 with three
  devices take about 58 s serially in debug (target 60 s); `WEILE_SYNC_SEEDS` sets the number,
  `WEILE_SYNC_SEED` replays one seed, `WEILE_SYNC_PART=k/n` takes every n-th one. In CI, Linux runs all of them, Windows and
  macOS a different quarter in each run (since 30.12.2026; this file alone took 8 minutes on Windows). An error that shows only
  there and only in one seed can therefore take up to four runs to appear.
- **Deviations from the spec** (decided in the plan): no stored merge result (4.1/4.3, see
  above); conflicts are derived instead of synchronised (2); people already in stage 2 (spec:
  stage 5); a device clock more than one day ahead rejects the package (spec: only a hint, stage
  3); `sync_deletions` replaces the planned `purged` and `purge_questions`.
- **Accepted losses:** versions covered by a tombstone or a purge answer can be gone everywhere
  after a later winning "keep" (also with contradictory offline answers: keep first on the purging
  device, purge later on the editing one). The guarantee that stays: a version that no deletion
  decision covers is never lost. See OPEN_ITEMS 2k.

### 6.21b Sync between devices (stage 3a: network core, 21.12.2026, unreleased)

The network core is the crate `crates/weile-sync` (tokio, rustls). It knows neither Tauri nor the
system keychain; the app side is in 6.21c. This section describes the core as it is after stage 3b,
which hardened the protocol before its first use. All network tests run over `127.0.0.1`.
Plan: [docs/superpowers/plans/2026-12-21-sync-etappe-3a-netzkern.md](superpowers/plans/2026-12-21-sync-etappe-3a-netzkern.md),
design: the spec above (sections 2, 4.8–4.11, 7, 8, 9 without UI, 11, 12, and "Deviations in stage
3a" and "stage 3b").

- **Where:** `weile-sync`: `identity`, `tls`, `frame`, `msg`, `hello`, `pairing`, `session`,
  `attachments`, `join`, `check`, `node`, `discovery` (mDNS), `cancel`, `leftovers`. `weile-core` keeps all merge rules: `sync::peers`
  (peers, `leave_sync`, snapshot), `sync::sets` (sets), calendars and event notes in `sync`,
  `Store::import_repair`, `gc_attachments_synced`, `library::join_from_snapshot`.
  Tests: `crates/weile-sync/tests/{tls,session,join,attachments,check,node,pairing,liveness}.rs`,
  `crates/weile-core/tests/sync_{peers,sets,calendar,migration}.rs`.
- **Identity and TLS:** one Ed25519 key per device (PKCS#8; the self-signed certificate is issued
  anew on every load). A device is recognised by its **fingerprint**: SHA-256 over the DER of the
  SubjectPublicKeyInfo, lower-case hex, 64 characters (Syncthing model); name and validity of the
  certificate do not matter. TLS 1.3 only, rustls with aws-lc-rs (as in `src-tauri`, 6.19), the
  client certificate is mandatory, no session resumption. Two verifiers: `Pinned` (fingerprint
  must be in `sync_peers`, asked on every handshake) and `Pairing` (any key that signs the
  handshake validly). The device ID from `device.json` stays separate from the fingerprint.
- **One port:** before the TLS handshake the connecting side sends one plaintext byte: `S`
  session (pinned) or `P` pairing; anything else is closed. A `Pairing` connection can never
  reach a session (`PairingStream` is a separate type that is consumed at the end). Handshake
  timeout 10 s, at most 16 connections before the end of the handshake (more are closed and
  counted), one pairing at a time (a second gets `Error busy`). Nothing listens until
  `weile_sync::start`.
- **Frames:** 4 bytes length (big endian) + JSON (`{"t": …}`), at most 16 MiB (larger ends the
  connection), protocol version 1. Messages: `hello`, `package`, `ack`, `want`, `objects`,
  `digest_root`, `digest_req`, `digest_objects`, `repairing`, `repair_req`, `repair`, `check_done`,
  `behind`, `resync`, `resync_done`, `att_req`, `att_chunk`, `att_missing`, `fetching`,
  `files_arrived`, `snapshot_req`, `snapshot_chunk`, `pair`, `ping`, `leave`, `left`, `bye`, `error`.
  New in 3b: `ping` (sign of life), `leave`/`left` (sign off, confirmed only after the removal is
  stored), `fetching` (this side is getting attachment files; only for the peer's display),
  `files_arrived`, `repairing`, `check_done` and `behind` (below). `error` carries only a code (`RejectCode` or a general one); every text is
  made on the device that shows it, so a peer cannot put words on the screen.
  Change log kinds are exactly `block`, `structure`, `document`, `person`, `deletion`,
  `calendar`, `event_note`, `mail_import`, `reminder`, `attachment`, `device_removal`.
- **Pairing with commitment:** B (initiator) sends `Commit = SHA-256(label ‖ nB)`, A answers
  `nA`, B reveals `nB`, A checks the commitment. Code = first 4 bytes (big endian) of
  `SHA-256(label ‖ X ‖ fpA ‖ fpB ‖ nA ‖ nB)` mod 10⁶, six digits with leading zeros; `X` is the
  TLS exporter of this session. A device accepts pairings only while `Running::allow_pairing` is
  open (in the app: five minutes after "Add device"); it closes after one success. Otherwise the
  answer is `pairing_closed`, before any code appears and before this device says anything about
  itself. The hello carries only a hash of the library ID, bound to `X`. Names and versions from
  peers are stripped of control and bidi characters. Both humans compare the code (`PairingRequest`) and confirm; only
  if both say yes does each side store the other in `sync_peers`. Without the commitment a
  man in the middle could try keys until both codes match (about 10⁶ attempts); with it he has
  one attempt (1 : 10⁶), and a forwarder shows different codes on both sides (different `X`
  and fingerprints). The fingerprint always comes from the TLS connection, never from a message.
  Whoever confirmed keeps the connection open until the answer; closing it retracts the
  confirmation. Timeout 120 s. A device ID that is already paired with a **different** fingerprint is refused
  ("remove it first"): the device ID is the origin in the change log. The same fingerprint
  updates the entry.
- **Session:** `Hello` (protocol, schema, app version, library ID, device ID, name, wall clock,
  version vector); the device ID must match the `sync_peers` row for the fingerprint. Different
  library → rejected; different protocol or schema → nothing transferred, status "paused" naming
  both versions and the device to update (with equal version numbers: which one has the older build); clock difference ≥ 300,000 ms is reported (`clock_skew_ms`). Then each side
  sends `export_changes` after the peer's vector (≤ 500 entries, fewer if the frame would exceed
  16 MiB), one package at a time, the receiver imports and answers `Ack { covers, vector }`
  (`vector` is its own state afterwards, used only for the attachment clean-up below); only then
  does the sender advance and store `acked`. A connection that breaks before the `Ack` resends
  from the vector reported next time (import is idempotent). Forwarding follows from the vector
  covering all origin devices (three devices work through a middle one). If the own vector
  reaches further than the entries still present (purged), an entry-less package whose `covers`
  names the remainder is sent. Local saves are pushed on `notify_changed` and otherwise polled
  every 250 ms (`poll_ms`). One session per peer; if both connect at once the connection made by
  the device with the smaller ID stays. **Dead connections:** the writer sends `ping` after 10 s of
  silence; 30 s without a byte end the session (time in which this side is blocked by its own import
  does not count), so a closed laptop frees its slot and can come back. `last_sync` is set on the transition to "in sync" (both
  vectors equal and acknowledged, no want, no attachment pending).
- **Wants (R9):** if a side is level with the peer it asks `objects_to_request` with `Want` (searched
  after an import and after an `Ack` for a package with a deletion record or another device's state); the
  answer is a series of `Objects` frames under the frame limit ended by an empty one. A single
  version that does not fit → `Error too_large` (recorded, not remembered). If no connected peer
  delivers anything that fulfils a want (peers that disconnect no longer count), the target is
  remembered in `sync_unservable` with a
  fingerprint of its versions and asked again only when the versions change. Answers are
  imported with `import_repair`: only entries up to the own vector, `sync_seq` is never raised.
- **Attachments:** missing files (`missing_attachments`) are requested with `AttReq { hash,
  offset }` in 1 MiB chunks, parked in `attachments/.part/<hash>`, resumable at the existing
  length; after the last chunk `CheckedFile` checks the hash without the store lock (under a private
  name in `.part`), then `place_attachment_file` renames it under the lock. A wrong hash deletes the
  part and requests again (at most 3 times per connection, then `last_error`); a peer without the
  file answers `AttMissing` and another device is tried. When the file reaches that peer later (from
  a third device), it names the hash in `FilesArrived` and the session requests it again (at most 3
  times per file and connection). `gc_attachments_synced` deletes orphans
  only directly after a complete exchange with every paired device (both directions confirmed):
  the node (`Node::set_synced`) calls it with `true` only if every paired, not removed device has
  a synced session whose confirmed vector covers the own `version_vector()` and whose last
  reported vector is covered by it, compared under the same store lock as the clean-up (decision
  U7). Otherwise it stays pending, and the last missing confirmation triggers it. It searches only if something was purged since its last
  run (`Store::gc_pending`, set on open and by every call with `false`). Orphan attachment
  records (referenced by no block or block version) are left out of `object_digests` and
  `objects_for_keys`, so a device that cleaned up earlier than its peer compares equal.
- **Joining:** `join_with(config, config_dir, address, requests, options)` on B (`JoinOptions`:
  progress, `Cancel`, and `before_replace`, which runs once the snapshot is there and can still
  refuse; `join` is the short form): pairing in joining mode
  (`Hello.joining`, no library ID) under a **new device ID** (written to `device.json` before the
  library is replaced; on a failed replace the old library goes on with its own ID, decision U6), then a
  pinned session that only does `SnapshotReq`. A checks under the store lock that B is
  still paired, then writes `VACUUM INTO` a temp file over a separate read connection
  (`Store::open_reader`, WAL only, otherwise under the lock) while the store stays free (device-local settings `library::DEVICE_SETTINGS` such as `quickTaskShortcut` removed and overwritten
  (`secure_delete`),
  `sync_peers` and `sync_unservable` empty), sends it in 1 MiB chunks (at most 8 GiB, one at a
  time, otherwise `busy`); B collects into `weile.db.sync-part`, swaps the shared store for a
  placeholder (closing the old connection), calls `library::join_from_snapshot` (backup "before
  sync" named with the **last** 8 hex digits of the device ID, `integrity_check`, own device
  settings kept) and puts the new store into the same `Mutex`; on failure the old library is
  reopened (swap, replace and reopen in one blocking step; if reopening fails too, `join` reports
  "library not available" and the placeholder refuses writes). A checks before the snapshot and
  before every chunk that B was not removed meanwhile. B then stores A as a peer in the new library and fetches the attachments. `Running::stop` waits
  for (and interrupts) a snapshot or hash check that runs without the lock, so the app may move the
  library afterwards; the caller must not hold the store mutex during `stop`. `start` sweeps
  leftover `.snapshot-*.tmp`, `weile.db.sync-part`, `weile.db.join.tmp` and those files in
  `attachments/.part/` whose attachment is not missing any more, except files in use in this
  process (`weile_core::in_use`). Parts that are still needed stay, so a transfer resumes after an
  app restart; a file stranded while it was hashed (`<hash>.<uuid>.tmp`) goes back to `<hash>`. If
  the library cannot be read, nothing is swept. `.part` is never copied into backups or library
  copies. B never writes the pairing into its **old** library. If joining fails after pairing, B
  sends `leave` with the new key, so A removes it again; that key is then used up, and every attempt
  takes a fresh one. If A cannot be reached for that, `JoinError::still_paired` names it, and the
  user removes the entry there. The transfer has the same limit of 30 s without progress; while A
  still produces the snapshot it sends `ping`.
- **Check and repair:** `Running::check_now(device)` runs `PRAGMA integrity_check` on both sides
  (damaged → nothing is compared, `last_error`), compares the root, descends through the buckets
  to object keys, sends all records of the differing objects both ways (`objects_for_keys`,
  stage 1), requests missing attachments again and compares once more (stage 2); `differing` is
  what remains. Time limit 60 s, paused while an attachment transfer makes progress. Automatically:
  the short root comparison after the first complete exchange of a session and then only after
  30 s without a change (decision U5, debounced because the root is recomputed over all
  objects), thoroughly at most once per 24 h (`sync_peers.last_check`),
  not while attachments are missing. A short comparison that finds a difference is provisional and
  not reported: a check with repair follows in the same session, at most one per 10 minutes and peer;
  only what it cannot repair is reported (decision R21). **A repair that fails** (error, connection lost,
  app quit) is reported on both sides: `repairing` names the number of differing objects beforehand, and
  if the session ends without `check_done`, each side stores an unequal report. It outlives new sessions
  until a comparison is equal. While the next repair has to wait, a short check that still finds a
  difference descends to the objects without repairing, so both sides show the current number. If an
  entry cannot be imported because its number in the change log is taken by other content
  (`Error::LogTaken`), the device named in the entry ran on an older copy of its library; `behind` tells
  the peer, and `CheckReport::advice` says on each side which device has to join again. A thorough check
  that fails counts for the 10 minutes, too. **Objects with an open deletion question** (6.21) are not
  compared: the deleting device holds only the versions the deletion did not know. Whether a question is
  open follows from records the version vector covers, so all devices leave out the same. Only the device with the smaller ID checks
  by itself; `check_done` (numbers only) tells the other one the result, so both show the same. The check values and `integrity_check` are computed over a
  separate read connection (`Node::read_library`, `LibraryView`; fallback under the lock without
  WAL), so the user can keep writing. Values and version vector come from one read transaction and
  travel together in `DigestRoot`; a comparison only counts if both vectors are equal. Otherwise a
  requested check compares again once both sides are level (`integrity_check` runs once per check; if
  editing never stops until the time limit, the error is `SyncError::StillEditing`), and an automatic one is dropped until
  the next quiet period (no report, no repair, no `last_check`). Whether an attachment file is
  present is not covered by the vector: a file that arrives while computing counts as present, and
  one that arrives after an unequal comparison starts the quiet period again (`FilesArrived` tells
  the checking side). `resync_all` resends everything both ways, then `check_now`.
  `CheckReport::diagnostic_json` has IDs and check values only; of a mail, an event and a setting it has a SHA-256 instead of
  what identifies it (6.21i). Stage 3 of the repair ("take
  <device>'s state") is not built (OPEN_ITEMS 2m).
- **Node:** `start(config) -> Running` with `status() -> Vec<PeerStatus>`, `remove_peer`, `leave`,
  `allow_pairing`, `pair_with`, `pairing_requests`, `connect`, `check_now`, `resync_all`,
  `last_report`, `notify_changed` (the app does not call it; the 250 ms poll is enough),
  `rejected_attempts`, `stop`. A watcher per peer reconnects after 1, 2, 4 … at most 60 s.
  `connect` takes a list of addresses: all are tried at once, the stored one with a head start, and
  only the pinned handshake decides which is the right device (the same Docker, VPN and WSL addresses
  exist on many machines). A running session is never replaced. `PeerStatus.problem` types what is
  wrong (`Unreachable`, `RefusedThere`, `DeviceIdChanged`, `Paused`, `BehindOwnHistory`, `Other`).
  `Config::events` reports `Imported`, `AttachmentArrived` and `StatusChanged` (at most every
  250 ms). Connections rejected before any data count only (`rejected_attempts`, no message
  per attempt).
- **Discovery (`Discovery`, mDNS):** service `_weile-sync._tcp` through `mdns-sd` (pure Rust, one
  thread, no system service). The TXT record has a format version, device ID, device name, a hash of
  the library ID and the environment; other environments are ignored. The host name is derived from
  the device ID. Announcements are unauthenticated hints for addresses and display, so everything is
  capped (50 devices shown, 200 entries, 16 addresses per device). If port 5353 is taken or multicast
  is blocked, starting fails with a text, and sync goes on with stored and typed addresses.
- **Removing a device (`device_removal`):** `remove_peer` writes a record per fingerprint
  (`sync_removals`, check value prefix `rmv:`, `removed` always 1) that travels to all paired
  devices; each forgets the key, closes its session and rejects it afterwards. A record about the
  own key is rejected. Decision U4: a removal is final per fingerprint; a record with
  `removed = 0` is rejected and pairing a removed key is refused in both roles ("re-pair"). A
  removed device can only return with a **new key** and normal pairing, because `origin_device` of
  a record is not authenticated and a forged "undo" would otherwise be possible. Any paired device
  can therefore remove any other for good (SECURITY.md).
- **Restore and cloned databases (decision U6):** `restore_backup` leaves the group and gives the
  device a new device ID (`device.json`), so `seq` values already handed out are never reused. The
  ID is written after the "before restore" backup and right before the library is replaced; if a
  step up to the replacement fails, the device keeps its ID and its peers. This also holds while
  the store runs without a device because `device.json` could not be read at start: the file is then
  replaced, and if that fails the restore is refused. Joining is refused without a device ID. If a peer
  reports a different device ID than when pairing, both sides show `PeerProblem::DeviceIdChanged`
  with a text that asks to pair again (reject code `device_id_changed`). A
  session whose peer knows a higher `seq` of the own device ID than the device itself pauses with
  "join again".
- **Sets, calendars, event notes (4.10, 4.11):** `mail_import`, `reminder` and `attachment`
  records are immutable; purging keeps `reminders_sent` (sets only grow). Calendar subscriptions
  merge per row (higher `(hlc, origin_device, id)`), among non-removed ones with the same URL the
  smallest `(created_at, id)` is canonical. Event notes are a union of immutable rows; both rows
  stay when two devices create the same link, reading counts it once and ignores rows whose
  document is missing or in the trash. `record_mail_import` is immutable; `:` in an incoming
  reminder ID is rejected.
- **Reminders on every device** (24.12.2026, replaces spec 4.10 for reminders): what was sent is a setting of the library
  file (`remindersSent`, `core/reminders.rs`), not a set record, so it never travels. It belongs to the file, not to the
  device ID: backup, restore, a copy or a new ID keep it, as `reminders_sent` did, and `write_snapshot` leaves it out.
  - *Update:* the first start (or restore) without the setting takes over everything in `reminders_sent`, so nothing old
    comes again. *Joining:* the copy counts what the other device had sent and every task that is already due as sent.
  - *Old builds* keep writing `reminder` records. They are passed on, but silence nobody else; only records of this
    device itself count, for the case that an old build ran on the library in between.
  - *Ticked or moved elsewhere:* after a start or a sleep the thread first waits up to 30 s until a paired device has been
    synced with (`Catchup` in `src-tauri/src/reminders.rs`), so that what was done there stays silent here.
- **Hardening and speed (from stage 2):** incoming package checks (Task 1), import with short
  history (Task 2), `serde_json` with `float_roundtrip` so canonical JSON is idempotent.
- **Backups:** `BackupReason::BeforeSync` ("before sync", label in the UI); the backup is local
  only and subject to the normal 30-day rule.
- **Deviations from the spec** (decided in the plan, user to confirm): 3 split into 3a and 3b;
  pairing with commitment; TLS 1.3 with pinned keys instead of Noise; calendars, event notes,
  mail imports and reminders already now; R9 = remember unfulfillable wants; `gc_attachments`
  only after a complete exchange; removal is global and final per key. See the spec section
  "Deviations in stage 3a".

### 6.21c Sync between devices (stage 3b: in the app, 22.12.2026, unreleased)

Sync is available in every environment (`Env::sync_available`; in PROD since 25.12.2026) and off until turned on: before that
the node does not start and nothing listens. It has not passed the test on real devices yet. Open notes are protected since stage 4
(6.21d). The switch stays, so that sync can be taken out of PROD again. Where it is off (in tests `Env::NoSync`), there is no menu item
or view, `sync_status` only says "not available" and every other `sync_*` command fails.
Plan: [docs/superpowers/plans/2026-12-21-sync-etappe-3b-app.md](superpowers/plans/2026-12-21-sync-etappe-3b-app.md);
checklist for real devices: [SYNC_TESTING.md](SYNC_TESTING.md); interface: UI.md 7c6.

- **Where:** `src-tauri/src/sync/`: `mod` (types, events, `AppSink`), `manager` (life of the node,
  status), `manager/flows` (pairing, joining, reconnecting, leaving, checking), `keys`, `dial`,
  `addresses`, `target` (typed addresses), `failure` (typed errors), `commands`; and
  `src-tauri/src/db.rs` (write guard). The manager does not know Tauri; the app gives it a `Sink`.
  Tests run two managers in one process (`flow_tests.rs`) and, for the services around a join, a
  Tauri mock app (`app_tests.rs`).
- **Manager:** one node at most. Every operation is queued and runs to its end in its own task, even
  if the caller goes away; then `reconcile` compares the saved wish (`syncEnabled`, `syncPaused`,
  `syncPort`, `syncName`; device settings that `set_setting` refuses) with what runs. Whoever wants
  to stop interrupts an operation that waits for the keychain; interrupting and queuing are one
  step, so no call is lost. An error means the wish was not saved. If it was saved but the node does
  not start, the reason is in `SyncStatus.error`/`problem`. Only a taken port is retried by itself
  (every 5 to 60 s, with the key already loaded); the keychain is never asked again unasked, because
  each time a dialog could open. `status()` waits at most 50 ms for the library and otherwise shows
  the last values with `generation: null`.
- **Ports:** 47331 PROD, 47332 TEST, 47333 DEV, on `0.0.0.0`, only while sync is on and not paused.
- **Key storage:** the private key (PKCS#8) is only in the system keychain: service
  `<identifier>.sync`, user `<libraryId>/<deviceId>`. One key per library **and** device ID (R16), so
  a copy of a library with its own ID never touches the key of the other. A new key is never created
  over an unreadable entry, nor silently while peers are stored (`KeyMissing`, R15). "Create new
  key" saves the new key first, then gives the library a new device ID and forgets the peers in one
  transaction, then deletes the old key (R14). Without a key and without peers, sync is quietly off.
  Device IDs per library: 6.21.
- **What must run alone** (`Manager::exclusive`): joining, reconnecting, leaving, and moving,
  opening, creating or restoring a library. Everything else that would collide gets the typed error
  `busy` at once instead of waiting for minutes; answering a code, cancelling, status and quitting
  still work. Every library command first stops the node; afterwards it starts on whatever library is
  open.
- **Joining, in order** (what a crash leaves at each point is in the head of `flows.rs`): count the
  notes against the number the user confirmed; check the backup folder; ask for the old key; find a
  reachable address; close the note windows, wait for a running mail fetch, stop the agent server;
  count again; stop the node; pair with a fresh key that exists only in memory; load the snapshot;
  save the key under the new library and device ID (if that fails, nothing is replaced); "before
  sync" backup in the folder the user chose; replace the file; turn sync on; fetch the attachments;
  restart the services; delete the old key. Until the replacement, a failure or crash leaves the old
  library as it was. A join that would replace more notes than confirmed ends with `more_notes`.
- **Reconnecting** pairs with a device that has the same library and merges; nothing is replaced. It
  takes a new key by itself if the old one is missing, unusable or known to be removed, or if the
  only paired device says it removed this one; if other pairings would be lost, the user is asked.
- **Generation guard:** `Store::generation` is a number that every opened store and every restored
  backup gets anew. A window learns it once when it loads and sends it with every command (header
  `x-library`). Writing commands take `WriteDb`, which compares it under the library lock before
  anything is written; `Db` only gives `&Store`, so a reading command that writes does not compile.
  Commands that reach the library another way take `Checked` (compared once, before they start). A
  stale window gets `library_replaced` and must reload: its editor would otherwise delete in the new
  library what it never saw. The test `every_command_is_guarded_or_reads` lists the exceptions.
- **Background checks (V3):** all comparisons, automatic or by hand, run over their own read
  connection and do not hold the library lock (6.21b). The manager keeps the newest result per
  device, by number, until the app quits, and adds up to five titles of differing notes for the view.
- **Discovery in the app:** found devices are passed to `connect` only if they are paired, have no
  session and their addresses changed, at most every 5 s per device (`dial`), because announcements
  are easy to forge. The own addresses for typing by hand come from `if-addrs`: private IPv4 only,
  without the networks of Docker, WSL and virtual machines, tunnels last (R22).
- **Events:** `sync-changed`, `sync-pairing`, `sync-pairing-ended`, `sync-join-progress`; imported
  changes come as `documents-changed` (one per document, `""` once for more than 20; collected for a
  second) and `calendar-changed`. `attachment-arrived` names the hash of a file that can now be loaded.
  `sync-notice` tells once that an edit from elsewhere took something out of the trash or that there is a new deletion
  question; questions that were open before the node started are only in the list. If reading what to tell fails, it is tried
  again after 5 s at the latest, and nothing is lost or told twice while the node runs.
- **Conflicts and deletion questions** (`sync/review.rs`): `sync_conflicts`, `sync_resolve_conflict`, `sync_questions`,
  `sync_answer_question` and `sync_adopted_from` put names in place of device IDs. `null` is this device; a removed
  one, one known only through a third and one without a name read "another device". A late answer fails with the kind `settled`.
  Number and list agree: neither has what is in the trash (6.21a). These commands work
  from note windows too and need no running node; a decision made while sync is off goes out later. Without sync (`Env::sync_available`) the lists are empty.
- **Quitting** cancels a join while that is still possible and waits at most 2 s for the node. If the
  app ends while attachments are still missing, the next start fetches them.
- **macOS local network privacy** (Apple TN3179; macOS 15 and later): Bonjour, multicast and outgoing
  TCP to local addresses need the user's permission; accepting incoming TCP does not. So connecting
  *to* a Mac can work without it. `src-tauri/Info.plist` has `NSLocalNetworkUsageDescription` (one
  plain string, so both languages stand in it; there are no localised `InfoPlist.strings`) and
  `NSBonjourServices`. Tauri looks for that file next to `tauri.conf.json` and merges it into the
  generated one; `--config` only overlays values and does not change where it looks, so TEST and PROD
  get the same keys (read in the sources of `tauri-cli` 2.13.0 and the `tauri-bundler` 2.11.0 it
  locks). The first operation can be refused before the user has answered, and macOS recognises an
  app by its code signature, which is not reliable for ad-hoc signed builds. **Not checked on a
  Mac:** the finished bundle, the prompt, and whether `mdns-sd` recovers once permission is given.
- **Windows firewall:** no manifest entry is involved. According to Microsoft, Windows asks when a
  program without a rule listens; declining, or answering without administrator rights, creates
  block rules. Tauri's installers and Weile add no rule. **Not checked on Windows.**

### 6.21d Open note takes over changes (stage 4, 23.12.2026, unreleased)

The editor leads one pair of mark and content per block (`lib/editBase.ts`) and sends it with every save, so the core
can merge instead of overwrite. What comes back goes into the running editor; it is not rebuilt.

- **One way for everything foreign.** Both a save that returns `merged` and `documents-changed` (save, then load) end in
  `adopt` in `Editor.tsx`. It waits until nothing was typed for 1 s and no input method is composing. `liveMerge`
  (pure) compares sent, current and merged state; blocks edited here since sending are left alone and keep their pair.
  If the state was only loaded, a block that differs from its `before` is left alone too, whatever the dirty flag said:
  nothing has confirmed it yet. The answer to a save, in contrast, already accounts for everything that was sent.
  It also waits while something is dragged (a drop inserts the old copy) and while a menu or an input field of the editor is
  open (`isBusy`). A suggestion menu counts only while it is really shown: after ":" BlockNote reports one at once, but shows
  it only from two characters that match an emoji, and otherwise nothing would arrive until the cursor left the line. After a digit
  the ":" opens none at all (`notAfterDigit` in `Editor.tsx`): "12:30" and Enter would become a clock. Changes from the task list wait with it, so that foreign text always comes first.
- **Raw form.** BlockNote adds defaults when it shows a block. What is sent is the form the library has, plus what was edited
  here (`toSend`); otherwise notes stored without defaults would return `merged` on every save.
- **A block the editor cannot load** (merged by an older version, written by an agent, imported) is shown as a paragraph with its text
  (`editor/loadable.ts`: BlockNote itself is asked). This applies wherever blocks enter the editor, and to the export. The library
  keeps its form until somebody edits type or text of that block, so opening writes nothing. If showing a note fails for
  another reason, `components/NoteBoundary.tsx` says so in its place, and the rest of the window keeps working.
- **Names in links and mentions** (`editor/labelStore.ts`) are outdated by `documents-changed`, which names a note or a person, and when the
  window comes to the front. The old name stays until the new one is there, and only names on display are loaded: per
  name at most one load at a time and one more after it, without the content (`document_meta`). They are not part of the document.
- **Saves run one after the other.** Only the answer tells the next save its base. Exception: closing the window while one
  is running sends the last state at once; at worst a version stays to choose from.
- **Loading** for display only through `load` in `DocumentView` (`forEditor`). Whenever the editor is rebuilt (back from an
  earlier state, trash, restoring) it loads again, because saves do not update the loaded state.
- **Undo** (`editor/adopt.ts`): the steps are not in the history, and only differing words are replaced, so own typing
  around them can still be undone. If foreign text lies *inside* what an entry would replace, undo would remove it too;
  that entry is made void by replacing the blocks there with themselves. This reads the state of `prosemirror-history`
  (`history$`), which is not a public interface; tests cover it. Blocks that undo brings back twice get a new ID.
- **Hint:** the editor remembers the marks of the last state it took over, without its own saves since then. What has another
  mark after the next one goes to `syncAdoptedFrom` (title: the pair of the view), and `useForeignHint` shows the device or "another window".
  It asks only when something visible changed, so loading and saving cost nothing more. An AI agent or a dialog on this device
  counts as another window.
- **Title:** its own pair in the view, used for `setTitle` and `SaveBase.meta`. A mark that knows the trash is not taken over
  while unsaved input exists; otherwise later saves would count as made in the trash and be refused.

- **Two windows of one app** (24.12.2026, in every build): each command that changes a note or person sends
  `documents-changed` to all windows but the one that called it (`tell_others` in `src-tauri/src/lib.rs`). A window listens
  with its own label, so it never hears itself. If nothing was written, nothing is sent; that is why it cannot loop. The
  other window takes the change over as above. A note with its own window is not shown in the main window as
  well: opening it brings its window to the front, Back and Forward skip it, and when it gets a window the main window goes back to
  what it showed before, or to the timeline (`step` and `giveToWindow` in `App.tsx`). If a note window opened it, the main window learns that
  from `doc-window-opened`; until it has saved and gone back, both show the note for a moment. People open only in the main window.
- **Replaced text where there is no choice:** without sync (`Env::sync_available`) `sync_conflicts` is empty, but two windows can still write the same line
  within the same moment. `sync_replaced` names the versions that lost, and only where there is no choice. `components/ReplacedNotice.tsx`
  asks whenever the view would look for conflicts, takes the first answer as known, and then says in both windows what was
  replaced: a block with a button to its history, a title with its text, because titles have no history. Several blocks make one message
  with their number; the button goes through them one by one. A line deleted in one window and edited in the other stays, so it is not named.

### 6.21e Open person takes over changes (stage 4, 23.12.2026, unreleased)

`lib/livePerson.ts` does for the person page what 6.21d does for a note, per field.

- **Pairs per field.** `updatePerson` takes one pair of mark and content for the whole person. The page still keeps one per
  field: a field whose foreign value waits for the typing pause stays with the old pair. If the user types there, only that
  field is sent with the old pair, so the foreign value stays selectable. Normally all fields share one pair and there is one save.
- **Taking over:** the answer to a save and the load after `documents-changed` with `""` (people have no event of their own)
  both end in `take`. Fields edited here stay; the field with the focus follows after 1 s without typing and never while an
  input method is composing. A half-typed birthday and started rows without a value exist only on the page and stay.
- **Trash:** a state that knows the trash is not taken over while unsaved input exists; the input brings the person back.
- **Hint:** as in 6.21d, with the mark that a field taken over had before. A person has one mark for all fields, so if several
  devices changed different fields at once, the newest one is named.
- **Rows** of lists have an ID on the page, so the cursor stays with its entry when others are added or removed.

### 6.21f Choosing between versions (stage 4, 23.12.2026, unreleased)

`useConflicts` (`components/ConflictDialog.tsx`) serves the note and the person page: what is open there, the line, the
buttons and the dialog. `lib/conflicts.ts` puts the differences into words.

- **When it loads:** on opening, after `documents-changed`, and after an own save only if something is open already or
  something arrived that the editor has not taken over yet (`behind` in `DocumentView`, `onSaved` in `livePerson`). Only then
  can a save create a conflict, so typing and saving normally cost nothing. A window does not
  hear what it saved itself.
- **Opening** locks the app (`onCover` → `inert`), shows "Loading …", saves, then loads fresh. Escape gives up; what arrives
  afterwards is ignored. If saving fails there is nothing to choose. What the dialog shows
  changes only through the own choice; if the state has moved on, the core answers `settled` and the dialog shows the new one.
- **After the choice** the editor takes the version over like any foreign change (6.21d). The pending own choices, one per
  place (`ownChoices`, `ownTitle`, `own` in `PersonView`), keep the hint away, but only if nothing else changed with them
  (`onlyChoices`). A half-typed birthday gives way once another one is chosen.
- **After "Delete block"** a point of the history shows the edited text only if the edit was older than the deletion
  (`history_after_confirming_a_deletion`). So the dialog promises nothing.
- **Order:** `conflict_views` lists per note the title, then the blocks from top to bottom, then the people.
- **Two versions never look alike:** with equal text a line per difference (colour, tick, due date, link ...), in the last
  resort a line saying that the difference cannot be shown here.
- **The mark at the block** is a stylesheet with `::after`, not content: it takes no space, is not copied and not printed.
- **Number in the header:** trashing, restoring and every write of an AI agent emit `sync-changed`; the view reloads the status when its own number changes.

### 6.21g Questions about deletions (stage 4, 24.12.2026, unreleased)

`components/PurgeQuestions.tsx` has the question itself (list and dialog), `usePurgeQuestion` (open note or person) and
`useQuestionNotices` (main window only). `lib/questions.ts` has the words, answering and the outcome.
`components/DecideDialog.tsx` is what this shares with 6.21f: opening, the frame and the place in the toolbar.

- **What is confirmed is what was shown:** the answer sends the view from the moment the confirmation opened. Before a
  deletion everything unsaved is saved; that counts as a change, so the core answers `settled` and the question is shown
  again. If saving fails, nothing is deleted.
- **Text lost on leaving:** what could not be saved when a note or person was closed is kept with its ID in this window
  (`keepLost`, `lostTexts`); nothing is left to save, so its save marks go. It blocks a deletion until it is copied (`LostText`) or,
  only after copying failed, discarded after a confirmation. A failed copy keeps the text and shows it in a read-only field.
  A separate note window has a memory of its own: what is lost there is not known in the main window.
- **When it loads:** in the main window only when the sync status names open questions (`openQuestions`), and again whenever
  that status changes. A note window may not read the status (`sync_status` is for the main window only): it asks once on
  opening, on `sync-notice` for its note, and on `sync-changed` only while a question is open or the last read failed.
  An older list that arrives later is ignored; the notices read one after the other.
- **`FloatingNotice`** scrolls the line with the caret above itself (when it appears, on typing and on moving the caret) and
  sets `--notice` to its height, which the views keep free at their end. A new text only changes the value, so nothing jumps.
- **Outcome:** a question that disappeared was kept if the object exists, and deleted if it is gone but was visible here
  before. If it was not visible here, it may still be on its way after "Keep"; the message then says so instead of guessing.
  Own answers are remembered.
- **An own choice (6.21f) that was overtaken** by something newer is dropped as soon as a loaded state shows something else
  there (`overtaken`); otherwise it would hide a later hint.

### 6.21h Quiet hints: missing files, back from the trash, one appointment (stage 4, 24.12.2026, unreleased)

- **Missing attachments** (`lib/attachmentState.ts`, `editor/attachments.tsx`): a block that fails to load asks
  `attachment_state` (present or not; if not, where the file could come from and the only other device's name), then
  listens to `attachment-arrived` for its hash. On `sync-changed`, collected for 300 ms, one question per window is enough
  for all missing files, because where files can come from is the same for all. PDF and file card cannot
  notice a failure and ask once when shown. What is present is not asked about again, and there is no polling.
- **`attachment_state` works in note windows,** which may not read `sync_status`. It checks the hash like
  `open_attachment` and asks the manager only if the file is missing. Whether a peer has the file is not known: a session keeps
  that to itself, and "is fetching" is per device, not per file. The texts are worded accordingly.
- **Reloading** changes the address (`?1`), because the browser may remember the failure, and touches only the view: no
  transaction, so no save and no undo step. `holdScroll` keeps the block with the cursor in place. A file that is present but
  cannot be shown is tried once more, then left alone.
- **`useAttachmentHost`** connects the blocks with the interface in the main window and in note windows.
- **Back from the trash** (`components/RestoredNotice.tsx`, main window only): collects `sync-notice` of the kind
  `restoredFromTrash` until it is closed. The core does not say whether it was an edit or "Restore", so the text names both.
- **Notes for one appointment** (`components/eventNotes.ts`): `event_note_siblings` gives the living notes of the same
  occurrence. It is read once the note is shown, and 300 ms after `calendar-changed` or a `documents-changed` that names
  another note; the note's own saves do not ask. `trash` and `restore` therefore emit `calendar-changed` too.
  A note without an appointment costs one look into an index.

### 6.21i Shared settings and the mail inbox (stage 5, 25.12.2026, unreleased)

- **What is shared:** settings about the content of the library (`library::SHARED_SETTINGS`), one row each in `sync_settings`:

  | Key | Value |
  |---|---|
  | `contextWindowHours` | number |
  | `reminderTime` | `"HH:MM"` |
  | `calendar.myEmails:<address>` | `true` |
  | `unlinkedHidden:<document>:<person>` | `true` |
  | `mailInbox:<device ID>` | `true` / `false` |

  Views (graph, tasks, timeline), language, shortcuts, reminders on/off and the account of the mail inbox stay on the device.
- **Merging** (`sync/settings.rs`): a mutable row like a calendar subscription. The higher `(hlc, origin_device)` wins. Lists are
  split into one key per entry, so what two devices add independently is both kept. Removing writes `null` and
  keeps the row, otherwise the entry would come back from the other device. Writing the value that already holds does nothing: it
  would displace a change still on its way. Keys this version does not know are stored and passed on.
- **Kind `setting`** in the log, in packages and in the check (`set:<key>`); its `uid` is the key itself. A key of more than 512
  characters, a value that is not JSON or larger than 64 KiB, or a key that is already the `uid` of another kind makes the import of the
  package fail, for own writes and foreign ones alike (`settings::check`).
- **Outside the library only the name:** the diagnostics file and error texts show the name of a setting and a SHA-256 of
  the entry after it (address, document and person, device). A name this version does not know was chosen by another device and is
  hashed as a whole (`library::redacted_setting`).
- **Existing values** get `hlc` 0, so every later change wins. If two paired devices had different values, that of the device with the
  larger ID holds; the lists are united. A time of 09:00 is not taken over, because it is the default and nobody may have chosen it.
  `prepare_migration` turns both lists into their keys before the SQL runs, so that they are exactly those the app
  addresses later. Copies with an older schema (backup, snapshot) are migrated before the settings of the device are taken out.
- **Commands:** `shared_settings`, `set_context_window`, `set_my_email`, `hide_unlinked`, `set_reminder_settings` (only the
  part that changed). They change one entry each, so an outdated view cannot remove what came in the meantime.
  `get_setting` and `set_setting` refuse shared keys. After every change, own or from elsewhere, all windows get
  `settings-changed` and read again (`src/lib/settingsReload.ts`).
- **Mail inbox, who fetches:** only the device ID and on/off are shared, never server, user name, senders or password.
  `mail_inbox_save` takes `turn_off`, the devices that should stop, and writes `false` for them in the same transaction as its own
  settings (`Store::save_mail_inbox`). `mail_inbox_info` lists in `others` the paired devices that fetch.
- **`mail::reconcile`** runs before every fetch and when settings arrive, never next to a running fetch. On here without an own entry: write one.
  On here but the entry says `false`: switch off, keep the account, tell the user. Without any paired device such an entry no longer
  counts and is renewed; otherwise nobody would fetch.
- **Being told:** `sync-notice` of the kind `mailTurnedOff`. Right after the start the main window does not listen yet, so
  the app remembers the notice in memory (`mail::Unseen`). The window asks with `mail_inbox_turned_off` once it listens, and
  again whenever such a notice arrives; only a "yes" shows anything, and asking clears it. It is set and cleared under the lock of the
  library together with the setting it belongs to, so it cannot contradict it.
- **Saving with an outdated view:** the interface sends the state its form started from (`wasEnabled`). If another device
  switched the inbox off meanwhile, saving other fields does not switch it on again.
- **Password:** the old entry in the keychain is deleted only after the new settings are saved. The Windows
  Credential Manager ignores the case of the user name, so there both spellings are the same entry (`same_entry`), which must not
  be deleted.
- **Without sync** (`Env::sync_available`): no `others`, no question, no entry.

### 6.22 Canvas (26.12.2026, unreleased)

- **A third kind of document** (`DocumentKind::Canvas`), not a view of notes: it has an anchor time and stands in the timeline, in
  search, in "Close in time" and among the backlinks like a note. It cannot be converted in either direction, because a text editor
  could not show its blocks.
- **Cards and arrows are ordinary blocks**, flat on the top level, so history, search, backlinks, saving and sync needed nothing new:

  | Block | Properties | Content |
  |---|---|---|
  | `canvasCard` | `pos` `{x, y}` (integers) | text, or exactly one `docLink` (a note as a card) |
  | `canvasEdge` | `from`, `to` (block IDs) | none |

  All cards have the same width (`CARD_WIDTH`), the height follows the text. The order of the blocks is the order in which they
  overlap.
- **Merging:** different cards merge like different blocks. `pos` is **one** field, so two moves never mix the x of one device with
  the y of the other. It never asks: the last move holds (`fields::is_marked`). Text of the same card written on two
  devices is a question as in a note, and so is a card deleted here and written there. An arrow whose card was deleted
  elsewhere stays in the data and is neither shown nor exported (`edgesOf`).
- **Schema 20 on purpose:** sync pauses between different schemas. An older version does not know the kind and must
  not receive one.
- **Interface:** `editor/CanvasEditor` stands in the document view in place of `Editor` and takes the same properties. Saving and taking
  over changes is shared by both (`editor/useSaving`, a `Surface` says what differs). Own drawing with DOM and SVG instead of
  a library: React Flow would bring its own state next to ours, tldraw has its own license.
- **Undo** keeps a list of changed blocks of this session. A step is skipped for a block that another device has changed since.
- **AI agents** read a canvas as a list of cards and a list of arrows (`read_note`) and cannot change it.
- **Not included:** freehand drawing, colours, shapes, groups, resizing, files on a canvas, selecting several cards.

### 6.23 Saved links (30.12.2026, unreleased)

- **A block, not a table:** `bookmark` without content, `props` `{url, title, description, tags}`. A link stands in the note where it is
  needed; the "Links" view collects all of them (`Store::list_links`), as tasks are collected. History, search, trash, export and sync
  needed nothing new. New links from the view go to one topic, remembered in the setting `links.collection` (per device; if it is gone,
  a topic with the title "Linksammlung" / "Saved links" is taken, otherwise created). Links within text stay ordinary links and are not collected.
- **Tags** are the tags of 6.5a. BlockNote properties are plain values, so they are one text with commas (`blocks::bookmark_tags`).
  They count for the document too. That includes `#privat` / `#private`: it hides the **whole** document from agents, exactly as in a
  paragraph; the form says so. A rule for single blocks would be a second kind of privacy that every tool would have to follow.
- **Changes from outside the editor** are `TaskEdit::Link` and travel like due dates (`open_docs`). They name only what changes: a
  fetched title must not take back tags that were just typed. A later one takes over what it does not name from the one it replaces.
  Deleting is refused while the note is open.
- **Fetching** (`src-tauri/src/links.rs`) happens only when someone here pastes an address or chooses "Fetch again": never when a link is
  shown, by sync, or by an agent. `http(s)` only, no credentials, cookies, referrer or scripts; at most 10 s, 2 MB, 5 redirects, and only up to
  `</head`. Addresses in the own network are refused by address, by resolved name and after redirects, so that a page cannot send Weile
  there. Behind a proxy the proxy resolves names; then only literal addresses are checked. The site sees the IP address and `Weile/<version>`.
- **Reading the page** is done in the interface with `DOMParser` (runs nothing, loads nothing), `lib/webLinks.ts`. A title that only
  names the service ("X", "Amazon.de") counts as none, and so does a sign-in page after a redirect. What someone entered meanwhile stays.
- **Titles and descriptions are text by strangers.** They are shown as text only. Agents read them in `read_note` like anything pasted.
- **Opening** (`open_link`) accepts `http(s)` only and hands over to the system's browser. The interface may name the address here, unlike
  `open_project_link`. `window.open`, which BlockNote uses for links in text, goes the same way (`openLinksInBrowser`).
- **Schema 21 on purpose:** as with 20, an older version does not know the block. The migration itself only adds an index.
- **Not included:** preview images and site icons (size, and a request to each site), importing browser bookmarks, checking for dead links.

## 7. Project structure & tools

```
weile/
├─ crates/weile-core/       Rust core without Tauri: migrations, store (diff, history, context,
│                             links/tags, search, trash), fully verified with cargo test
├─ crates/weile-mcp/        MCP server for AI agents (tools, Markdown, HTTP + token)
├─ crates/weile-mail/       Mail inbox: IMAP over TLS, parsing, mail → note (6.20)
├─ crates/weile-sync/       Sync network core: TLS 1.3 with pinned keys, pairing, mDNS, session (6.21b)
├─ src-tauri/               Tauri shell: thin commands → weile-core, app data directory
├─ src/                     React app
│  ├─ api/                  WeileApi (Tauri) + in-memory variant for browser and tests
│  ├─ editor/               EditorAdapter: BlockNote schema (docLink, tag), saving
│  ├─ views/ components/ lib/
├─ docs/                    ARCHITECTURE.md, UI.md, OPEN_ITEMS.md, SYNC_TESTING.md, spikes/
└─ spikes/                  throwaway experiments
```

Deviation from the first draft: the core is a **separate crate without a Tauri dependency**. That
way logic and tests can be built without WebView libraries, and the Tauri layer stays thin.

- **SQLite access:** proposal `rusqlite` (feature `bundled` → its own SQLite version with FTS5,
  independent of the system) + `rusqlite_migration`. Synchronous behind a `Mutex<Connection>`;
  for a single-user app that is enough. The alternative `sqlx` (async, compile-time checks) brings
  little here and complicates the build. **Not** `tauri-plugin-sql`, because there the frontend
  executes SQL – that contradicts the principle "logic in Rust".
- `PRAGMA journal_mode = WAL`, `foreign_keys = ON`, `secure_delete = ON`.
- Types between Rust and TS: the types that cross `invoke` are generated from Rust with `ts-rs`
  into `src/api/generated.ts` (decided 19.12.2026). The derive sits behind a feature `ts` of
  `weile-core`/`weile-mail` (and `cfg(test)` in `src-tauri`), so release builds do not contain
  `ts-rs`. The test `bindings` in `src-tauri/src/bindings.rs` regenerates the file and fails if
  the committed one differs; `WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings` updates
  it. `src/api/types.ts` re-exports it and keeps only frontend-only types and `WeileApi`.
  *Not covered:* command names and argument types (`invoke('…', {…})` in `tauri.ts`) and the few
  results built with `json!` (e.g. `QuickNoteStatus`). `tauri-specta` would cover the commands
  too, but was only available as a release candidate (`2.0.0-rc.30` on crates.io, December 2026).
  `i64` becomes `number`: millisecond timestamps and counts stay far below 2^53.
- **Mock and core behave the same:** the in-memory API (`src/api/memory.ts`), which the UI tests,
  the browser tests and `npm run dev` use, follows the core's rules. Shared scenarios in
  `testdata/conformance.json` run against both (`crates/weile-core/tests/conformance.rs`,
  `src/api/conformance.test.ts`): search (word start, no accents, all words in one row of the
  index), lists, tags, task phases, topics and backlinks. The first run found that the mock
  searched by substring in title + text start, so it found “vereinbaren” for `einbaren`, but
  not “Müller” for `muller` nor text beyond the first 200 characters.
- **Tests:** Rust unit tests against in-memory SQLite for diff, coalescing, reconstruction and
  context queries (core logic → high coverage). Frontend: Vitest + Testing Library.
  The most important test: **round trip** "sequence of saved states → reconstruction at every
  point in time returns exactly the state at that time".
- **Target platforms: macOS, Windows, Linux.** CI (GitHub Actions) with `cargo test`,
  `cargo clippy`, `npm test` on all three; builds via a matrix with one native runner each (Tauri
  does not cross-compile). Artifacts: `.dmg` (macOS, universal), `.msi`/NSIS (Windows),
  `.AppImage`/`.deb` (Linux).
- **Signing:** initially unsigned for personal use (the Gatekeeper/SmartScreen warning has to be
  confirmed once). For distribution later: Apple Developer ID + notarization, Windows code signing
  certificate. Check costs/procedures before implementing (state here: training knowledge).
  *Implementation (phase 4):* on macOS **ad-hoc signed** (`bundle.macOS.signingIdentity = "-"`).
  According to the Tauri docs this is necessary on Apple Silicon, because every app from the
  internet must be signed there. It does not, however, spare the approval under "Privacy &
  Security" (<https://v2.tauri.app/distribute/sign/macos/>, as of 17.05.2026). The macOS runner is
  `macos-26`: GitHub rejected `macos-14` ("configuration … is not supported"), and the runner list
  (<https://github.com/actions/runner-images>, December 2026) only lists 15 and 26.
- **Paths:** SQLite file in the platform's usual app data directory (Tauri `app_data_dir`).
  The library folder can be chosen freely (6.11).

## 8. Risks

1. **BlockNote is pre-1.0 and breaks APIs regularly** (according to the changelog, breaking
   changes in 0.56.0 and 0.57.0, e.g. ESM-only from 0.57.0).
   *Mitigation:* pin the exact version (no `^`), update deliberately and with tests; BlockNote
   only behind an `EditorAdapter` in the frontend. The backend only knows the block format
   `{id, type, props, content, children}`.
2. **Licence:** core MPL-2.0 (usable commercially/closed-source; changes *to BlockNote files*
   remain MPL). The `@blocknote/xl-*` packages (among others PDF/DOCX/ODT export) are GPL-3.0 or
   paid → **do not use**, build export ourselves. The only source for this split is the README;
   the LICENSE files still need to be checked.
3. **Block IDs on split/merge/paste:** the docs say "a block will keep the same ID from when it's
   created until it's removed", but not *which* block keeps the old ID on a split (Enter in the
   middle of the text) or merge (Backspace at the start). → **Prototype test as the first step of
   phase 1.** In the worst case a split looks like "update + create" – the history stays correct,
   only the lineage "this paragraph descends from that one" is missing.
4. **Growth of the history:** uncritical with snapshots of small blocks; large blocks (tables,
   code) could become noticeable. Measure rather than optimise up front.
5. **No plain-text files:** content cannot be edited with other editors/Git. Export (Markdown
   lossy, JSON lossless) should come early, so that there is no data trap.
6. **The AI assistant developing the app cannot operate the desktop app itself:** development and
   tests run in a Linux container; the frontend can be checked in the browser, the native window
   cannot.

## 9. Open questions

None at the moment. (Resolved: title → 6.1a, context window → 6.4, tags → 6.5a, deletion → 6.5b,
export → 6.7, platforms → 7.)

## 10. Proposed phases

1. **Foundation:**
   0. *Spike:* check BlockNote's ID behaviour on split, merge, paste, move and undo/redo
      automatically (Playwright in the browser) and document it.
   1. Tauri + React + BlockNote, migrations, create/edit/save documents, anchor time, simple
      timeline. Block diff + history in the backend with tests.
2. **Context:** sidebar (close in time, edited at the same time), history view with time slider.
3. **Connections & search:** `docLink` + `tag` with suggestion menus, backlinks, FTS5 search,
   export.
4. **Polish:** keyboard shortcuts, packaging/signing for macOS, Windows, Linux.

## 11. Editor decision: BlockNote instead of Blok

| | BlockNote | Blok |
|---|---|---|
| Basis | ProseMirror + Tiptap | Fork of Editor.js (since 11/2025) |
| Adoption (06.12.2026) | ~10.4k stars, 800 forks; Tolaria's editor | ~60 stars, 1 fork |
| Funding | NLnet, EU "Open Internet Stack", feature sponsors (XWiki, DINUM) | none found |
| Version | 0.57.1 (pre-1.0) | 3.0.0 |
| Licence | MPL-2.0 (core), `xl-*` GPL-3.0/commercial | Apache-2.0 |
| Stable block IDs | documented | not found documented |
| Changes per block | `getChanges()` with block, previous state, source | `onChange`; block ID in the event not verified |
| Mentions / custom inline elements | official example + suggestion menu | no mention tool; inline API not verified |

Decisive: adoption/funding (bus factor), documented ID stability and the ready-made basis for
`docLink`. The price: pre-1.0 instability and larger dependencies.

## Sources

- Tolaria stack/storage: README and `docs/ARCHITECTURE.md` in
  <https://github.com/refactoringhq/tolaria> (read on 06.12.2026).
- BlockNote: <https://github.com/TypeCellOS/BlockNote> (README, releases) and
  <https://www.blocknotejs.org/docs/> (document-structure, supported-formats,
  manipulating-content, collaboration, reference/editor/events, extensions, example
  suggestion-menus-mentions), read on 06.12.2026. Almost everything comes from project sources;
  an independent indication of practical suitability is its use in Tolaria.
- Blok: <https://blokeditor.com/docs/> and <https://github.com/JackUait/blok>, read on
  06.12.2026.
- Sync in the app (6.21c), read on 22.12.2026: Apple
  [TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)
  (revision of 06.10.2026) and Microsoft's
  [Windows Firewall rules](https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules).
- SQLite/FTS5, rusqlite, Tauri internals: from training knowledge, not separately verified.
- Library location, backups, attachments (6.11): sqlite.org, read on 10.12.2026 –
  <https://www.sqlite.org/wal.html>, <https://www.sqlite.org/howtocorrupt.html>,
  <https://www.sqlite.org/backup.html>, <https://www.sqlite.org/lang_vacuum.html>,
  <https://www.sqlite.org/intern-v-extern-blob.html>, <https://www.sqlite.org/useovernet.html>.
  All from the SQLite project itself, so no independent confirmation. None of the pages says
  anything about cloud sync services; the warning about them is derived. The paths of
  `app_data_dir` per operating system and the OneDrive note: training knowledge, not verified.
- vCard (6.10): RFC 2426 (3.0), RFC 6350 (4.0) and the Apple extensions from training knowledge,
  not checked against the texts. Not tried: importing the generated file into Apple Contacts,
  Google Contacts or Outlook.
- Background mode (6.8): Tauri guide <https://v2.tauri.app/learn/system-tray/>, docs.rs for
  `tauri` 2.13.0 (`TrayIconBuilder`, `WindowEvent`, `CloseRequestApi`, `RunEvent`), plugin docs
  <https://v2.tauri.app/plugin/single-instance/>, read on 06.12.2026. `RunEvent::Reopen` is
  missing from the Linux view on docs.rs and was checked in the source of tauri 2.13.0, as were
  the ⌘Q behaviour in tao 0.38.0 and the panic in `libappindicator-sys` 0.10.0. GNOME shows no
  tray icons without the AppIndicator extension: Red Hat bug 1709401, GNOME issue
  gnome-shell#1014 (both older; current state of the distributions not checked).
- MCP (6.9): specification
  <https://modelcontextprotocol.io/specification/2025-11-25/basic/transports> (Streamable HTTP,
  origin check, authentication), source and README of `rmcp` 3.12.1
  (`StreamableHttpServerConfig`: host check loopback-only by default, origin check can be turned
  off), read on 09.12.2026. Both come from the MCP project, so no independent confirmation.
  Command for Claude Code according to <https://code.claude.com/docs/en/mcp>; verified with
  Claude Code 2.1.340 (`claude mcp list` → connected, an agent run with
  `list_notes`/`context_around`).
  Heading levels 1–6 and default props checked in the source of `@blocknote/core` 0.57.
