# Spike: block IDs in BlockNote 0.57.1

**Question:** Does BlockNote keep block IDs stable during typical edits? The block history
depends on it (ARCHITECTURE.md, risk 3).

**Method:** `spikes/blocknote-ids/run.mjs` starts a minimal Vite/React editor
(`@blocknote/react` + `@blocknote/mantine` 0.57.1) and performs real keyboard input in Chromium
(Playwright). For each scenario it logs the document tree before and after, plus the
`getChanges()` list. Run with: `npm install && PLAYWRIGHT_PATH=<path> node run.mjs`.

Run on 06.12.2026, Chromium headless, Linux.

## Result

| Edit | Behaviour of the IDs |
|---|---|
| Enter **in the middle** of the text | The block **before** the cursor keeps its ID and the start of the text; the rest moves into a **new** block (new ID). `getChanges`: `insert` + `update`. |
| Enter at the **start** | New empty block before it (new ID); the original block is unchanged. |
| Enter at the **end** | New empty block after it (new ID). |
| Backspace at the start / Delete at the end (merge) | The **upper** block keeps its ID and receives the text; the lower one is deleted (`delete` + `update`). |
| Outdent/indent (Shift+Tab) | ID stays, only `move`. |
| Change type (`# ` → heading) | ID stays, only `update`. |
| Move (`moveBlocksDown`) | IDs stay, only `move`. |
| Delete, then Ctrl+Z | **The same ID** comes back (`insert` with `source: undo`). |
| Pasting text into a block | Target block keeps its ID (`update`, `source: paste`). |
| Cut + paste as a new block | The pasted block gets a **new** ID. |

No scenario produced duplicate IDs.

## Consequences for the design

- The assumption "ID = identity of a block" holds. The block history in ARCHITECTURE.md stays
  as designed.
- Splitting starts a new history for the split-off part; the original block shows an `update`
  (shortened text). Merging shows an `update` on the upper block, and the lower one ends with
  `delete`. So there is no lineage ("paragraph B came from A"); accepted.
- Undo after delete continues the same ID: in the history a `delete` is followed by another
  version. Reconstruction must therefore allow versions that reappear **after** a `delete`
  (the query "last version ≤ T" covers this).
- Cut/paste (including moving via the clipboard) appears as `delete` + `create` with a new ID.
  The history is not lost; it just stays attached to the old block.

## Not tested

- Drag & drop via the side handle, multi-selection of whole blocks, pasting several blocks from
  external sources (HTML/Markdown), tables.
- Multi-step undo/redo and its interaction with saving in Rust.
- Other engines (WebKit on macOS/Linux in Tauri, WebView2 on Windows).

## Raw data

The test text is German: „Hallo Welt“ = "Hello world", „Zweiter Absatz“ = "Second paragraph",
„Punkt A“ = "Item A", „Kind A1“ = "Child A1". "nein" = no.

