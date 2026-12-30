# Weile – UI & interaction (draft v0.1)

Complements [ARCHITECTURE.md](ARCHITECTURE.md). Records the decisions about the user interface.

> The app's UI is available in English and German (F24, see "Language" below). Labels are given
> in English, with the German original in parentheses where it helps to find it in the code: the
> German text is the translation key there. Date input understands both languages.

The decisions are based on a clickable mock-up with sample data that the project owner confirmed
as suitable. The mock-up itself is not published.

## 1. Basic layout

Two views:

- **Home view = timeline** (full width).
- **Document view = editor + context sidebar** (on the right). Back to the timeline via a back
  arrow or `Esc` (unless the editor has a menu open).

```
Home view:                         Document open:
┌──────────────────────────────┐   ┌──────────────────────┬──────────┐
│  [+ New]           Search    │   │ ← Timeline           │ Context  │
│ ┃ Today · Sat 6 Dec          │   │ Title                │          │
│ ┃  14:32 Weile architecture  │   │ Editor …             │          │
│ ┃  11:05 Call with the club  │   │                      │          │
│ ┊  — 3 days —                │   │                      │          │
└──────────────────────────────┘   └──────────────────────┴──────────┘
```

## 2. Timeline (home view)

- **List grouped by day** (time, title or anchor time, tags, start of text) as the main
  presentation.
- **Narrow time axis drawn to scale on the left edge:** shows density. A band shows which period
  is currently visible in the list; the "now" marker is a triangle next to the line. Clicking
  creates a document at that point in time (jumping by click/drag still open). Large gaps are
  collapsed in the list as "— 3 days —".