| Scenario | Before | After | getChanges() | duplicate IDs |
|---|---|---|---|---|
| Split: Enter in the middle of „Hallo| Welt“ | dfe47b25:"Hallo Welt" · c156c18a:"Zweiter Absatz" · fe542182:bulletListItem "Punkt A" · d4320bfa:  bulletListItem "Kind A1" | dfe47b25:"Hallo" · 480c7dab:" Welt" · c156c18a:"Zweiter Absatz" · fe542182:bulletListItem "Punkt A" · d4320bfa:  bulletListItem "Kind A1" | insert:480c7dab(local), update:dfe47b25(local) | nein |
| Split: Enter at the start of „|Hallo Welt“ | 328a9fa2:"Hallo Welt" · c3d91013:"Zweiter Absatz" · 85cb492a:bulletListItem "Punkt A" · 5bfbbbfd:  bulletListItem "Kind A1" | dfbf4b8c:"" · 328a9fa2:"Hallo Welt" · c3d91013:"Zweiter Absatz" · 85cb492a:bulletListItem "Punkt A" · 5bfbbbfd:  bulletListItem "Kind A1" | insert:dfbf4b8c(local) | nein |
| Split: Enter at the end of „Hallo Welt|“ | cfa63e83:"Hallo Welt" · 48c2f525:"Zweiter Absatz" · 6be814f6:bulletListItem "Punkt A" · 4dd3615c:  bulletListItem "Kind A1" | cfa63e83:"Hallo Welt" · f87c2cb0:"" · 48c2f525:"Zweiter Absatz" · 6be814f6:bulletListItem "Punkt A" · 4dd3615c:  bulletListItem "Kind A1" | insert:f87c2cb0(local) | nein |
| Merge: Backspace at the start of „|Zweiter Absatz“ | 1a3772d1:"Hallo Welt" · 7cfb750f:"Zweiter Absatz" · 95c2a7b9:bulletListItem "Punkt A" · e08eb629:  bulletListItem "Kind A1" | 1a3772d1:"Hallo WeltZweiter Absatz" · 95c2a7b9:bulletListItem "Punkt A" · e08eb629:  bulletListItem "Kind A1" | delete:7cfb750f(local), update:1a3772d1(local) | nein |
| Merge: Delete at the end of „Hallo Welt|“ | 44e3340f:"Hallo Welt" · 46ed9418:"Zweiter Absatz" · ad08e69d:bulletListItem "Punkt A" · 9dd90c05:  bulletListItem "Kind A1" | 44e3340f:"Hallo WeltZweiter Absatz" · ad08e69d:bulletListItem "Punkt A" · 9dd90c05:  bulletListItem "Kind A1" | delete:46ed9418(local), update:44e3340f(local) | nein |
| Outdent: Shift+Tab in „Kind A1“ | 39817ed2:"Hallo Welt" · e0ce03d6:"Zweiter Absatz" · 6854a177:bulletListItem "Punkt A" · ca9b4f4d:  bulletListItem "Kind A1" | 39817ed2:"Hallo Welt" · e0ce03d6:"Zweiter Absatz" · 6854a177:bulletListItem "Punkt A" · ca9b4f4d:bulletListItem "Kind A1" | move:ca9b4f4d(local) | nein |
| Change type: type „# “ at the start | 453d84e7:"Hallo Welt" · 2db2c944:"Zweiter Absatz" · 0e5f9edb:bulletListItem "Punkt A" · 1aa96a23:  bulletListItem "Kind A1" | 453d84e7:"Hallo Welt" · 2db2c944:heading "Zweiter Absatz" · 0e5f9edb:bulletListItem "Punkt A" · 1aa96a23:  bulletListItem "Kind A1" | update:2db2c944(local), update:2db2c944(local), update:2db2c944(local) | nein |
| Move: moveBlocksDown on „Hallo Welt“ | 042d480d:"Hallo Welt" · 02c098f8:"Zweiter Absatz" · f8f498cc:bulletListItem "Punkt A" · 9e72943a:  bulletListItem "Kind A1" | 02c098f8:"Zweiter Absatz" · 042d480d:"Hallo Welt" · f8f498cc:bulletListItem "Punkt A" · 9e72943a:  bulletListItem "Kind A1" | move:02c098f8(local) | nein |
| Delete + undo: remove „Zweiter Absatz“, then Ctrl+Z | cfea0c52:"Hallo Welt" · a3fed8c9:"Zweiter Absatz" · 1e52c093:bulletListItem "Punkt A" · a3fa7495:  bulletListItem "Kind A1" | cfea0c52:"Hallo Welt" · a3fed8c9:"Zweiter Absatz" · 1e52c093:bulletListItem "Punkt A" · a3fa7495:  bulletListItem "Kind A1" | delete:a3fed8c9(local), insert:a3fed8c9(undo) | nein |
| Copy & paste: text of „Hallo Welt“ (Ctrl+A, Ctrl+C) at the end of „Kind A1“ | 060849bd:"Hallo Welt" · df00327d:"Zweiter Absatz" · 62fa168c:bulletListItem "Punkt A" · a479addd:  bulletListItem "Kind A1" | 060849bd:"Hallo Welt" · df00327d:"Zweiter Absatz" · 62fa168c:bulletListItem "Punkt A" · a479addd:  bulletListItem "Kind A1Hallo Welt" | update:a479addd(paste) | nein |
| Cut & paste: „Zweiter Absatz“ (select block, Ctrl+X, paste at the end) | f75d2fd5:"Hallo Welt" · d042f71c:"Zweiter Absatz" · 17d85edc:bulletListItem "Punkt A" · e06e73a5:  bulletListItem "Kind A1" | f75d2fd5:"Hallo Welt" · d042f71c:"" · 17d85edc:bulletListItem "Punkt A" · e06e73a5:  bulletListItem "Kind A1" · 85bf364a:  bulletListItem "Zweiter Absatz" | update:d042f71c(local), insert:85bf364a(local), update:85bf364a(paste) | nein |