- **Zoom levels of the axis** (19.12.2026, remembered): "Time axis: Week · Month · Year · All"
  above the axis ("Zeitachse: Woche · Monat · Jahr · Alles"), default **Month**. The level only
  sets how much time fits on the axis; the list itself is never filtered. The axis shows a window
  of that length that follows the band: it stays put while the band fits (with a little margin)
  and re-centres on the band once it leaves; near today it stays anchored at the top so "now" is
  visible. "All" is the whole range, as before (oldest document to today).
  - Up to 10 days: each day labelled with its weekday ("Mo 14."). Up to 62 days: fine day ticks,
    labels only on Mondays and on the first of a month (emphasised). Longer: months, January as
    the year.
  - Up to 62 days every document is a dot; longer windows show one **bar per week** whose length
    is the number of documents relative to the busiest week in the window ("Bars = notes per
    week" under the axis). With a search, weeks with hits are blue, the others grey.
  - The ends of the axis carry the year when it is not the current one.
  - Reason: with everything on one axis a year of notes leaves about 1.4 px per day, so dots merge
    into a line and clicks can no longer hit a day. A from–to filter was rejected: it hides the
    context the timeline is for, and jumping already exists ("Go to").
  - Hidden in narrow windows (< 700 px) together with the axis.
- **Back to where you were** (25.12.2026): leaving a note with Back, Close or `Esc` returns to the
  same entry of the list and to the same search. The place is remembered by entry, not by pixels, so
  notes that arrive above it in the meantime do not shift it. The "Timeline" tab starts at the top
  without a search. Nothing is kept after quitting.
- Entries without a title show the start of the text instead. Tags appear as chips, not
  additionally in the start of the text (except in search results).
- A calendar grid (week/month) may come later as an additional view.

## 2a. Header bar (rework 13.12.2026)

- (Since then Topics, Links and Graph were added: Timeline, Topics, Links, Tasks, People, Graph.)
- On the left, tabs **Timeline**, **Tasks** (Aufgaben) and **People** (Personen) (the active one
  is highlighted; in a document Timeline counts as active, on a person page People); on the right
  "Search … ⌘K" (not on the timeline, which has its own search field), a **"…" menu** with Trash,
  Backups, Library location, "Export everything", "Settings" and "Keyboard shortcuts", then
  "+ New". The former "← Timeline" / "← People" buttons are gone.
- In the document header: "History" and a "…" menu with "Move to trash".

## 3. New document

- **Toolbar above the note** (13.12.2026): on the left "← Back" (previous view, like
  `Ctrl/⌘ + [`), on the right the save status ("Saved ✓" / "Save" / "Saving …" /
  "Not saved – try again"; clicking or `Ctrl/⌘ + S` saves immediately, otherwise Weile saves
  automatically), "History", "Open in new window", "…" and "✕ Close" (main window: to the
  timeline; note window: closes the window). In narrow windows icons only.

- **"+ New"** in the home view and **`Cmd/Ctrl+N`** everywhere: new document, anchor time = now,
  cursor right **in the editor** (title optional).
- **Empty notes disappear again** (13.12.2026): leaving a new note without typing anything leaves
  nothing behind; it is deleted without a trace and removed from "Back". This only applies if it
  **never** had content (no title, no text, no tag/link, no attachment, in no earlier version
  either); empty paragraphs, list items or a changed anchor time do not count as content. A note
  that was deliberately emptied stays, with its history. On start-up the app cleans up such notes
  in case it was previously quit or crashed with an empty note open.
- **Clicking a point on the time axis/timeline**: new document with exactly that anchor time
  (for appointments recorded after the fact).
- **System-wide quick note (implemented):** `Ctrl/⌘ + Alt + N` (configurable in the keyboard
  shortcut overview, by recording) brings the main window to the front and creates a document at
  the **moment of the key press**; the cursor is in the editor. Deviation from the draft: no
  separate quick-note window, but the normal document in the main window, so the note has its
  context sidebar right away.
  - Works **as long as the app is running**: also when minimised and after closing the window,
    because the app then keeps running in the background (see section 3a).
  - **Linux X11 only:** according to its README the plugin (`global-hotkey`) supports
    "Linux (X11 Only)"; under Wayland the overview shows a notice. If the combination is taken by
    another program, the error is shown there and the old shortcut stays active.
  - Verified: under X11 (Xvfb + `xdotool`) end to end; macOS/Windows only built, not operated.

## 3a. Background, tray and quitting

Decided on 06.12.2026, the same on all three platforms:

- **Closing only hides the window**, the app keeps running (default). Can be turned off in
  Settings `Ctrl/⌘ + ,` ("Keep running in the background when the window is closed").
- **On the first close** the window stays open and asks once: "Keep running in the background"
  (preselected), "Quit" (turns the setting off) or "Cancel". No system notification, so no extra
  plugin.
- **Bringing it back:** tray icon (Windows: left click; everywhere: menu "Open Weile"), on macOS
  also the Dock icon, and everywhere starting the app again (only one instance runs).
- **Tray menu:** "Open Weile", "New note" (like the system-wide shortcut), "Quit". On macOS as an
  icon in the menu bar; the Dock icon stays.
- **Quitting:** tray menu, `Ctrl/⌘ + Q` (in note windows too) and "Quit Weile" in the command palette (both only in the
  desktop app). Everything pending is saved before quitting, in every open window. Meanwhile the windows take no
  input; if it takes longer than a moment, they show "Quitting Weile …".
- **If something is not saved,** Weile asks before quitting, in the window with the text, also if that was hidden: "Not everything
  is saved", with the title and beginning of each text from all windows, or that a window does not respond. "Copy text" leaves
  the question open, "Quit anyway" quits, "Cancel" (focused, also Escape) leaves everything as it was. If saving succeeds
  meanwhile, the question says so and the button reads "Quit". The dialog "New task", a half-typed birthday or due date and a
  new calendar that is not added yet count too. Closing a note window asks the same, with "Close anyway".
- On Linux the tray icon may be invisible (GNOME without the AppIndicator extension). Then
  starting again, the shortcut (X11 only) and `Ctrl + Q` remain.

## 4. History

- **Phase A – time slider** above the document: dragging shows the state at the chosen time,
  read-only; changed blocks are highlighted in colour, blocks removed in that step appear with a
  red background and struck through at their old position (F6). The bar shows the counts
  ("2 blocks new or changed", "1 block removed"). "Restore this state" for single blocks or the
  whole document (restoring = a new version, nothing is overwritten).
- **Phase B – per-block history** (implemented): hovering a block shows a clock in the side menu
  on the left edge (next to + and the drag handle); via keyboard `Ctrl/⌘ + Shift + H` for the
  block with the cursor. Opens a dialog (rather than a popover, so it works well by keyboard) with
  all versions, newest first: time, status (Created/Changed/Current/Removed), block type or type
  change, word diff against the previous version (new highlighted, removed struck through) and
  "Restore this version". Only in editable documents.

## 5. Context sidebar

- Sections: **Close in time** (selector ±1 h … ±1 month next to the heading, default ±12 h;
  shared tags highlighted), **Edited in parallel**, **Backlinks**, **People**.
- Each document appears only once: if it already appears further up, it gets a note there
  ("edited in parallel", "links here") instead of a second card.
- **Click** on an entry: a preview expands in the sidebar (read-only).
- **Double-click** (or "Open" in the preview): switches to the document; history as in a browser
  (`Cmd/Ctrl+[` / `]`).
- **Open beside:** `Cmd/Ctrl+click` on an entry or "Open beside" in the preview opens the document
  in a second column on the right, both editable. In the command palette `Cmd/Ctrl+Enter` (or
  `Cmd/Ctrl+click`) does this while a document is open.
  - The sidebar gives way to the second column in the meantime. Each column scrolls on its own;
    below 900 px width they are stacked.
  - Header of the second column: **⇄** swaps the sides, **Open alone** makes it the main
    document (with sidebar), **×** closes it. No "…" menu (Move to trash) in the second column.
- **Separate window** (13.12.2026, desktop only): icon (window with arrow) next to "History",
  **right-click** on a note in the timeline or sidebar (menu "Open", "Open beside",
  "Open in new window"), "…" → "Open in new window" in the note, or "Open note in new window" in
  the command palette. From the timeline and sidebar the main window stays where it is; if it shows
  the note itself, it goes back to what it showed before (also when a note window opened it). The note opens in its own window (window
  title = note title). Each note has at most one window: if it is opened again (timeline, link,
  task, beside), its window comes to the front. Links and people in the note window open in the
  main window; "Open in main window" brings them back. Saving in the window reloads the timeline
  in the main window. Closing saves; a note that never had content disappears. Note windows do
  not keep running in the background.
  - The same document cannot be open in both columns.

## 6. Anchor time in the document

- **Large timestamp above the title** (e.g. „Samstag, 6. Dezember 2026 · 14:32“), below it the
  optional title, below that the tags in small type. Without a title the time is the heading.
- Clicking the timestamp opens a date/time picker with **text input** („gestern 15 Uhr“ =
  yesterday 3 pm, „Mo 9:00“, „vor 2 Stunden“ = 2 hours ago; in English "yesterday 3pm",
  "Mon 9:00", "2 hours ago"). Our own recognition for the most common patterns, German and English
  in either UI language (`src/lib/time.ts`).
- If the document's time zone differs from the current one, it is shown as well.

## 7. Search

- **Search field at the top of the timeline:** filters the list while typing, order stays
  chronological; hits highlighted in the start of the text; the **time axis at the edge marks
  when there are hits**. Supports `#tag` as a filter.
- **Command palette `Cmd/Ctrl+K`** (everywhere): find documents by title/content and open them
  directly, plus commands ("New document", "Go to yesterday", "Trash", "Export").
- Both use the same FTS5 search in the backend.
- *Go to date (F5):* in the palette "Go to yesterday" and "Go to date …" (fills „gehe zu “
  = "go to" into the field). If the input is recognised as a day („gestern“, „3.11.“,
  „letzten Montag“, „3. November 2025“, optionally preceded by „gehe zu“), "Go to Monday,
  3 November 2025" is the first entry. The timeline then scrolls to the day row, highlights it
  briefly and focuses it. If there is nothing on that day, a notice with "Create document for this
  day" appears in its place.
- *Implementation (phase 3):* `Ctrl/⌘+K` is caught in the capture phase and therefore takes
  precedence over editor shortcuts. With no input the palette shows the 8 most recently edited
  documents. On closing, focus returns to where it was before.

**Back into a list** (30.12.2026): Back from a note or person returns to the same search, filter (tag or company) and place in
Links, Topics and People, as in the timeline; closing a topic does so in Topics. The tab itself starts empty.

## 7a. Deleting & trash (phase 3)

- "…" → "Move to trash" in the document header moves it to the trash, goes to the timeline and
  shows a notice with **Undo**. The notice goes as soon as the document is no longer in the trash (restored or deleted for good, here
  or elsewhere).
- Trash view (header bar or palette): Restore, "Delete permanently …" and "Empty trash". Both are
  **confirmed on the button itself** (second click), not in a system dialog.
- Anyone who reaches a document in the trash via "Back" sees it read-only with "Restore".

## 7a1. Tasks

- Tasks are written in the document as a checklist (`/` → "Checklist"). In addition there is a
  **"New task" dialog** (19.12.2026) for capturing a task without writing a note first. It opens
  from:
  - the "+ Task" button in the "Tasks" view,
  - `Ctrl/⌘ + Shift + N` inside the app,
  - the command palette: the command "New task", or typing `Aufgabe: …` / `Task: …` / `Todo: …`,
    which opens the dialog with that text,
  - a system-wide shortcut, default `Ctrl/⌘ + Alt + Shift + N`, configurable under Settings →
    General like the quick note (same limits: app must be running, Linux X11 only),
  - the tray menu entry "New task".
- In the dialog: one line of text; `#tag` becomes a tag. A **due date at the end of the text** is
  recognised with the same parser as the due picker („… morgen 10 Uhr“, „… bis Fr“, „… by
  tomorrow“). Filler words before it (bis, am, um, by, on, at, …) go with it. It is shown as a chip
  „Fr., 25. Dez. 14:00 (aus „bis Fr 14 Uhr“)“; × keeps the words as text instead. Only the end of the
  text counts, a bare number does not („Kapitel 3“), and at least one word must remain. "Choose …"
  sets the due date by hand with the due picker, which overrides the recognised one.
- **Where it goes:** by default a new note at the moment the dialog was opened (for the global
  shortcut: the moment of the key press). "Choose note …" searches notes and topics (topics first,
  then by closeness in time) and appends the task at the end of the chosen one. This also works for
  a note that is open in an editor, in this or another window: the task appears there live
  (before a trailing empty paragraph), and nothing typed in the meantime is lost. After creating: a notice "Task created." with "Open", and the task
  list reloads. In the task list, an untitled note whose only task repeats its own text is headed
  „Note“ with its time instead.
- "Tasks" view (tab in the header bar or palette): open tasks grouped by document, newest
  document first. Clicking the document header opens the document.
- Check off directly in the list. The task stays struck through until the view is opened again,
  so a misclick can be undone immediately.
- What changes elsewhere (another device, a note window, an agent) appears while the view is open; rows stay where they are, new ones
  are added. While something is being edited in the list, it waits. The trash view follows too.
- "Done (n)" is collapsed and shows the most recently checked tasks with document and time.
- Clicking a task in the list opens the document and jumps to it (cursor at the end, brief
  highlight); checking off only happens via the checkbox.
- Document cards in the timeline and sidebar show "☐ 2" (open tasks) and the next due date, e.g.
  "☐ 2 · yesterday"; red if overdue, blue if today.
- **Due date:** in the document via `/` → "Due date"; a picker opens with text input
  („morgen“ = tomorrow, „Fr 14 Uhr“ = Fri 2 pm, „nächste Woche“ = next week, „3.1.“) and quick
  picks (Today, Tomorrow, Friday, Next week). A chip "📅 tomorrow" is inserted. Clicking the chip
  changes the date; remove it by deleting the chip. Overdue chips are red, today's blue, those of
  checked tasks grey.
- In the task view, tasks with a due date are at the top in "Overdue", "Today", "Upcoming" (by
  date, with document name), below them "No due date" by document. The due date can be set,
  changed or removed on every open task.
- **Layout of the list** (17.12.2026): sections (Overdue, Today, Upcoming, No due date; or the
  phases) have a heading with the number of tasks and collapse when clicked. Within a section,
  documents are slim header rows (title, time, ▾ to collapse; collapsed ones show "3 tasks") in
  one shared card instead of a card per document. What is collapsed is remembered (setting
  `tasks.collapsed`; a collapsed document stays collapsed in every section). The empty "📅 Due …"
  button only appears when pointing at the task or focusing it with the keyboard (always on touch
  screens). With "By phase" the phase chip next to the task is left out (the heading says it).
- **Sort order** (selection in the header, remembered in the setting `tasks.sort`, 17.12.2026):
  - "By due date" (default): as described above.
  - "Newest documents first" / "Oldest documents first": all open tasks grouped by document,
    without the due-date sections; due chips stay visible.
  - "By phase": sections In progress, Waiting, Open, each grouped by document (newest first). A
    task checked off here stays in its section until the view is opened again.
  - The board uses the same order within its columns ("By phase" there sorts like "Newest
    documents first"); "Done" stays sorted by when tasks were checked off.
- **List / Board** switch in the header of the task view; the choice is remembered (setting
  `tasks.layout`).
  - Board: columns Open, In progress, Waiting, Done (side by side; in narrow windows two per row
    or stacked). Cards show text, document, due date and a "…" menu ("Move to …", "Archive").
    Drag a card into another column to change its phase; the menu does the same without a mouse.
    "Done" has "Archive all".
  - In the list, "In progress" and "Waiting" appear as a chip next to the task text.
  - "Archive" (collapsed, below list and board) lists archived tasks with "Restore" (back to Done).
- **Phase in the document:** a chip after the task text ("In progress", "Waiting", "Archived").
  Set it via `/` → "In progress" / "Waiting" (turns the block into a task if needed) or the board.
  Clicking the chip opens a menu with all phases and "Remove status"; choosing "Done" or
  "Archived" also ticks the checkbox. A chip that does not match the checkbox is drawn faded and
  struck through (the checkbox wins).
- **Reminders** (desktop): system notification "Due: Get prices – in "Wattturnier"" at the due
  time, for all-day tasks at the configured time; several at once as a combined notification.
  Clicking opens the task view. Settings (`Ctrl/⌘ + ,`, group "Tasks"): on/off, time for all-day
  tasks, "Test notification" to check whether the system shows notifications. The time is the same on all paired devices, on/off is not.

## 7b. Export (phase 3)

- "…" → "Export everything …" in the header bar or palette first opens the system's folder
  dialog, starting in the last chosen folder (initially Downloads). A new folder
  `weile-export-YYYY-MM-DD_HHmm` is created in it; its path is then shown as a notice. Cancel →
  "Export cancelled.", nothing is written. "Export people as vCard" writes to the same target
  folder without asking.

## 7c. People

- **"People" tab in the header bar** (and command palette: "Open people", "New person",
  "Export people as vCard"). The list is **grouped by company** ("No company" last), within that
  by last name. One field (`/`) for searching and creating: searches name, company, department,
  position, email, phone, city; a selector for one company or "No company". vCard import and
  export in the "…" menu next to the heading.
- **Creating:** if no name matches exactly, "Create new person "…"" appears. Enter opens the
  exactly matching person, otherwise the first hit, otherwise creates one; the person page opens
  with the cursor in the first name. Deliberately no empty "+ New" as for documents, so that no
  nameless entries are created.
- **Person page:** form in sections (name, organisation, email, phone, address, web, more).
  Saves automatically (0.5 s after the last input and when leaving a field). Company and
  department suggest existing values, departments matching the company. Birthday as „6.12.1980“
  or „6.12.“; invalid input is marked and not saved. On the right: "Notes with …" (click opens)
  and "History" (what changed when).
- **In the text:** `@` suggests people and documents; "Create new person "…" and mention" if no
  name matches exactly. Mentions are green (document links blue, tags orange); clicking opens the
  person.
- **Document sidebar:** section "People" with company · department · position, and if different
  "then: …" (state at the anchor time, see ARCHITECTURE.md 6.10).
- **Deleting** as for documents: trash with "Undo"; the trash has its own "People" section.

## 7c1. Topics (16.12.2026)

- **Why:** some notes have no meaningful point in time: what holds for a project, a club, a
  recurring event. Pinned to the day they were written, they sink in the timeline. A topic is a
  document **without anchor time**. Name: „Themen“ / "Topics" (the user doubted "glossary").
- **"Topics" tab** after Timeline (command palette: "Open topics", "New topic"). One field (`/`)
  for searching and creating, as for people: Enter opens the exact match, otherwise the first hit,
  otherwise creates "…". Each entry shows open tasks and "N notes, latest {day}" or "not linked
  from any note". Sorted by the latest edit or mention. Narrow windows stack the line below.
- **Topic page:** a "Topic" chip instead of the anchor time (tooltip explains it), placeholder
  "Name of the topic". Sidebar: "Notes on this topic" (notes linking here, newest first),
  "Related topics" (topics linking here) and People; no "Close in time" / "Edited in parallel".
  Back/Close/Esc return to the topic list; the Topics tab stays highlighted.
- **Converting:** "…" menu → "Convert to topic (no point in time)" / "Convert to note (with point in
  time)". The anchor time is kept, so a note converted back lands where it was.
- **`@` menu** in groups: People, Topics, Documents, then "Create": "New person "…"" and "New
  topic "…"" only when no person or topic name matches exactly. Topics come before documents.
- **Search:** topic hits stand in a "Topics" section above the timeline hits; in the palette
  topics are labelled "Topic" instead of a date.
- **Export:** `Thema_<title>.md` (English UI: `Topic_<title>.md`) with `kind: "topic"` in the front matter.
- No sub-topics or folders: relations are links (`@`) between topics.

## 7c1a. Canvas (26.12.2026, unreleased)

- **Why:** some thoughts are easier to arrange than to write down one below the other. Deliberately small: cards, notes, arrows.
- **No tab of its own:** there are already five, and a canvas has a point in time. It is created with "▾" next to "+ New" →
  "Canvas (cards and arrows)" or "New canvas" in the palette, and stands in the timeline with a "Canvas" chip. "+ New" and `Ctrl/⌘ + N`
  still create a note with one click.
- **Cards:** double-click on the surface or "+ Card"; double-click or Enter edits, Esc or a click beside it ends. A new card left
  empty disappears. "+ Insert note" places a note, topic or canvas as a card; double-click or ↗ opens it, and it lists the
  canvas among its backlinks.
- **Arrows:** drag one of the four points of a card onto another card, or "Draw arrow" and click the target (Enter on the
  keyboard).
- **Moving about:** drag the surface or scroll; `Ctrl/⌘` + scroll or pinch zooms; + / − / ⤢ at the bottom right.
- **Keyboard:** Tab goes through arrows and cards, arrow keys move a card (`Shift`: further), Del deletes, `Ctrl/⌘ + Z` undoes.
- History, versions of one card, conflicts, trash and read-only work as in a note. Export: a Markdown list of cards and one of arrows, with
  `kind: "canvas"`; the positions are in the JSON file.

## 7c1b. Links (30.12.2026, unreleased)

- **Tab "Links"**, between Topics and Tasks: all saved links from notes and topics, newest first. The sixth tab is on purpose: a collection
  is only useful if it is one click away.
- **One field** to search and add (`/` focuses it). A pasted address is saved at once, in the topic "Saved links" ("Linksammlung"); title and
  description follow. An address that is already there is shown instead of saved twice. Typed addresses (also without `https://`) are saved
  with Enter.
- **Each link:** title (opens the browser), description, site, date, the note it stands in (jumps to the place), tags. "…": Edit, Fetch
  again, Copy address, Delete (asks; the note's history keeps it).
- **Tags:** entered in the form, separated by commas or spaces, existing ones are suggested. The row below the field filters by one tag; a
  click on a link's tag does the same. `#name` in the field searches too. With `#privat` the form says that the whole note is hidden from agents.
- **No title?** The site's name stands there with "Title not available, enter it yourself"; the reason is in the tooltip.
- **In a note:** an address pasted into an empty line becomes a card and writing goes on below. Pasted into a sentence it stays an ordinary
  link. "Turn into text" makes a paragraph of the card.

## 7c2. Graph (17.12.2026, unreleased)

- **"Graph" tab** after People (command palette: "Open graph"). Notes (blue circle), topics
  (purple square), tags (orange diamond) and people (green ring) as points; links as solid lines,
  tags and mentions as dashed lines. Legend below the filters.
- **Filters** (remembered): Topics, Tags, People, Unconnected, **Time axis**. With the axis,
  notes are ordered left to right by their anchor time, with date lines.
- **Search** "Search the graph …": highlights the hits and lists up to 20 of them as buttons
  (keyboard access). Clicking a note, topic or person opens it; clicking a tag highlights its
  notes ("Highlighted: #tag and its connections", "Clear").
- **Mouse:** drag the background to pan, wheel to zoom, drag a point to move it, hover for name,
  kind and number of connections. + / − / ⤢ (show all) at the bottom right.
- **Local graph** at the top of the context sidebar (notes and topics): the document and what is
  directly connected to it, or "Two steps". **Collapsed by default**: only after
  clicking "Graph" is it loaded and drawn (saves work on every document switch and save).
  Open or collapsed is remembered. "Show in the full graph" opens the
  Graph tab with the document highlighted. Without connections: a hint how to make some.

## 7c3. Unlinked mentions (17.12.2026, unreleased)

- **Document sidebar,** section "People": below the mentioned people, "In the text, but not
  linked" lists people whose name appears in the text (dashed cards): name, the text found,
  "2× in the text", "first name only" for the weaker match. Buttons **Link** (the first
  occurrence becomes a mention) and **Hide** (no longer suggested for this document).
- **Person page:** "Name in the text, not linked" lists notes that contain the name without
  mentioning the person; clicking opens the note, where the sidebar offers "Link".

## 7c4. Calendar subscriptions (17.12.2026, unreleased)

- **Settings → Calendar:** list of subscriptions (name, shortened address, number of events,
  last fetch, error or warnings) with **Rename** and **Remove** (asks once more). "Fetch now"
  updates all. Below: name (optional) and ICS address, **Add calendar** fetches first and only
  adds the calendar if that worked. A hint says the address is secret.
- **Timeline:** past events and those of the next 7 days appear as faint rows (time, title,
  location, number of attendees) between the notes; a checkbox "Show events" above the list
  (only when there are calendars, remembered). Hidden during a search. Events that already have
  a note are not shown; the note stands in for them.
- **Clicking an event** opens a dialog: date and time, location, attendees with checkboxes —
  known people ticked („known“), unknown ones unticked („create new“). "Create note" creates the note,
  ticked unknown attendees as people, and opens the note. Unknown attendees with an email have
  **That's me**: the address is added to your own addresses and the attendee disappears.
- **My email addresses** (Settings → Calendar, below the subscriptions): any number of addresses
  (work, personal …), several at once separated by comma, semicolon or space; each removable with
  ×. Attendees with these addresses are left out of the dialog and of the attendee count in the
  timeline. The same on all paired devices.
- **Sidebar of a note:** "Events" lists events within the sidebar's time window (±12 h by default) around the note's point in time;
  the note's own event is marked „Event of this note“, others offer "Open note" or "Create
  note".

## 7c5. Mail inbox (19.12.2026, unreleased)

- **Settings → Mail inbox**, a group of its own after Calendar. Two hints first: what becomes of
  a mail (subject → title, text with `#tags` and `- [ ]`, attachments, time of sending; checked at
  startup, every 5 minutes and with "Fetch now"), and that the mailbox should be one just for
  Weile, naming the two folders on the server.
- Form: **IMAP server** and **IMAP port** (993) on one row, **Username**, **Password** (always
  empty; the placeholder says „saved – leave empty to keep it“), **Allowed senders** (one address
  per line; comma or semicolon work too), **Check for mail**. Buttons: **Save**, **Test
  connection** (uses what is typed, saves nothing, answers „Connection works · n mails in the
  inbox“), **Fetch now** (only while on), **Remove** (asks once more inline; notes stay).
- Status after a check: „Checked <day>, <time> · n new notes“ or the error in red; below it
  „Not imported:“ with sender and reason for each mail of that check; „n mails imported so far“.
  Two closing hints: TLS only and app passwords for Gmail/iCloud/Outlook, the password is in the
  system keychain; senders can be forged, DMARC, and the closing paragraph „By mail from …“ with
  `#mail`.
- In a note from mail, the last paragraph is in italics: „Per Mail von Name <address> #mail“.
- **With paired devices:**
  - Turning it on while another device fetches asks first: "“PC” is already checking for mail. Should this device take over?" with
    "Turn off there", "Keep on both" (below it: only for different mailboxes) and "Cancel". Escape cancels; nothing is saved then.
  - If both fetch, the section says "“PC” is also checking for mail." with "Turn off there". Afterwards: "Will be turned
    off there once it is connected."
  - The other device says at the bottom of its main window: "The mail inbox is now off here: it is running on another device." with
    "Settings", which leads to the section. Everything entered there stays, only the box is off. Nothing is said if the user
    turned it off there.
  - What is being typed in the form stays when something arrives from the other device; only the box follows.
- **Leaving the settings while saving:** if saving, removing or turning off elsewhere fails afterwards, the message appears in the app and
  names the mail inbox. "Test connection" and "Fetch now" then say nothing.

## 7c6. Sync (22.12.2026, unreleased)

Technical side: ARCHITECTURE.md 6.21c. In the browser
preview the view says that sync is only available in the desktop app.

- **Where:** "…" → "Sync", the palette ("Open sync"), a short group in the settings with the state and
  "Open sync …", and the badge in the header. A view of its own, for the same reason as Backups:
  most actions here have consequences.
- **State in one line** at the top, in plain words, with an icon. What the user has to fix comes
  before everything else, then "Syncing with …", "Synced with Mac · 2 min ago", "Mac not reachable
  for 3 hr". With several devices one reachable device is enough for "Synced"; the others show it on
  their cards. While attachment files are still on their way, both devices say so ("Sending attachments
  to …", "Loading attachments from …") instead of "Synced". Below it: what waits for a decision
  ("To decide" lists the places under the name of their note or person, in the order of the note; a click opens it there.
  Questions about deletions come first and are answered right in the list; an open one is not a difference). A permanent notice says that sync is new, hardly tried on
  real devices, and to make a backup on both first.
- **Changed on two devices:** a mark at the right edge of the block, a button "Choose version" at the title or person
  field, and in the toolbar of the note (beside the name of a person) "2 places changed on two devices" with "View", in little
  space only "2 places" on the button. Its place is always kept free and the toolbar never wraps, so the text does not move;
  meanwhile the other buttons of the note show only their icons, as they always do in little space. All open the same dialog: each version with
  device, time and its differences from the one shown now, and "Use this version" at each, also at the one shown. For a
  deletion: "Keep block" / "Delete block"; if both devices went on editing the block, the other text is listed too, without a
  button: it can be chosen after "Keep block", and "Delete block" deletes it as well. Several are walked through with Back/Continue. The last line says honestly
  where the other version stays; another title or a list of phone numbers cannot be seen afterwards, a deleted block perhaps not. The palette
  has "Show conflicts" only while there are any.
- **Deleted for good on one device, edited on another:** "“Camping” was permanently deleted on Laptop. Independently of
  that, something was changed here." with "Keep" and "Delete permanently …". Which came first is not said, because the app
  does not know. Keeping is the default, and the line below says what it does (also "in the trash"); deleting asks once more
  and names the consequence (all devices, history, possibly changes that have not arrived yet). Escape decides nothing, nor
  does an Enter key held down. If it takes a moment, "One moment …" says so. The questions are in "To decide", also for notes
  that this device no longer shows, and in the toolbar of the open note or person ("Keep or delete?", in little space
  "Deletion?"). If places are open there too, one button opens a menu with both.
- **Text that could not be saved on leaving** is offered with "Copy text" when the note or person is opened again. As long as
  nobody has copied it, the note or person cannot be deleted for good by answering such a question; the button is then there too.
  If copying fails, the text is shown in a field to select, and only then "Discard text" (with a confirmation) is offered.
  The sentence says how long the text is still there: until quitting (which asks), in a note window until that window closes. "Open in main
  window" does not close the window while it has such text.
- **Messages about it** float at the bottom of the main window and can be closed: one per new question (several at once:
  their number) with "View", and one saying how it ended ("Kept: …", "Permanently deleted: …"), with the reminder of what is
  still open unless that was closed. A message that only says "Kept: …" goes by itself after 8 s; the others stay. Never a dialog by itself, and never over the line being typed: the page scrolls so far
  that it stays visible, and the end of every view can be scrolled clear of it. Whoever has the note open while it is deleted
  elsewhere sees only the notice in the note.
- **Problems name their way out:** keychain locked → "Try again"; key missing or unusable, or this
  device was removed → "Create new key …"; port taken → a field for another port. The raw error is
  folded under "Details" and is never the main text.
- **Devices** before **This device** (name, pause), then **Advanced** (port, rejected connections, new
  key) and **Leave**. Each device is a card with its state, advice, "Check everything now", "Sync
  everything again" and "Remove …". Results stay: "Everything matches: 1,234 notes, 56 people, 789
  attachments, checked at 14:32", or how many entries differ with up to five titles, and "Save
  diagnostics …" (no note content). A difference that could not be repaired stays until a later check
  finds none; if only joining again helps, the card says on which device. A clock difference of five minutes or more is mentioned.
- **Nothing found:** after 15 seconds a checklist, most likely cause first (same network, other device
  on, macOS permission, Windows firewall, address by hand).
- **"Add device"** opens this device for pairing for five minutes, with a countdown, its name and the
  address to type on the other one. **"Connect to a device …"** is pressed on the other device.
- **Pause and leave are separate (V2).** Pause: a checkbox, nothing is lost, the pairing stays. "Leave
  group …" and "Remove …" ask once inline and say that they are final and that the notes stay.

**Connecting** is one dialog over the whole app: choose a device or type an address → confirm →
compare the code → progress → reload. Everything under it is locked (`inert`, shortcuts, dropping
files, quick note), from saving before the join until the page has reloaded, because nothing may be
written into the library that is about to disappear. Closing and quitting still work. If some text
cannot be saved, nothing starts, and "Copy text" rescues it.

- **Join or reconnect:** Weile knows from the library which one fits and says it on each device in the
  list ("Has a different library: the notes here are replaced" / "Has the same library: both versions
  are merged"). Only for a typed address does the user choose.
- **The direction is stated three times,** because it is the one mistake that hurts: whoever presses
  the wrong button on the wrong computer replaces the notes they wanted to keep.
  1. In the view, before anything is pressed: "Add device" belongs on the device whose notes should
     stay.
  2. In the confirmation on the joining device: both devices in two boxes, "The notes stay." and
     "1,234 notes are replaced.", a way out for the wrong direction, and the checkbox "I understand".
     The number is read fresh; if there are more notes by the time the join starts, it asks again.
     Without notes there is no red and no checkbox.
  3. With the code, on **both** devices: what happens next and to whose notes. This is the last
     moment, and the only one at which the person at the other device can notice.
- **Code:** six digits, large, "They match" / "No, cancel", two minutes. The window comes to the front.
  The focus goes to the heading, never to a button: the dialog can appear in the middle of typing,
  and `Enter` must not confirm it.
- **Progress:** connecting, preparing, "Loading: 12 MB of 40 MB", replacing (can no longer be
  cancelled), "Loading 3 more attachments: 25 MB of 210 MB".
- **Failures** each have their own sentence and next step, and say "Nothing has changed on this
  device." only if that is certain.
- **Afterwards** a notice names the "before sync" backup (30 days, under Backups) and other devices
  that still list this one under its old entry. Notices from earlier attempts go when a new one starts
  here or arrives from another device; "… is now connected" also goes when that device leaves again.

**Badge** in the header, only while sync is on: an icon for the state, plus the number of open
decisions (99+ at most). Tooltip and screen-reader text give the state in words. It opens the view.

**Elsewhere:**

- An open note takes over what changed on another device, at the earliest one second after the last
  keystroke. Cursor, scroll position and undo stay with the user's own typing. "Changed on
  Laptop" (or "on another device" if it has no name) shows for six seconds at the top right without moving the text, and only
  if something visible changed. If the change came from this device, it says "Changed in another window".
  If the note was moved to the trash there and nothing is unsaved here, it becomes read-only. While the
  history is open the change waits until it is closed. The person page does the same field by field; only the
  field with the cursor waits for the second. The title of a note behaves like such a field.
- **An attachment whose file is missing here** says so in its block (image, video, audio, PDF, text, file), and "Open"
  is disabled. Weile does not know whether the other device has the file, so it never promises it: "Not here yet.
  Files are being loaded from "Mac" right now …" while that happens, "Not here yet. If the file is on "Mac", it will
  arrive once both devices are connected." while it is away, and only "This file is missing on this device." if nothing
  suggests that it will come. The block keeps room for the longest of these, so nothing moves when the text changes. When
  the file arrives, only this block changes, and the line with the cursor stays where it is. Without pairing the block shows its error as before.
- **Back from the trash:** if an edit or "Restore" elsewhere brings a note or person back, the main window says it once,
  with "Open"; several share one notice that names them ("Camping", "Moving" and 3 more; up to three all by name), without "Open". It waits behind a notice about a deletion question. If
  the note is gone again before "Open", the notice says so instead of showing an error.
- **Several notes for one appointment:** "There are 2 notes for this event" in the toolbar of each, with a menu that
  opens the others; also without pairing and in the normal app. It uses the place of "to decide" (7c4 has the right
  column, which is missing beside a second note), so nothing moves. Normally only the
  short form is visible, a button "Event: 2": the labels of the other buttons need the room, at every window width. If there is something to decide, that is shown and the
  notes are in the same menu.
- A window that still shows a replaced library says so at the bottom, with "Reload" and, if text is
  unsaved, "Copy text". Not a dialog, so the text stays readable.
- Restoring a backup warns that this device leaves the group, and whether "Reconnect" or only joining is
  possible afterwards: that depends on the library ID in the backup, not on its name. After the reload a
  notice says that sync is off and leads to the view. "Create library from backup" says that the new
  library is not part of the group.
- Texts mention "Reconnect" (nothing is replaced) wherever the library is the same: after leaving, after
  a new key, and next to "Add device" if every device found has the same library.

## 7d. Settings (13.12.2026)

- A view of its own instead of sections in the keyboard shortcut overview, where they were hard
  to find (the dialog was called "Keyboard shortcuts"). Reachable with `Ctrl/⌘ + ,` (macOS
  convention), via "…" → "Settings" and the command palette; the header bar then shows "Settings"
  as the active tab.
- One page with groups to scroll through, no tabs (there are too few for that):
  **General** (keep running in the background, autostart, quick-note shortcut), **Tasks**
  (reminders), **Data**, **AI agents** (access; three write permissions: "create notes and
  topics", "create people", "change existing notes and topics"; contact details, port, address,
  token, command for Claude Code, button "Add to Claude Desktop" with the block to add by hand folded below it (open if Claude
  Desktop was not found), access log). While any write permission is on, a hint says that
  agents never delete or overwrite anything, leave open documents alone, and that their work is
  in the history and marked „KI“.
- **„KI“ mark** (17.12.2026): a small outlined chip ("AI" in English) in the document head next
  to the anchor time, on a person's name, and on agent-written versions in a block's history. The
  tooltip and screen-reader text say "Created by an AI agent." and/or "Last changed by an AI
  agent: <time>" (a change within a minute of creating counts as part of creating).
- **Access log** (17.12.2026), below the agent settings, shown whenever the desktop app runs:
  newest first, 50 at a time ("Show older"). Each entry: day · time, what happened in words
  ("Searched notes", "Listed tasks"; the tool name is the tooltip), the arguments in short
  (`query: „watt“ · phase: „waiting“`, empty ones left out), "refused or failed" in red, and
  "Received (n):" (for tools that write: "Affects (n):") with the documents and people as chips (first six, then "+n more"). A chip
  opens the document or person; chips note "Topic", "Person", "in the trash" (not clickable) or
  "private, ID only". "Clear log" asks once inline ("Yes, clear the log" / "Cancel"). New calls
  appear live. Narrow windows: address and token stand below their label, the port hint wraps.
- **Data** only shows where the library and backups are, and leads to their own views with
  "Change library location …" and "Backups and target folder …". Moving, switching and restoring
  are consequential actions and deliberately do not sit between simple toggles.
- **On all paired devices the same:** the sidebar's time window, the time for all-day tasks, the own email
  addresses and hidden name suggestions. A change made elsewhere appears at once in an open view and does not touch what is being typed.
  Everything else belongs to the device.
- Not here: the sidebar's time window ("Close in time") is set where it takes effect.
- In the browser preview there is a notice; groups without content are hidden.
- The keyboard shortcut overview is a pure overview again and points to `Ctrl/⌘ + ,`.
- While recording a new quick-note shortcut, app shortcuts (`Ctrl/⌘ + K`, `/`, `,`, `Q`) do
  nothing; the key press belongs to the recording field.

## 7e. About Weile (15.12.2026)

- A view of its own, "About Weile" (Über Weile): last entry in the "…" menu and "About Weile
  (version, license)" in the command palette; the header bar then shows it as the active tab.
- Shows logo, name, version (from `package.json`), the copyright "© 2026 Philipp Wöhrl", the
  license notice (AGPL-3.0-or-later, no warranty) in German, with a note that the English license
  text is authoritative and that name and logo are not covered by the license.
- "Show license text" (Lizenztext anzeigen) expands the full English text, embedded in the app so
  that it is readable offline. Buttons open the license on gnu.org, the source code on GitHub and
  weile.io in the default browser.
- Reason: the AGPL asks programs with an interactive user interface to show "Appropriate Legal
  Notices" (copyright, no warranty, the license and how to view it).

## 8. Visual style

- Decided: style taken over from the prototype (light/dark following the system). Open items are
  collected in [OPEN_ITEMS.md](OPEN_ITEMS.md).

## Language (F24, implemented 15.12.2026)

- **Choice:** Settings → General → "Language · Sprache" with "Same as system", "Deutsch" and
  "English". "Same as system" means German on German-language systems (`de-*`), English on all
  others. The choice is stored per device (`language.json` next to `location.json` in the config
  folder), not in the library: the startup dialogs need it before the database is open, and two
  computers sharing one library may want different languages.
- **Switching** takes effect at once in the main window, the tray menu and new dialogs and
  notifications. Open note windows and an open editor switch when they are opened again (the
  BlockNote dictionary is chosen when the editor is created).
- **Date input** understands German and English in both languages ("yesterday 3pm", "last
  Monday", "Dec 3", "3.12.", „gestern 15 Uhr“). Ambiguous: "15 am montag" stays German (15 o'clock
  on Monday); English am/pm only applies to hours up to 12. Numeric dates are read day first
  ("3.12." = 3 December) unless the month is written as a word.
- **Formatting** of dates follows the UI language: German as before; English with the system's
  English locale (e.g. `en-US`), otherwise `en-GB`.
- **Not translated (data, not UI):** demo data in the browser preview, file and folder names of the
  export (`anhaenge/`, …), backup file names, labels stored in people (e.g. "Arbeit"), and the
  stored display name „Ohne Namen“ of a person without name, company and email.
- **Agents (MCP)** always get English instructions, tool descriptions and output, whatever the UI
  language. Notes themselves stay as written.

