import { t } from '../i18n';
import { applyTaskEdit, BOOKMARK_TYPE, blockKey, exactKey, extractBlocks, findTasks, linkProps, normalizeTag, structureKey, TASK_TYPE, taskEditApplied, withEarlier } from '../lib/blocks';
import { normalizeEmail } from '../lib/calendar';
import { displayName, fold, normalizePerson, personData, searchText, sortKey } from '../lib/people';
import { applyInput, arrange, blockFields, blockOf, changedFields, knows, knowsAll, markOf, parseMark, stamp, withWrite, type Fields, type Other, type Stamps } from './memoryMarks';
import { failure, memoryReview, type PurgeThere } from './memoryReview';
import {
  HIT_END,
  HIT_START,
  PROJECT_LINKS,
  type AgentLogEntry,
  type BlockJson,
  type TaskEdit,
  type Attachment,
  type AttachmentState,
  type Calendar,
  type CalendarEvent,
  type MailConfig,
  type MailInboxInfo,
  type MailOtherInbox,
  type MailStatus,
  type BlockVersion,
  type WeileApi,
  type DocumentHeads,
  type DocumentMeta,
  type ExportFile,
  type Person,
  type PersonData,
  type PersonVersion,
  type ProjectLink,
  type LangChoice,
  type EditedBlock,
  type SaveBase,
  type SaveResult,
  type SyncNotice,
  type SyncObject,
  type SyncPairingEnd,
  type SyncPeerView,
  type SyncStatus,
  type SavedLink,
  type Task,
  QuitQuestion,
} from './types';

interface PersonEntry {
  person: Person;
  /** Ein Stand pro Änderung (ohne Zusammenfassen). */
  versions: PersonVersion[];
  stamps: Stamps;
}

interface Entry {
  meta: Omit<DocumentMeta, 'snippet' | 'tags' | 'openTasks' | 'nextDueAt' | 'nextDueAllDay'>;
  blocks: BlockJson[];
  /** Ein Schnappschuss pro Speichern, für die Historie. */
  versions: { at: number; blocks: BlockJson[] }[];
  /** Seit wann eine Aufgabe abgehakt ist, je Block-ID (Rust: `tasks.checked_at`). */
  checkedAt: Map<string, number>;
  /** Hatte je einen Titel (Rust: `document_versions.title`). */
  everTitled?: boolean;
  /** Wer wann was schrieb, für die Marken. */
  stamps: { meta: Stamps; structure: Stamps; blocks: Map<string, Stamps> };
  /** Gelöschte Blöcke und das andere Gerät, das es war. */
  deletedBy: Map<string, string | null>;
  /** Nummer der letzten Speicherung des Inhalts. */
  lastWrite: number;
}

/** Ein Konflikt, wie er in der App wählbar wäre: Es gilt die Eingabe, `value` steht daneben. */
export interface MemoryConflict extends Other {
  /** Dokument oder Person. */
  id: string;
  block: string | null;
}

/** Hat ein Block Inhalt (Text/Inline-Elemente, Tabelle) oder einen Anhang – wie `never_had_content` in Rust. */
const hasContent = (blocks: BlockJson[]): boolean =>
  blocks.some(
    (b) =>
      (Array.isArray(b.content) ? b.content.length > 0 : b.content != null) ||
      (typeof b.props?.url === 'string' && b.props.url !== '') ||
      hasContent(b.children ?? []),
  );

const clone = <T,>(v: T): T => structuredClone(v);

/** Blöcke ohne ihre Kinder, in Dokument-Reihenfolge. */
function flatBlocks(blocks: BlockJson[], out = new Map<string, BlockJson>()): Map<string, BlockJson> {
  blocks.forEach((b) => {
    out.set(b.id, { ...b, children: [] });
    flatBlocks(b.children ?? [], out);
  });
  return out;
}

/** Inhalt und Reihenfolge, so verglichen wie im Kern. */
const documentKey = (blocks: BlockJson[]): string => JSON.stringify([structureKey(blocks), [...flatBlocks(blocks).values()].map(blockKey)]);

function flatIds(blocks: BlockJson[], out = new Map<string, string>()): Map<string, string> {
  blocks.forEach((b) => {
    const { children, ...own } = b;
    out.set(b.id, JSON.stringify(own));
    flatIds(children ?? [], out);
  });
  return out;
}

function findBlock(blocks: BlockJson[], id: string): BlockJson | null {
  for (const b of blocks) {
    if (b.id === id) return b;
    const inner = findBlock(b.children ?? [], id);
    if (inner) return inner;
  }
  return null;
}

/** Wie FTS5 `unicode61 remove_diacritics 2` im Kern: Wörter aus Buchstaben und Ziffern, klein, ohne Akzente. */
function ftsFold(s: string): string {
  return s.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '');
}

const WORD = /[\p{L}\p{N}]+/gu;

function tokens(s: string): string[] {
  return ftsFold(s).match(WORD) ?? [];
}

/**
 * Trifft ein Suchwort wie im Kern (`"wort"*`)? Seine Tokens stehen hintereinander, das letzte nur
 * als Wortanfang: `verein` trifft „vereinbaren“, `einbaren` nicht.
 */
function matchesTerm(unit: string[], term: string[]): boolean {
  if (!term.length) return false;
  for (let i = 0; i + term.length <= unit.length; i++) {
    if (term.every((t, k) => (k === term.length - 1 ? unit[i + k].startsWith(t) : unit[i + k] === t))) return true;
  }
  return false;
}

/** Erstes Wort markieren, das ein Suchwort trifft (Rust: FTS5 `snippet`). */
function markFirst(text: string, terms: string[][]): string {
  const words = [...text.matchAll(WORD)];
  for (const term of terms) {
    const w = words.find((w) => ftsFold(w[0]).startsWith(term[0]));
    if (!w) continue;
    const i = w.index;
    const end = i + w[0].length;
    const from = Math.max(0, i - 40); // wie FTS5: Ausschnitt um den Treffer
    return (from > 0 ? '…' : '') + text.slice(from, i) + HIT_START + text.slice(i, end) + HIT_END + text.slice(end);
  }
  return text;
}

/**
 * In-Memory-Umsetzung der API für den Browser (ohne Tauri) und für Tests.
 * Vereinfacht gegenüber dem Rust-Kern: Historie = ein Schnappschuss je Speichern (ohne Zusammenfassen).
 */
/** Für Tests: Ereignisse, die sonst vom Desktop-Backend kommen. */
/** Zeitpunkt als `JJJJ-MM-TT HH:MM` in der Zone `tz` (sprachneutral, wie im Rust-Kern). */
function anchorLabel(ms: number, tz: string): string {
  const fmt = (zone: string) =>
    new Intl.DateTimeFormat('sv-SE', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(ms);
  try {
    return fmt(tz);
  } catch {
    return fmt('UTC');
  }
}

export interface MemoryApiExtras {
  exports: { folder: string; files: ExportFile[]; vcard?: string }[];
  /** Mit `saveDownload` „geschriebene“ Dateien. */
  downloads: { name: string; text: string }[];
  triggerQuickNote: (at: number) => void;
  triggerQuickTask: (at: number) => void;
  /** So tun, als hätte das Backend ein Ereignis gemeldet. */
  emit: (event: 'background-ask' | 'window-hidden' | 'quit-requested' | 'quit-question' | 'quit-cancelled' | 'open-tasks' | 'documents-changed' | 'calendar-changed' | 'settings-changed' | 'mail-inbox-changed' | 'sync-changed' | 'sync-pairing' | 'sync-join-progress' | 'library-replaced', payload?: string) => void;
  /** Aufrufe von requestQuit/quitReady/answerClose, in Reihenfolge. */
  calls: string[];
  /** So tun, als hätte ein Agent ein Werkzeug aufgerufen (Eintrag ins Zugriffsprotokoll). */
  recordAgentCall: (entry: Omit<AgentLogEntry, 'id'>) => void;
  /** Dokumente, die gerade ein Editor offen hat (`documentOpened` ohne `documentClosed`), mit Anzahl. */
  openDocuments: Map<string, number>;
  /**
   * Kalender mit Terminen anlegen, als wäre er abgerufen worden (die Vorschau kann keine URL
   * abrufen). `noteId` und Kalenderangaben der Termine werden ergänzt.
   */
  putCalendar: (name: string, events: Omit<CalendarEvent, 'calendarId' | 'calendarName' | 'noteId'>[]) => Calendar;
  /** Zustand des Abgleichs vorgeben und melden (`null`: wie im Browser). Die Befehle landen in `calls`. */
  putSync: (status: SyncStatus | null) => void;
  /** Andere Geräte, die Mails abholen, vorgeben und melden. */
  putMailOthers: (others: MailOtherInbox[]) => void;
  /** Ein anderes Gerät hat den Mail-Eingang hier ausgeschaltet; war er aus, geschieht nichts. */
  turnMailOff: (device: string) => void;
  /** Eine Kopplung von einem anderen Gerät ist vorbei: Zustand ohne Code, dazu der Ausgang. */
  endPairing: (end: SyncPairingEnd) => void;
  /** Was `fetchPage` je Adresse liefert, wie der Kopf der Seite; andere Adressen scheitern. */
  pages: Map<string, string | Promise<string>>;
  testing: {
    /**
     * So tun, als wäre dieser Stand der Notiz von einem anderen Gerät eingespielt worden; aus dem Papierkorb holt er sie
     * zurück. `device`: sein Name, sonst ein Gerät ohne Namen.
     */
    foreignEdit: (id: string, blocks: BlockJson[], device?: string) => void;
    foreignTitle: (id: string, title: string, device?: string) => void;
    /** Ebenso für Angaben einer Person. */
    foreignPerson: (id: string, change: Partial<PersonData>, device?: string) => void;
    /** Ein anderes Gerät löscht es endgültig, ohne eine Bearbeitung zu kennen: neue Löschfrage. */
    foreignPurge: (object: SyncObject, how?: PurgeThere) => void;
    /**
     * Ein anderes Gerät hat die Konflikte und Löschfragen hierzu entschieden: Es bleibt, was hier steht. `keep`: die
     * Antwort auf eine Löschfrage; `true` bringt auch zurück, was hier nicht zu sehen war, `false` löscht.
     */
    decidedThere: (id: string, keep?: boolean) => void;
    /** Die Datei dieses Anhangs fehlt hier, bis `attachmentArrived` sie bringt. */
    attachmentAway: (hash: string) => void;
    attachmentArrived: (hash: string) => void;
    /** Was neben einer Eingabe wählbar blieb, ältestes zuerst. */
    conflicts: MemoryConflict[];
    /** Das nächste `saveDocument` scheitert wie bei einem Fehler der Datenbank: Nichts ist gespeichert. */
    failNextSave: () => void;
  };
}

/** Wie `library::SHARED_SETTINGS` im Kern: Diese Schlüssel haben eigene Befehle. */
function rejectShared(key: string) {
  if (/^(contextWindowHours|reminderTime|calendar\.myEmails|unlinkedHidden)(:|$)|^mailInbox:/.test(key)) throw new Error(`Ungültig: Einstellung ${key} ist geteilt und hat eigene Befehle`);
}

export function createMemoryApi(clock: () => number = Date.now): WeileApi & MemoryApiExtras {
  const docs = new Map<string, Entry>();
  const people = new Map<string, PersonEntry>();
  const settings = new Map<string, unknown>();
  let contextWindow: number | null = null;
  const myEmails = new Set<string>();
  const hiddenUnlinked = new Map<string, Set<string>>();
  const exports: { folder: string; files: ExportFile[]; vcard?: string }[] = [];
  const downloads: { name: string; text: string }[] = [];
  const quickNoteHandlers = new Set<(at: number) => void>();
  const quickTaskHandlers = new Set<(at: number) => void>();
  const appendHandlers = new Set<(e: { id: string; blocks: BlockJson[] }) => void>();
  const taskEditHandlers = new Set<(e: { id: string; blockId: string; edit: TaskEdit }) => void>();
  // Wie open_docs.rs, nur mit einem Fenster: Änderungen von außen an offenen Dokumenten, die eine Speicherung nachträgt,
  // bis der Editor ein Paar mit ihnen hat. Die Namen sind dieselben.
  interface Waiting {
    /** Der Editor zeigte die Änderung schon; `entry`: womit er sie sandte (`null`: Er nannte den Block nicht). */
    shown?: { entry: EditedBlock | null };
    without?: string;
    offered: { heads: string; stored: BlockJson }[];
  }
  // `at`: Nummer der Speicherung, die sie geschrieben hat (`null`: es war nichts zu schreiben). `prior`: was man davor
  // von dem Block kennen musste, damit einem nur diese Änderung fehlt. `to`: Marke der Aufgabe gleich danach.
  type PendingOp = { at: number | null; prior: number[]; waiting: Map<string, Waiting> } & ({ kind: 'append'; blocks: BlockJson[] } | { kind: 'task'; blockId: string; edit: TaskEdit; to: string });
  type NewOp = PendingOp extends infer O ? (O extends PendingOp ? Omit<O, 'waiting'> : never) : never;
  type Fate = { op: PendingOp; block: string } & ({ kind: 'done' } | { kind: 'shown'; entry: EditedBlock | null } | { kind: 'added'; sent: BlockJson | null });
  const pendingOps = new Map<string, PendingOp[]>();
  const addPending = (id: string, op: NewOp) => {
    let prior = op.prior;
    const list = (pendingOps.get(id) ?? []).filter((p) => {
      const overtaken = op.kind === 'task' && p.kind === 'task' && p.blockId === op.blockId && p.edit.kind === op.edit.kind;
      // Der Weg führt über beide.
      if (overtaken && op.kind === 'task') op = { ...op, edit: withEarlier(op.edit, p.edit) };
      if (overtaken) prior = prior.flatMap((x) => (x === p.at ? p.prior : [x]));
      return !overtaken;
    });
    const ids = op.kind === 'task' ? [op.blockId] : [...flatIds(op.blocks).keys()];
    pendingOps.set(id, [...list, { ...op, prior, waiting: new Map(ids.map((x) => [x, { offered: [] }])) }]);
  };
  const dropFinished = (id: string, list: PendingOp[]) => {
    const left = list.filter((op) => op.waiting.size > 0);
    if (left.length) pendingOps.set(id, left);
    else pendingOps.delete(id);
  };
  /** Ändert die Aufgabe; `null`: steht schon so da oder fehlt. */
  const applied = (blocks: BlockJson[], blockId: string, edit: TaskEdit): BlockJson[] | null => {
    const task = findBlock(blocks, blockId);
    if (!task || taskEditApplied(task, edit)) return null;
    const visit = (bs: BlockJson[]): BlockJson[] => bs.map((b) => ({ ...b, ...(b.id === blockId ? applyTaskEdit(b, edit) : {}), children: visit(b.children ?? []) }));
    return visit(blocks);
  };
  const withMissing = (blocks: BlockJson[], appended: BlockJson[]) => [...blocks, ...clone(appended.filter((b) => !findBlock(blocks, b.id)))];
  /** Ohne Ausgangsstand: trägt Fehlendes nach; was schon drin ist, kennt der Editor. */
  const mergePending = (id: string, input: BlockJson[]): BlockJson[] => {
    let blocks = input;
    const list = pendingOps.get(id) ?? [];
    for (const op of list) {
      const next = op.kind === 'task' ? applied(blocks, op.blockId, op.edit) : withMissing(blocks, op.blocks);
      const missing = next !== null && (op.kind === 'task' || next.length > blocks.length);
      if (missing) blocks = next;
      else op.waiting.clear();
    }
    dropFinished(id, list);
    return blocks;
  };
  const offer = (w: Waiting, heads: string, stored: BlockJson) => {
    if (!w.offered.some((o) => o.heads === heads)) w.offered.push({ heads, stored: clone({ ...stored, children: [] }) });
  };
  /** Der Editor lädt diesen Stand. */
  const loaded = (id: string, blocks: BlockJson[], heads: DocumentHeads) =>
    pendingOps.get(id)?.forEach((op) =>
      op.waiting.forEach((w, block) => {
        const stored = findBlock(blocks, block);
        if (stored) offer(w, heads.blocks[block], stored);
      }),
    );
  /** Steckt die Änderung schon in diesem Paar? */
  const isIn = (op: PendingOp, e: EditedBlock, w: Waiting): boolean => {
    if (op.kind === 'append' || e.heads === null) return e.heads !== null;
    const offered = w.offered.find((o) => o.heads === e.heads);
    if (e.heads === w.without) return e.before !== null && (taskEditApplied(e.before, op.edit) || (!!offered && blockKey(e.before) === blockKey(offered.stored)));
    return !!offered || (op.at !== null && e.heads === op.to);
  };
  /** Fehlt dem Block nur diese Änderung, gehört sie danach zu seinem Ausgangsstand. */
  const advance = (op: PendingOp, e: EditedBlock, w: Waiting, sent: EditedBlock): EditedBlock => {
    const known = e.heads !== null && e.heads === w.without;
    const direct = known || (op.at !== null && !knows(e.heads, op.at) && op.prior.every((x) => knows(e.heads, x)));
    const heads = direct && !known ? withWrite(e.heads, op.at!) : e.heads;
    if (op.kind === 'append') return e.before || !direct ? e : { ...e, heads, before: flatBlocks(op.blocks).get(e.id)! };
    const shown = !!w.shown?.entry && w.shown.entry.heads === sent.heads;
    return e.before && (direct || shown) ? { ...e, heads, before: { ...e.before, ...applyTaskEdit(e.before, op.edit) } } : e;
  };
  /** Mit Ausgangsstand. Vermerkt wird erst mit `settle`. */
  const mergePendingFrom = (id: string, input: BlockJson[], given: SaveBase) => {
    let blocks = input;
    const list = pendingOps.get(id) ?? [];
    const base = { ...given, edited: [...given.edited], removed: [...given.removed] };
    const entryOf = (block: string) => [...base.edited, ...base.removed].find((e) => e.id === block);
    const seen = new Map<string, number>();
    list.forEach((op, i) =>
      op.waiting.forEach((w, block) => {
        const [entry, now] = [entryOf(block), findBlock(input, block)];
        if (entry ? isIn(op, entry, w) : now && w.offered.some((o) => blockKey(o.stored) === blockKey(now))) seen.set(block, i);
      }),
    );
    const past = (i: number, block: string) => (seen.get(block) ?? -1) >= i;
    // Zurückgenommenes sieht aus wie unverändert; der Editor nennt es darum nicht.
    list.forEach((op, i) =>
      op.waiting.forEach((w, block) => {
        if (past(i, block) || entryOf(block)) return;
        const now = findBlock(input, block);
        const entry = w.shown?.entry;
        if (op.kind === 'append') {
          const shown = [...op.waiting].some(([x, o]) => o.shown || findBlock(input, x));
          if (!now && shown) base.removed.push({ id: block, heads: null, before: null });
        } else if (now && entry?.before && !taskEditApplied(now, op.edit) && blockKey(now) === blockKey(entry.before)) base.edited.push(entry);
      }),
    );
    const listed = new Map([...base.edited, ...base.removed].map((e) => [e.id, e]));
    const fates: Fate[] = [];
    let added = false;
    list.forEach((op, i) => {
      if (op.kind === 'append' && [...op.waiting].every(([x, w]) => !w.shown && !past(i, x) && !findBlock(blocks, x))) {
        blocks = withMissing(blocks, op.blocks);
        added = true;
        op.waiting.forEach((_, block) => fates.push({ op, block, kind: 'added', sent: null }));
        return;
      }
      op.waiting.forEach((w, block) => {
        if (past(i, block)) return void fates.push({ op, block, kind: 'done' });
        const sent = listed.get(block);
        if (sent) for (const l of [base.edited, base.removed]) l.forEach((e, k) => e.id === block && (l[k] = advance(op, e, w, sent)));
        const now = findBlock(blocks, block);
        const next = op.kind === 'task' && !w.shown ? applied(blocks, block, op.edit) : null;
        if (next) {
          blocks = next;
          added = true;
          fates.push({ op, block, kind: 'added', sent: now });
        } else fates.push(now ? { op, block, kind: 'shown', entry: sent ?? null } : { op, block, kind: 'done' });
      });
    });
    /** `null`: gescheitert. Erledigt ist eine Änderung erst mit einem Paar, das sie enthält. */
    const settle = (res: SaveResult | null) => {
      for (const f of fates) {
        const w = f.op.waiting.get(f.block)!;
        const named = res?.saved?.[f.block];
        const stored = res?.merged ? findBlock(res.merged.blocks, f.block) : null;
        let done = f.kind === 'done' && res !== null;
        if (f.kind === 'shown') {
          w.shown = { entry: f.entry };
          done = named !== undefined;
        } else if (f.kind === 'added' && named !== undefined) {
          w.without = named;
          done = !!f.sent && !!stored && blockKey(f.sent) === blockKey(stored);
        }
        if (done) f.op.waiting.delete(f.block);
        else {
          if (res && listed.has(f.block)) w.offered = [];
          const heads = res?.merged?.heads.blocks[f.block];
          if (heads !== undefined && stored) offer(w, heads, stored);
        }
      }
      dropFinished(id, list);
    };
    return { blocks, base, added, settle };
  };
  /** Aufgaben-Änderung von außen speichern; ist das Dokument offen, dem Editor melden. */
  const editTask = async (documentId: string, blockId: string, edit: TaskEdit) => {
    const e = get(documentId);
    let found = false;
    const visit = (bs: BlockJson[]): BlockJson[] =>
      bs.map((b) => {
        if (b.id === blockId && b.type === (edit.kind === 'link' ? BOOKMARK_TYPE : TASK_TYPE)) {
          found = true;
          return { ...b, ...applyTaskEdit(b, edit) };
        }
        return { ...b, children: visit(b.children ?? []) };
      });
    const next = visit(e.blocks);
    if (!found) throw new Error(`Nicht gefunden: ${edit.kind === 'link' ? 'Link' : 'Aufgabe'} ${blockId} in Dokument ${documentId}`);
    const prior = [...(e.stamps.blocks.get(blockId)?.values() ?? [])].map((x) => x.at);
    const res = storeWhole(e, next);
    if (openDocuments.has(documentId)) {
      addPending(documentId, { kind: 'task', blockId, edit, to: markOf(e.stamps.blocks.get(blockId)), at: res.updated.length ? e.lastWrite : null, prior });
      taskEditHandlers.forEach((h) => h({ id: documentId, blockId, edit }));
    }
    return res;
  };
  const handlers = new Map<string, Set<(payload: string) => void>>();
  const calls: string[] = [];
  const pages = new Map<string, string | Promise<string>>();
  const agentLog: AgentLogEntry[] = [];
  const openDocuments = new Map<string, number>();
  const calendars: Calendar[] = [];
  const calendarEventList: Omit<CalendarEvent, 'noteId'>[] = [];
  /** Je Termin alle Notizen dazu; im Kalender zählt die erste, die nicht im Papierkorb liegt. */
  const eventNotes = new Map<string, string[]>();
  const liveNotes = (key: string) => (eventNotes.get(key) ?? []).filter((id) => docs.get(id)?.meta.deletedAt === null);
  const eventKey = (c: string, uid: string, instance: number) => `${c}|${uid}|${instance}`;
  // Mail-Eingang: Die Vorschau kann keinen Server erreichen; Einstellungen werden nur gemerkt.
  const emptyMailConfig = (): MailConfig => ({ enabled: false, host: '', port: 993, username: '', allowedSenders: [] });
  const emptyMailStatus = (): MailStatus => ({ checkedAt: null, error: '', lastImported: 0, lastRejected: [] });
  let mailConfig = emptyMailConfig();
  let mailStatus = emptyMailStatus();
  let mailPassword = false;
  let mailOthers: MailOtherInbox[] = [];
  /** Noch nicht gemeldet, wie `mail::Unseen`. */
  let mailTurnedOff = false;
  const mailInfo = (): MailInboxInfo =>
    clone({
      config: mailConfig,
      status: mailStatus,
      hasPassword: mailPassword,
      keyringError: null,
      importedTotal: 0,
      importedFolder: 'Weile-Imported',
      rejectedFolder: 'Weile-Rejected',
      others: mailOthers,
    });
  let languageChoice: LangChoice = 'system';
  // Abgleich: Die Vorschau erreicht kein anderes Gerät; die Befehle ändern nur den vorgegebenen Zustand.
  let sync: SyncStatus | null = null;
  const putSync = (status: SyncStatus | null) => {
    sync = clone(status);
    emit('sync-changed');
  };
  /** Zu den vorgegebenen Zahlen kommt, was hier wirklich offen ist. */
  const shownSync = (): SyncStatus | null =>
    sync && { ...clone(sync), openConflicts: sync.openConflicts + review.conflicts().length, openQuestions: sync.openQuestions + review.questions().length };
  const pairingEndHandlers = new Set<(end: SyncPairingEnd) => void>();
  // Reihenfolge wie im Backend: erst „kein Code mehr“, gleich danach der Ausgang.
  const endPairing = (end: SyncPairingEnd) => {
    if (sync) sync = { ...sync, pairing: null };
    emit('sync-pairing');
    pairingEndHandlers.forEach((h) => h(end));
  };
  const changeSync = (call: string, change: (s: SyncStatus) => Partial<SyncStatus> = () => ({})): SyncStatus => {
    if (!sync) throw new Error(t('Sync gibt es nur in der Desktop-App.'));
    calls.push(call);
    putSync({ ...sync, ...change(sync) });
    return shownSync()!;
  };
  const running = { enabled: true, paused: false, running: true, error: null, problem: null };
  let reports = 0;
  const checked = (call: string, deviceId: string) => {
    const report = { number: ++reports, equal: true, documents: docs.size, people: people.size, attachments: attachments.size, repaired: 0, differing: 0, titles: [], checkedAt: clock(), advice: null };
    changeSync(`${call}:${deviceId}`, (s) => ({ peers: s.peers.map((p) => (p.deviceId === deviceId ? { ...p, lastCheck: report } : p)) }));
    return report;
  };
  // Anhänge der Browser-Vorschau: Inhalt im Speicher, angezeigt über Blob-URLs.
  const attachments = new Map<string, { file: Blob; attachment: Attachment; objectUrl?: string }>();
  /** Bekannt, aber die Datei ist noch nicht hier. */
  const filesAway = new Set<string>();
  /** Wie `Manager::file_source`. */
  const attachmentState = (hash: string): AttachmentState => {
    const present = attachments.has(hash) && !filesAway.has(hash);
    const peers = sync?.available ? sync.peers : [];
    if (present || !peers.length) return { present, source: null, device: null };
    const away = (p: SyncPeerView) => !p.connected && p.paused === null && (p.problem === null || p.problem === 'unreachable');
    const source = !sync!.running || sync!.removedHere ? 'nowhere' : peers.some((p) => p.connected && p.fetchingFiles) ? 'loading' : peers.some(away) ? 'away' : 'nowhere';
    return { present, source, device: peers.length === 1 ? peers[0].name.trim() || null : null };
  };
  const fakeHash = async (bytes: ArrayBuffer) => {
    if (globalThis.crypto?.subtle) {
      const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
      return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
    }
    let h = 2166136261;
    for (const b of new Uint8Array(bytes)) h = Math.imul(h ^ b, 16777619);
    return (h >>> 0).toString(16).padStart(8, '0').repeat(8);
  };
  /** Der letzte Versuch zu beenden. */
  let quitRound = 0;
  const subscribe = (event: string, h: (payload: string) => void) => {
    if (!handlers.has(event)) handlers.set(event, new Set());
    handlers.get(event)!.add(h);
    return () => {
      handlers.get(event)?.delete(h);
    };
  };
  let seq = 0;
  let versionSeq = 0;
  const blockVersions = new Map<number, { docId: string; blockId: string; block: BlockJson | null }>();
  let personSeq = 0;

  const getPerson = (id: string): PersonEntry => {
    const e = people.get(id);
    if (!e) throw new Error(`Nicht gefunden: Person ${id}`);
    return e;
  };
  const personName = (id: string) => {
    const p = people.get(id)?.person;
    return p && p.deletedAt === null ? p.displayName : null;
  };
  const livePeople = () => [...people.values()].map((e) => e.person).filter((p) => p.deletedAt === null);
  const bySortKey = (a: Person, b: Person) => sortKey(a).localeCompare(sortKey(b)) || a.id.localeCompare(b.id);
  const addVersion = (e: PersonEntry, at: number) => {
    const { id: _id, displayName: _n, createdAt: _c, updatedAt: _u, deletedAt, ...data } = e.person;
    e.versions.push({ validFrom: at, lastEdit: at, data: clone(data), deletedAt });
  };
  const writePerson = (e: PersonEntry, data: PersonData, now: number) => {
    Object.assign(e.person, clone(data), { displayName: displayName(data), updatedAt: now });
    addVersion(e, now);
  };
  const setPersonDeleted = (e: PersonEntry, at: number | null, by: string | null = null) => {
    e.person.deletedAt = at;
    stamp(e.stamps, ['deletedAt'], ++writes, by);
    addVersion(e, clock());
  };
  const identity = (d: PersonData) => ({
    name: d.firstName || d.lastName ? fold(`${d.firstName} ${d.lastName}`.split(/\s+/).filter(Boolean).join(' ')) : null,
    emails: d.emails.map((e) => e.value.toLowerCase()),
  });

  const get = (id: string): Entry => {
    const e = docs.get(id);
    if (!e) throw new Error(`Nicht gefunden: Dokument ${id}`);
    return e;
  };
  /** Wie `store::document_title` im Kern: Titel, bei einer Notiz ohne Titel `2026-12-16 19:40`. */
  const docTitle = (id: string) => {
    const m = docs.get(id)?.meta;
    if (!m || m.deletedAt !== null) return null;
    if (m.title.trim()) return m.title;
    return m.kind === 'topic' ? null : anchorLabel(m.anchorAt, m.anchorTz);
  };
  let writes = 0;
  let failNext = false;
  const mayFail = () => {
    if (!failNext) return;
    failNext = false;
    throw new Error('Datenbankfehler: Speichern gescheitert');
  };
  const conflicts: MemoryConflict[] = [];
  // Endgültig gelöscht gemeldet und hier nicht zu sehen (`presentHere: false`).
  const parkedDocs = new Map<string, Entry>();
  const parkedPeople = new Map<string, PersonEntry>();
  const review = memoryReview({
    now: clock,
    object: ({ kind, id }) => {
      if (kind === 'person') {
        const e = people.get(id) ?? parkedPeople.get(id);
        return e ? { title: e.person.displayName, state: markOf(e.stamps), at: e.person.updatedAt, trashed: e.person.deletedAt !== null } : null;
      }
      const e = docs.get(id) ?? parkedDocs.get(id);
      return e ? { title: e.meta.title, state: `${e.lastWrite} ${markOf(e.stamps.meta)}`, at: e.meta.updatedAt, trashed: e.meta.deletedAt !== null } : null;
    },
    fields: (kind, id, target) => {
      const person = people.get(id)?.person;
      if (kind === 'person') return person ? { ...personData(person) } : null;
      const e = docs.get(id);
      if (kind === 'document') return e ? { title: e.meta.title } : null;
      const block = findBlock(e?.blocks ?? [], target);
      return block ? blockFields(block) : null;
    },
    order: (id) => {
      const ids = (blocks: BlockJson[]): string[] => blocks.flatMap((b) => [b.id!, ...ids(b.children ?? [])]);
      return ids(docs.get(id)?.blocks ?? []);
    },
    writer: (kind, id, target) => {
      const e = docs.get(id);
      const stamps = kind === 'person' ? people.get(id)?.stamps : kind === 'document' ? e?.stamps.meta : e?.stamps.blocks.get(target);
      return [...(stamps?.values() ?? [])].sort((a, b) => b.at - a.at)[0]?.by ?? null;
    },
  });
  const conflict = (kind: 'block' | 'document' | 'person', id: string, block: string | null, others: Other[]) => {
    if (!others.length) return;
    conflicts.push(...others.map((o) => clone({ id, block, ...o })));
    review.record(kind, id, block, others);
  };
  const noticeHandlers = new Set<(n: SyncNotice) => void>();
  const attachmentHandlers = new Set<(hash: string) => void>();
  const notice = (n: SyncNotice) => noticeHandlers.forEach((h) => h(clone(n)));
  const putMailOthers = (others: MailOtherInbox[]) => {
    mailOthers = clone(others);
    emit('settings-changed');
  };
  const turnMailOff = (device: string) => {
    if (!mailConfig.enabled) return;
    mailConfig = { ...mailConfig, enabled: false };
    mailTurnedOff = true;
    emit('mail-inbox-changed');
    notice({ kind: 'mailTurnedOff', object: null, title: '', device });
  };
  /** Eine Notiz nennt ihre ID, für Personen gibt es kein eigenes Ereignis. */
  const arrived = ({ kind, id }: SyncObject) => {
    emit('documents-changed', kind === 'person' ? '' : id);
    emit('sync-changed');
  };
  /** Ohne Abgleich (`available: false`). */
  const noSync = () => sync?.available === false;
  const needSync = () => {
    if (noSync()) throw failure('not_available', t('Sync gibt es in dieser Version noch nicht.'));
  };
  const headsOf = (e: Entry): DocumentHeads => ({
    meta: markOf(e.stamps.meta),
    structure: markOf(e.stamps.structure),
    blocks: Object.fromEntries([...flatIds(e.blocks).keys()].map((k) => [k, markOf(e.stamps.blocks.get(k))])),
  });
  /** Schreibt den ganzen Stand; `by`: das andere Gerät, von dem er kommt. */
  const store = (e: Entry, blocks: BlockJson[], by: string | null = null): SaveResult => {
    const before = flatIds(e.blocks);
    const after = flatIds(blocks);
    const res: SaveResult = { created: [], updated: [], deleted: [], structureChanged: structureKey(e.blocks) !== structureKey(blocks) };
    after.forEach((v, k) => {
      if (!before.has(k)) res.created.push(k);
      else if (before.get(k) !== v) res.updated.push(k);
    });
    before.forEach((_, k) => !after.has(k) && res.deleted.push(k));
    if (!res.created.length && !res.updated.length && !res.deleted.length && !res.structureChanged) return res;
    const now = clock();
    const at = ++writes;
    const [old, next] = [flatBlocks(e.blocks), flatBlocks(blocks)];
    for (const k of [...res.created, ...res.updated]) {
      const stamps: Stamps = e.stamps.blocks.get(k) ?? new Map();
      stamp(stamps, changedFields(old.has(k) ? blockFields(old.get(k)!) : {}, blockFields(next.get(k)!)), at, by);
      e.stamps.blocks.set(k, stamps);
    }
    res.deleted.forEach((k) => {
      e.stamps.blocks.delete(k);
      e.deletedBy.set(k, by);
    });
    if (res.structureChanged) stamp(e.stamps.structure, ['order'], at, by);
    e.lastWrite = at;
    e.blocks = clone(blocks);
    e.meta.updatedAt = now;
    const done = new Set(findTasks(blocks).filter((t) => t.checked).map((t) => t.blockId));
    [...e.checkedAt.keys()].forEach((k) => !done.has(k) && e.checkedAt.delete(k));
    done.forEach((k) => !e.checkedAt.has(k) && e.checkedAt.set(k, now));
    e.versions.push({ at: now, blocks: clone(blocks) });
    review.prune();
    return res;
  };
  /** Eine Speicherung ohne Ausgangsstand. */
  const storeWhole = (e: Entry, blocks: BlockJson[]): SaveResult => {
    if (e.meta.deletedAt !== null) throw new Error(`Ungültig: Dokument ${e.meta.id} liegt im Papierkorb`);
    return store(e, blocks);
  };
  const setDeleted = (e: Entry, at: number | null, by: string | null = null) => {
    e.meta.deletedAt = at;
    stamp(e.stamps.meta, ['deletedAt'], ++writes, by);
  };
  /** Wie `Store::save_document_from`, nur mit den sichtbaren Regeln je Feld. */
  const storeFrom = (e: Entry, input: BlockJson[], blocks: BlockJson[], base: SaveBase): SaveResult => {
    const id = e.meta.id;
    parseMark(base.meta);
    const sent = flatBlocks(blocks);
    const own = (b: BlockJson | null | undefined): Fields => (b ? blockFields(b) : {});
    const wrong = base.edited.find((x) => !sent.has(x.id)) ?? base.removed.find((x) => sent.has(x.id));
    if (wrong) throw new Error(`Ungültig: Angabe zum Ausgangsstand von Block ${wrong.id}`);
    const trashed = e.meta.deletedAt !== null;
    if (trashed) {
      const edits = base.structure !== null || base.removed.length > 0 || base.edited.some((x) => changedFields(own(x.before), own(sent.get(x.id))).length > 0);
      if (!edits || knows(base.meta, e.stamps.meta.get('deletedAt')?.at ?? 0)) throw new Error(`Ungültig: Dokument ${id} liegt im Papierkorb`);
    }
    const content = flatBlocks(e.blocks);
    const written: EditedBlock[] = [];
    for (const x of base.edited) {
      const now = content.get(x.id);
      const input = own(sent.get(x.id));
      if (!now) {
        // Drüben gelöscht: Eine Bearbeitung holt den Block zurück, ein unveränderter bleibt weg.
        if (x.before && !changedFields(own(x.before), input).length) continue;
        if (x.before) conflict('block', id, x.id, [{ field: 'deleted', value: true, device: e.deletedBy.get(x.id) ?? null }]);
        content.set(x.id, sent.get(x.id)!);
        written.push(x);
        continue;
      }
      const r = applyInput(own(now), e.stamps.blocks.get(x.id) ?? new Map(), own(x.before), input, x.heads);
      conflict('block', id, x.id, r.others);
      if (!r.written.length) continue;
      content.set(x.id, blockOf(x.id, r.next));
      written.push(x);
    }
    for (const x of base.removed) {
      if (!content.has(x.id) || x.heads === null) continue;
      if (knowsAll(x.heads, e.stamps.blocks.get(x.id) ?? new Map())) content.delete(x.id);
      else conflict('block', id, x.id, [{ field: 'deleted', value: true, device: null }]);
      written.push(x);
    }
    const next = base.structure === null ? arrange(content, e.blocks, blocks) : arrange(content, blocks, e.blocks);
    if (trashed) setDeleted(e, null);
    const [orderBefore, lastWrite] = [structureKey(e.blocks), e.lastWrite];
    const res = store(e, next);
    const saved: Record<string, string> = {};
    for (const x of written) {
      // Bleibt ein drüben geänderter Block trotz des Löschens stehen, ist nichts geschrieben: Die Marke lernt nichts dazu.
      const mark = e.lastWrite === lastWrite ? (x.heads ?? markOf(undefined)) : withWrite(x.heads, e.lastWrite);
      const stamps = e.stamps.blocks.get(x.id);
      saved[x.id] = stamps && knowsAll(mark, stamps) ? markOf(stamps) : mark;
    }
    // Schon so da: genannt nur, wenn der Editor alles davon kannte.
    const now = flatBlocks(next);
    for (const x of base.edited) {
      const [there, stamps] = [now.get(x.id), e.stamps.blocks.get(x.id)];
      if (there && stamps && knowsAll(x.heads, stamps) && blockKey(there) === blockKey(sent.get(x.id)!)) saved[x.id] ??= markOf(stamps);
    }
    if (Object.keys(saved).length) res.saved = saved;
    if (base.structure !== null && orderBefore !== structureKey(blocks)) res.savedStructure = markOf(e.stamps.structure);
    if (trashed || documentKey(input) !== documentKey(next)) {
      res.merged = { title: e.meta.title, blocks: clone(next), heads: headsOf(e) };
    }
    return res;
  };
  // Wie der Kern ein Gerät ohne Namen nennt.
  const unnamed = () => t('einem anderen Gerät');
  const foreignEdit = (id: string, blocks: BlockJson[], device = unnamed()) => {
    const e = get(id);
    const restored = e.meta.deletedAt !== null;
    if (restored) setDeleted(e, null, device);
    store(e, blocks, device);
    arrived({ kind: 'document', id });
    if (restored) notice({ kind: 'restoredFromTrash', object: { kind: 'document', id }, title: e.meta.title, device });
  };
  const putTitle = (e: Entry, title: string, by: string | null = null) => {
    if (e.meta.title !== title) stamp(e.stamps.meta, ['title'], ++writes, by);
    e.meta.title = title;
    e.everTitled ||= title.trim() !== '';
    e.meta.updatedAt = clock();
    review.prune();
  };
  const foreignTitle = (id: string, title: string, device = unnamed()) => {
    putTitle(get(id), title, device);
    arrived({ kind: 'document', id });
  };
  const putPerson = (e: PersonEntry, d: PersonData, by: string | null = null) => {
    const changed = changedFields({ ...personData(e.person) }, { ...d });
    if (!changed.length) return;
    stamp(e.stamps, changed, ++writes, by);
    writePerson(e, d, clock());
    review.prune();
  };
  const foreignPerson = (id: string, change: Partial<PersonData>, device = unnamed()) => {
    const e = getPerson(id);
    const restored = e.person.deletedAt !== null;
    if (restored) setPersonDeleted(e, null, device);
    putPerson(e, normalizePerson({ ...personData(e.person), ...change }), device);
    arrived({ kind: 'person', id });
    if (restored) notice({ kind: 'restoredFromTrash', object: { kind: 'person', id }, title: e.person.displayName, device });
  };
  const move = <T,>(id: string, from: Map<string, T>, to: Map<string, T>) => {
    const e = from.get(id);
    if (e) to.set(id, e);
    from.delete(id);
  };
  const foreignPurge = (object: SyncObject, how: PurgeThere = {}) => {
    const { title } = object.kind === 'person' ? { title: getPerson(object.id).person.displayName } : get(object.id).meta;
    const device = review.ask(object, how);
    if (how.presentHere === false) {
      move(object.id, docs, parkedDocs);
      move(object.id, people, parkedPeople);
    }
    arrived(object);
    notice({ kind: 'question', object, title, device });
  };
  const decidedThere = (id: string, keep?: boolean) => {
    review.forget(id);
    const kind = people.has(id) || parkedPeople.has(id) ? 'person' : 'document';
    if (keep) {
      move(id, parkedDocs, docs);
      move(id, parkedPeople, people);
    } else if (keep === false) {
      docs.delete(id);
      people.delete(id);
    }
    parkedDocs.delete(id);
    parkedPeople.delete(id);
    arrived({ kind, id });
  };
  const metaOf = (e: Entry): DocumentMeta => {
    const ex = extractBlocks(e.blocks, personName, docTitle);
    const snippet = ex.text.length > 200 ? ex.text.slice(0, 200) + '…' : ex.text;
    const open = findTasks(e.blocks).filter((t) => !t.checked);
    const next = open.filter((t) => t.dueAt !== null).sort((a, b) => a.dueAt! - b.dueAt!)[0];
    return { ...e.meta, snippet, tags: ex.tags, openTasks: open.length, nextDueAt: next?.dueAt ?? null, nextDueAllDay: next?.dueAllDay ?? false };
  };
  const live = () => [...docs.values()].filter((e) => e.meta.deletedAt === null).map(metaOf);
  const allTasks = (): Task[] =>
    [...docs.values()]
      .filter((e) => e.meta.deletedAt === null)
      .flatMap((e) => {
        const document = metaOf(e);
        return findTasks(e.blocks, [], personName, docTitle).map((t) => ({ documentId: e.meta.id, ...t, checkedAt: t.checked ? (e.checkedAt.get(t.blockId) ?? null) : null, document }));
      });
  const byCheckedDesc = (a: Task, b: Task) => (b.checkedAt ?? 0) - (a.checkedAt ?? 0);
  const topicsFirst = (a: DocumentMeta, b: DocumentMeta) => Number(b.kind === 'topic') - Number(a.kind === 'topic');
  const byAnchorDesc = (a: DocumentMeta, b: DocumentMeta) => b.anchorAt - a.anchorAt || b.id.localeCompare(a.id);

  const api: WeileApi = {
    async createDocument(tz, anchorAt) {
      if (!tz.trim()) throw new Error('Ungültig: Zeitzone fehlt');
      const now = clock();
      const id = `doc-${String(++seq).padStart(4, '0')}`;
      const e: Entry = {
        meta: { id, title: '', anchorAt: anchorAt ?? now, anchorTz: tz, createdAt: now, updatedAt: now, deletedAt: null, kind: 'note', agentCreated: false, agentChangedAt: null },
        blocks: [],
        versions: [],
        checkedAt: new Map(),
        stamps: { meta: new Map(), structure: new Map(), blocks: new Map() },
        deletedBy: new Map(),
        lastWrite: 0,
      };
      docs.set(id, e);
      return metaOf(e);
    },
    async appendBlocks(id, blocks) {
      if (get(id).meta.kind === 'canvas') throw new Error('Ungültig: An ein Canvas lässt sich kein Text anhängen');
      const res = storeWhole(get(id), [...get(id).blocks, ...clone(blocks)]);
      if (openDocuments.has(id)) {
        addPending(id, { kind: 'append', blocks: clone(blocks), at: res.created.length ? get(id).lastWrite : null, prior: [] });
        appendHandlers.forEach((h) => h({ id, blocks: clone(blocks) }));
      }
      return res;
    },
    onBlocksAppended(handler) {
      appendHandlers.add(handler);
      return () => appendHandlers.delete(handler);
    },
    onTaskEdited(handler) {
      taskEditHandlers.add(handler);
      return () => taskEditHandlers.delete(handler);
    },
    async documentMeta(id) {
      return metaOf(get(id));
    },
    async getDocument(id, opts) {
      const e = get(id);
      const heads = headsOf(e);
      if (opts?.forEditor) loaded(id, e.blocks, heads);
      return { ...metaOf(e), blocks: clone(e.blocks), heads };
    },
    async saveDocument(id, input, base) {
      const e = get(id);
      if (!base) {
        const blocks = mergePending(id, input);
        mayFail();
        return storeWhole(e, blocks);
      }
      const pending = mergePendingFrom(id, input, base);
      try {
        mayFail();
        const res = storeFrom(e, input, pending.blocks, pending.base);
        if (pending.added) res.merged ??= { title: e.meta.title, blocks: clone(e.blocks), heads: headsOf(e) };
        pending.settle(res);
        return res;
      } catch (error) {
        pending.settle(null);
        throw error;
      }
    },
    async setTitle(id, title, base) {
      const e = get(id);
      const stamps = e.stamps.meta;
      if (base) {
        const now = { title: e.meta.title };
        const r = applyInput(now, stamps, { title: base.before }, { title }, base.heads);
        conflict('document', id, null, r.others);
        if (title !== base.before && e.meta.deletedAt !== null && !knows(base.heads, stamps.get('deletedAt')?.at ?? 0)) setDeleted(e, null);
        if (!r.written.length) return { ...metaOf(e), heads: markOf(stamps) };
      }
      putTitle(e, title);
      return { ...metaOf(e), heads: markOf(stamps) };
    },
    async setAnchor(id, anchorAt, tz) {
      if (!tz.trim()) throw new Error('Ungültig: Zeitzone fehlt');
      const e = get(id);
      Object.assign(e.meta, { anchorAt, anchorTz: tz, updatedAt: clock() });
      return metaOf(e);
    },
    async createTopic(tz, title) {
      const m = await api.createDocument(tz);
      const e = get(m.id);
      e.meta.kind = 'topic';
      e.meta.title = title.trim();
      e.everTitled = e.meta.title !== '';
      return metaOf(e);
    },
    async createCanvas(tz) {
      const e = get((await api.createDocument(tz)).id);
      e.meta.kind = 'canvas';
      return metaOf(e);
    },
    async setKind(id, kind) {
      const e = get(id);
      if (e.meta.kind === 'canvas' || kind === 'canvas') throw new Error('Ungültig: Ein Canvas lässt sich nicht umwandeln');
      if (e.meta.deletedAt !== null) throw new Error(`Ungültig: Dokument ${id} liegt im Papierkorb`);
      if (e.meta.kind !== kind) Object.assign(e.meta, { kind, updatedAt: clock() });
      return metaOf(e);
    },
    async listTopics() {
      const notes = live().filter((m) => m.kind !== 'topic');
      return live()
        .filter((m) => m.kind === 'topic')
        .map((m) => {
          const from = notes.filter((n) => extractBlocks(get(n.id).blocks).links.includes(m.id));
          const lastMentionAt = from.length ? Math.max(...from.map((n) => n.anchorAt)) : null;
          return { ...m, mentions: from.length, lastMentionAt };
        })
        .sort((a, b) => Math.max(b.updatedAt, b.lastMentionAt ?? 0) - Math.max(a.updatedAt, a.lastMentionAt ?? 0) || a.id.localeCompare(b.id));
    },
    async listDocuments(opts = {}) {
      const tag = opts.tag ? normalizeTag(opts.tag) : null;
      return live()
        .filter((m) => m.kind !== 'topic')
        .filter((m) => (opts.from === undefined || m.anchorAt >= opts.from) && (opts.to === undefined || m.anchorAt <= opts.to))
        .filter((m) => !tag || m.tags.includes(tag))
        .sort(byAnchorDesc);
    },
    async history(id) {
      return get(id).versions.map((v) => ({ at: v.at }));
    },
    async documentAt(id, at) {
      const v = get(id).versions.filter((x) => x.at <= at).pop();
      return v ? clone(v.blocks) : [];
    },
    async restoreVersion(id, at) {
      return storeWhole(get(id), await api.documentAt(id, at));
    },
    async blockHistory(id, blockId) {
      // Aus den Schnappschüssen: jede Änderung des Blocks selbst (ohne Kinder) ist eine Fassung.
      const out: BlockVersion[] = [];
      let last: string | null = null;
      for (const v of get(id).versions) {
        const b = findBlock(v.blocks, blockId);
        const own = b ? JSON.stringify({ ...b, children: [] }) : null;
        if (own === last) continue;
        if (own === null && last === null) continue;
        last = own;
        const versionId = ++versionSeq;
        const block = b ? { ...clone(b), children: [] } : null;
        blockVersions.set(versionId, { docId: id, blockId, block });
        out.push({ versionId, at: v.at, until: v.at, deleted: block === null, block, byAgent: false });
      }
      return out;
    },
    async restoreBlock(id, versionId) {
      const v = blockVersions.get(versionId);
      if (!v || v.docId !== id) throw new Error(`Nicht gefunden: Fassung ${versionId} in Dokument ${id}`);
      if (!v.block) throw new Error('Ungültig: Eine Löschung lässt sich nicht wiederherstellen');
      const blocks = clone(get(id).blocks);
      const cur = findBlock(blocks, v.blockId);
      if (!cur) throw new Error(`Nicht gefunden: Block ${v.blockId} ist nicht mehr im Dokument`);
      Object.assign(cur, { type: v.block.type, props: clone(v.block.props), content: clone(v.block.content) });
      return storeWhole(get(id), blocks);
    },
    async near(id, windowMs) {
      const me = metaOf(get(id));
      if (me.kind === 'topic') return [];
      return live()
        .filter((m) => m.id !== id && m.kind !== 'topic' && Math.abs(m.anchorAt - me.anchorAt) <= windowMs)
        .sort((a, b) => Math.abs(a.anchorAt - me.anchorAt) - Math.abs(b.anchorAt - me.anchorAt))
        .map((m) => {
          const mine = extractBlocks(get(id).blocks).people;
          const theirs = extractBlocks(get(m.id).blocks).people;
          const sharedPeople = mine.filter((p) => theirs.includes(p)).map(personName).filter((n): n is string => n !== null);
          return { ...m, deltaMs: m.anchorAt - me.anchorAt, sharedTags: m.tags.filter((t) => me.tags.includes(t)), sharedPeople };
        });
    },
    async parallel(id) {
      const mine = get(id).versions.map((v) => v.at);
      const margin = 5 * 60_000;
      return [...docs.values()]
        .filter((e) => e.meta.id !== id && e.meta.deletedAt === null)
        .map((e) => ({ e, hits: e.versions.map((v) => v.at).filter((t) => mine.some((m) => Math.abs(m - t) <= margin)) }))
        .filter((x) => x.hits.length)
        .map((x) => ({ ...metaOf(x.e), from: Math.min(...x.hits), to: Math.max(...x.hits) }));
    },
    async graph() {
      const documents = live();
      const visible = new Set(documents.map((m) => m.id));
      const alive = [...people.values()].filter((p) => p.person.deletedAt === null);
      const known = new Set(alive.map((p) => p.person.id));
      const links: [string, string][] = [];
      const tags: [string, string][] = [];
      const mentions: [string, string][] = [];
      for (const m of documents) {
        const ex = extractBlocks(get(m.id).blocks);
        for (const l of new Set(ex.links)) if (l !== m.id && visible.has(l)) links.push([m.id, l]);
        for (const tg of new Set(ex.tags)) tags.push([m.id, tg]);
        for (const p of new Set(ex.people)) if (known.has(p)) mentions.push([m.id, p]);
      }
      return {
        documents,
        people: alive.map((p) => ({ id: p.person.id, displayName: p.person.displayName })),
        links,
        tags,
        mentions,
      };
    },
    async backlinks(id) {
      get(id);
      return [...docs.values()]
        .filter((e) => e.meta.id !== id && e.meta.deletedAt === null && extractBlocks(e.blocks).links.includes(id))
        .map(metaOf)
        .sort(byAnchorDesc);
    },
    // Wie `Store::search`: Jedes Wort trifft als Wortanfang und steht irgendwo im Dokument, in
    // einer Zeile des Suchindex (Titel oder ein einzelner Block ohne seine Kinder); `#tag` filtert nach Tags.
    async search(query) {
      const words = query.split(/\s+/).filter(Boolean);
      const tags = words.filter((w) => w.startsWith('#')).map(normalizeTag).filter(Boolean);
      const terms = words.filter((w) => !w.startsWith('#')).map(tokens).filter((term) => term.length);
      if (!tags.length && !terms.length) return [];
      const units = (e: Entry): string[] => {
        const out = e.meta.title.trim() ? [e.meta.title] : [];
        const visit = (bs: BlockJson[]) =>
          bs.forEach((b) => {
            out.push(extractBlocks([{ ...b, children: [] }], personName, docTitle).text);
            visit(b.children ?? []);
          });
        visit(e.blocks);
        return out;
      };
      return [...docs.values()]
        .filter((e) => e.meta.deletedAt === null)
        .flatMap((e) => {
          const m = metaOf(e);
          if (!tags.every((t) => m.tags.includes(t))) return [];
          if (!terms.length) return [{ ...m, excerpt: m.snippet }];
          const found = units(e).map((text) => {
            const ts = tokens(text);
            return { text, terms: terms.filter((term) => matchesTerm(ts, term)) };
          });
          if (!terms.every((term) => found.some((u) => u.terms.includes(term)))) return [];
          // Auszug aus der Zeile mit den meisten gesuchten Wörtern.
          const best = found.reduce((a, b) => (b.terms.length > a.terms.length ? b : a));
          return [{ ...m, excerpt: markFirst(best.text, best.terms) }];
        })
        .sort((a, b) => topicsFirst(a, b) || byAnchorDesc(a, b));
    },
    async suggestDocuments(query, around, exclude) {
      const q = query.trim().toLowerCase();
      return live()
        .filter((m) => m.id !== exclude && `${m.title} ${m.snippet}`.toLowerCase().includes(q))
        .sort((a, b) => topicsFirst(a, b) || Math.abs(a.anchorAt - around) - Math.abs(b.anchorAt - around))
        .slice(0, 10);
    },
    async allTags() {
      const counts = new Map<string, number>();
      live().forEach((m) => m.tags.forEach((t) => counts.set(t, (counts.get(t) ?? 0) + 1)));
      return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
    },
    async listTasks(includeDone) {
      const all = allTasks();
      // Stabil sortiert: innerhalb eines Dokuments bleibt die Dokument-Reihenfolge erhalten.
      const open = all.filter((t) => !t.checked).sort((a, b) => byAnchorDesc(a.document, b.document));
      const done = all.filter((t) => t.status === 'closed').sort(byCheckedDesc).slice(0, 100);
      return includeDone ? [...open, ...done] : open;
    },
    async listArchivedTasks() {
      return allTasks().filter((t) => t.status === 'archived').sort(byCheckedDesc).slice(0, 200);
    },
    async setTaskStatus(documentId, blockId, status) {
      return editTask(documentId, blockId, { kind: 'status', status });
    },
    async archiveClosedTasks() {
      const closed = allTasks().filter((t) => t.status === 'closed');
      for (const t of closed) await api.setTaskStatus(t.documentId, t.blockId, 'archived');
      return closed.length;
    },
    async setTaskChecked(documentId, blockId, checked) {
      return editTask(documentId, blockId, { kind: 'status', status: checked ? 'closed' : 'open' });
    },
    async setTaskDue(documentId, blockId, due) {
      if (due && (!(due.at > 0) || !due.tz.trim())) throw new Error('Ungültig: Fälligkeit ohne Zeitpunkt oder Zeitzone');
      return editTask(documentId, blockId, { kind: 'due', due });
    },
    async listLinks() {
      const out: SavedLink[] = [];
      for (const e of docs.values()) {
        if (e.meta.deletedAt !== null) continue;
        const visit = (bs: BlockJson[]) =>
          bs.forEach((b) => {
            if (b.type === BOOKMARK_TYPE) {
              const since = e.versions.find((v) => flatBlocks(v.blocks).get(b.id)?.type === BOOKMARK_TYPE)?.at ?? e.meta.updatedAt;
              out.push({ documentId: e.meta.id, blockId: b.id, ...linkProps(b.props), savedAt: since, document: metaOf(e) });
            }
            visit(b.children ?? []);
          });
        visit(e.blocks);
      }
      const order = (l: SavedLink) => `${l.documentId}/${l.blockId}`;
      return out.sort((a, b) => b.savedAt - a.savedAt || (order(a) < order(b) ? -1 : 1));
    },
    async linkCollection(tz, title) {
      const usable = (e: Entry | undefined) => e?.meta.kind === 'topic' && e.meta.deletedAt === null;
      const known = docs.get(String(settings.get('links.collection')));
      const e = usable(known) ? known : [...docs.values()].find((x) => usable(x) && x.meta.title === title.trim());
      const m = e ? metaOf(e) : await api.createTopic(tz, title);
      settings.set('links.collection', m.id);
      return m;
    },
    async editLink(documentId, blockId, link) {
      return editTask(documentId, blockId, { kind: 'link', link });
    },
    async deleteLink(documentId, blockId) {
      const e = get(documentId);
      if (openDocuments.has(documentId)) throw new Error('Ungültig: Die Notiz ist gerade geöffnet. Bitte den Link dort löschen');
      if (flatBlocks(e.blocks).get(blockId)?.type !== BOOKMARK_TYPE) throw new Error(`Nicht gefunden: Link ${blockId} in Dokument ${documentId}`);
      const without = (bs: BlockJson[]): BlockJson[] => bs.flatMap((b) => (b.id === blockId ? (b.children ?? []) : [{ ...b, children: without(b.children ?? []) }]));
      return storeWhole(e, without(e.blocks));
    },
    async fetchPage(url) {
      calls.push(`fetchPage:${url}`);
      const html = await pages.get(url);
      if (html === undefined) throw new Error('Seiten lassen sich nur in der App abrufen');
      return { url, html };
    },
    async openLink(url) {
      if (!/^https?:\/\//i.test(url)) throw new Error('Bitte eine Adresse mit https:// oder http:// angeben');
      calls.push(`openLink:${url}`);
    },
    async trash(id) {
      const e = get(id);
      setDeleted(e, clock());
      emit('sync-changed');
      emit('calendar-changed');
      return metaOf(e);
    },
    async restore(id) {
      const e = get(id);
      setDeleted(e, null);
      emit('sync-changed');
      emit('calendar-changed');
      return metaOf(e);
    },
    async listTrash() {
      return [...docs.values()].filter((e) => e.meta.deletedAt !== null).map(metaOf);
    },
    windowsSupported: false,
    async openDocWindow(): Promise<never> {
      throw new Error(t('Eigene Fenster gibt es nur in der Desktop-App'));
    },
    async focusDocWindow() {
      return false;
    },
    async docWindowOpen() {
      return false;
    },
    async showInMain() {},
    onOpenInMain: () => () => {},
    onDocWindowOpened: () => () => {},
    async setWindowTitle() {},
    async discardIfEmpty(id) {
      const e = docs.get(id);
      if (!e || e.meta.deletedAt !== null || e.meta.title !== '' || e.everTitled) return false;
      if (hasContent(e.blocks) || e.versions.some((v) => hasContent(v.blocks))) return false;
      docs.delete(id);
      return true;
    },
    async purge(id) {
      if (get(id).meta.deletedAt === null) throw new Error(`Ungültig: Dokument ${id} ist nicht im Papierkorb`);
      docs.delete(id);
    },
    async emptyTrash() {
      const ids = (await api.listTrash()).map((m) => m.id);
      ids.forEach((id) => docs.delete(id));
      return ids.length;
    },
    async getSetting<T>(key: string) {
      rejectShared(key);
      return (settings.has(key) ? clone(settings.get(key)) : null) as T | null;
    },
    async setSetting(key, value) {
      rejectShared(key);
      settings.set(key, clone(value));
    },
    async sharedSettings() {
      const unlinkedHidden: Record<string, string[]> = {};
      for (const [doc, people] of hiddenUnlinked) unlinkedHidden[doc] = [...people].sort();
      return { contextWindowHours: contextWindow, myEmails: [...myEmails].sort(), unlinkedHidden };
    },
    async setContextWindow(hours) {
      contextWindow = hours;
      emit('settings-changed');
    },
    async setMyEmail(address, mine) {
      const email = normalizeEmail(address);
      if (!email) throw new Error('Ungültig: Adresse fehlt');
      if (mine) myEmails.add(email);
      else myEmails.delete(email);
      emit('settings-changed');
    },
    async hideUnlinked(documentId, personId) {
      // Wie `hide_unlinked` im Kern, samt der größten Länge eines Schlüssels.
      const tooLong = [...`unlinkedHidden:${documentId}:${personId}`].length > 512;
      if (!documentId || documentId.includes(':') || !personId || tooLong) throw new Error('Ungültig: Kennung des Dokuments oder der Person fehlt oder ist ungültig');
      hiddenUnlinked.set(documentId, (hiddenUnlinked.get(documentId) ?? new Set()).add(personId));
      emit('settings-changed');
    },
    onSettingsChanged: (h) => subscribe('settings-changed', h),
    async quickNoteStatus() {
      return null;
    },
    async setQuickNoteShortcut() {
      throw new Error(t('Systemweite Kürzel gibt es nur in der Desktop-App'));
    },
    onQuickNote(handler) {
      quickNoteHandlers.add(handler);
      return () => quickNoteHandlers.delete(handler);
    },
    async quickTaskStatus() {
      return null;
    },
    async setQuickTaskShortcut() {
      throw new Error(t('Systemweite Kürzel gibt es nur in der Desktop-App'));
    },
    onQuickTask(handler) {
      quickTaskHandlers.add(handler);
      return () => quickTaskHandlers.delete(handler);
    },
    async backgroundStatus() {
      return null;
    },
    async setRunInBackground() {
      throw new Error(t('Hintergrundbetrieb gibt es nur in der Desktop-App'));
    },
    async answerClose(choice) {
      calls.push(`answerClose:${choice}`);
      return { enabled: choice !== 'quit', asked: choice !== 'cancel' };
    },
    async requestQuit() {
      calls.push('requestQuit');
    },
    async quitReady(unsaved) {
      calls.push(`quitReady:${unsaved ? 'unsaved' : 'saved'}`);
    },
    async quitQuestionShown(ask) {
      calls.push(`quitQuestionShown:${ask}`);
    },
    async quitAnyway() {
      calls.push('quitAnyway');
    },
    async cancelQuit() {
      calls.push('cancelQuit');
    },
    async autostartStatus() {
      return null;
    },
    async setAutostart() {
      throw new Error(t('Autostart gibt es nur in der Desktop-App'));
    },
    async reminderSettings() {
      return null;
    },
    async setReminderSettings() {
      throw new Error(t('Erinnerungen gibt es nur in der Desktop-App'));
    },
    async testNotification() {
      throw new Error(t('Benachrichtigungen gibt es nur in der Desktop-App'));
    },
    onOpenTasks: (h) => subscribe('open-tasks', h),
    onBackgroundAsk: (h) => subscribe('background-ask', h),
    onWindowHidden: (h) => subscribe('window-hidden', h),
    onQuitRequested: (h) => subscribe('quit-requested', (round) => h((quitRound = Number(round ?? 0)))),
    // In Tests ist die Frage JSON, wie über die Brücke zum Backend.
    onQuitQuestion: (h) => subscribe('quit-question', (q) => h(q ? (JSON.parse(q) as QuitQuestion) : null)),
    onQuitCancelled: (h) => subscribe('quit-cancelled', (next) => h(next ? Number(next) : quitRound + 1)),
    async agentStatus() {
      return null;
    },
    // Die Vorschau hat keinen MCP-Server; Tests füllen das Protokoll über `recordAgentCall`.
    async agentLog(limit: number) {
      return clone(agentLog.slice(0, limit));
    },
    async clearAgentLog() {
      agentLog.length = 0;
    },
    onAgentActivity: (h) => subscribe('agent-activity', h),
    async addAttachment(file: File) {
      const bytes = await file.arrayBuffer();
      const hash = await fakeHash(bytes);
      if (!attachments.has(hash)) {
        attachments.set(hash, {
          file,
          attachment: { hash, name: file.name, mime: file.type || 'application/octet-stream', size: bytes.byteLength, createdAt: clock() },
        });
      }
      return { attachment: clone(attachments.get(hash)!.attachment), url: `attachment:${hash}`, takenAt: null };
    },
    attachmentUrl(url: string) {
      const hash = url.startsWith('attachment:') ? url.slice('attachment:'.length) : null;
      const e = hash && !filesAway.has(hash) ? attachments.get(hash) : undefined;
      if (!e) return url;
      if (!e.objectUrl) e.objectUrl = typeof URL.createObjectURL === 'function' ? URL.createObjectURL(e.file) : `blob:vorschau/${hash}`;
      return e.objectUrl;
    },
    async attachmentState(hash: string) {
      calls.push(`attachmentState:${hash}`);
      return attachmentState(hash);
    },
    async openAttachment(hash: string) {
      const e = filesAway.has(hash) ? undefined : attachments.get(hash);
      if (!e) throw new Error(t('Anhang nicht gefunden'));
      calls.push(`openAttachment:${e.attachment.name}`);
      window.open(api.attachmentUrl(`attachment:${hash}`), '_blank');
    },
    async openProjectLink(which: ProjectLink) {
      calls.push(`openProjectLink:${which}`);
      window.open(PROJECT_LINKS[which], '_blank', 'noopener');
    },
    async language() {
      return { choice: languageChoice, system: navigator.language || 'en' };
    },
    async setLanguage(choice: LangChoice) {
      calls.push(`setLanguage:${choice}`);
      languageChoice = choice;
    },
    async libraryGeneration() {
      return 1;
    },
    onLibraryReplaced: (h) => subscribe('library-replaced', h),
    async libraryStatus() {
      return null;
    },
    async moveLibrary(): Promise<never> {
      throw new Error(t('Den Speicherort gibt es nur in der Desktop-App'));
    },
    async openLibrary(): Promise<never> {
      throw new Error(t('Den Speicherort gibt es nur in der Desktop-App'));
    },
    async confirmOpenLibrary(): Promise<never> {
      throw new Error(t('Den Speicherort gibt es nur in der Desktop-App'));
    },
    async deletePreviousLibrary(): Promise<never> {
      throw new Error(t('Den Speicherort gibt es nur in der Desktop-App'));
    },
    async revealLibrary() {},
    async backupStatus() {
      return null;
    },
    async backupNow(): Promise<never> {
      throw new Error(t('Backups gibt es nur in der Desktop-App'));
    },
    async backupIsOtherLibrary() {
      return false;
    },
    async restoreBackup(): Promise<never> {
      throw new Error(t('Backups gibt es nur in der Desktop-App'));
    },
    async chooseBackupDir(): Promise<never> {
      throw new Error(t('Backups gibt es nur in der Desktop-App'));
    },
    async resetBackupDir(): Promise<never> {
      throw new Error(t('Backups gibt es nur in der Desktop-App'));
    },
    async chooseSecondBackupDir(): Promise<never> {
      throw new Error(t('Backups gibt es nur in der Desktop-App'));
    },
    async resetSecondBackupDir(): Promise<never> {
      throw new Error(t('Backups gibt es nur in der Desktop-App'));
    },
    async createLibraryFromBackup(): Promise<never> {
      throw new Error(t('Den Speicherort gibt es nur in der Desktop-App'));
    },
    async clearBackupWarnings() {},
    onBackupWarning: () => () => {},
    async syncStatus() {
      return shownSync();
    },
    async syncEnable() {
      return changeSync('syncEnable', () => running);
    },
    async syncRetry() {
      return changeSync('syncRetry', () => running);
    },
    async syncNewKey() {
      return changeSync('syncNewKey', () => ({ ...running, removedHere: false, peers: [] }));
    },
    async syncSetPaused(paused) {
      return changeSync(`syncSetPaused:${paused}`, () => ({ paused, running: !paused }));
    },
    async syncSetPort(port) {
      return changeSync(`syncSetPort:${port}`, () => ({ ...running, port }));
    },
    async syncSetName(name) {
      return changeSync(`syncSetName:${name}`, () => ({ name }));
    },
    async syncAllowPairing(on) {
      return changeSync(`syncAllowPairing:${on}`, () => ({ pairingUntil: on ? clock() + 5 * 60_000 : null }));
    },
    async syncConnect(target, mode) {
      changeSync(`syncConnect:${mode}:${target.kind === 'found' ? target.deviceId : target.text}`);
      return { joined: mode === 'join', formerPeers: [], warning: null };
    },
    async syncAnswerPairing(ok) {
      changeSync(`syncAnswerPairing:${ok}`, () => ({ pairing: null }));
    },
    async syncCancelConnect() {
      changeSync('syncCancelConnect', () => ({ pairing: null, joining: null, busy: false }));
    },
    async syncRemovePeer(deviceId) {
      return changeSync(`syncRemovePeer:${deviceId}`, (s) => ({ peers: s.peers.filter((p) => p.deviceId !== deviceId) }));
    },
    async syncLeave() {
      const names = sync?.peers.filter((p) => !p.connected).map((p) => p.name) ?? [];
      changeSync('syncLeave', () => ({ enabled: false, running: false, paused: false, peers: [] }));
      return names;
    },
    async syncCheck(deviceId) {
      return checked('syncCheck', deviceId);
    },
    async syncResync(deviceId) {
      return checked('syncResync', deviceId);
    },
    async syncSaveDiagnostic(deviceId) {
      changeSync(`syncSaveDiagnostic:${deviceId}`);
      return t('Browser-Vorschau – nichts geschrieben ({name})', { name: 'weile-sync.json' });
    },
    async syncConflicts(objectId) {
      return noSync() ? [] : review.conflicts(objectId);
    },
    async syncResolveConflict({ conflict: c, seen }, uid) {
      needSync();
      const { values, kept } = review.choose(c, seen, uid);
      const object: SyncObject = { kind: c.objectKind === 'person' ? 'person' : 'document', id: c.objectId };
      if (object.kind === 'person') {
        const e = getPerson(object.id);
        putPerson(e, { ...personData(e.person), ...values });
      } else if (c.objectKind === 'document') {
        if (values && 'title' in values) putTitle(get(object.id), values.title as string);
      } else {
        const e = get(object.id);
        const content = flatBlocks(e.blocks);
        const now = blockFields(content.get(c.target)!);
        if (values) content.set(c.target, blockOf(c.target, { ...now, ...values }));
        else content.delete(c.target);
        if (kept) stamp(e.stamps.blocks.get(c.target)!, Object.keys(now), ++writes, null);
        store(e, arrange(content, e.blocks, []));
      }
      arrived(object);
    },
    async syncQuestions() {
      return noSync() ? [] : review.questions();
    },
    async syncAnswerQuestion({ question: { target, deletionUid }, seen }, keep) {
      needSync();
      review.answer(target, deletionUid, seen, keep);
      move(target.id, parkedDocs, docs);
      move(target.id, parkedPeople, people);
      if (!keep) {
        docs.delete(target.id);
        people.delete(target.id);
      }
      arrived(target);
    },
    async syncReplaced(id) {
      if (!noSync()) return [];
      const replaced = review.conflicts(id).filter((v) => v.conflict.kind !== 'deleted').flatMap((v) => v.sides.map((s) => ({ ...s, target: v.conflict.target })));
      return replaced.filter((s) => !s.current).map(({ target, uid, text }) => ({ target, uid, title: text }));
    },
    async syncAdoptedFrom({ kind, id }, over) {
      const from = (stamps: Stamps | undefined, heads: string | null) => [...(stamps?.values() ?? [])].filter((s) => s.by !== null && !knows(heads, s.at));
      const { meta, structure, blocks = {} } = over;
      const e = kind === 'document' ? get(id) : null;
      const unseen = !e
        ? from(getPerson(id).stamps, meta ?? null)
        : [
            ...(meta === undefined ? [] : from(e.stamps.meta, meta)),
            ...(structure === undefined ? [] : from(e.stamps.structure, structure)),
            ...Object.entries(blocks).flatMap(([block, heads]) => from(e.stamps.blocks.get(block), heads ?? null)),
          ];
      return unseen.sort((a, b) => b.at - a.at)[0]?.by ?? null;
    },
    onSyncNotice: (h) => {
      noticeHandlers.add(h);
      return () => void noticeHandlers.delete(h);
    },
    onAttachmentArrived: (h) => {
      attachmentHandlers.add(h);
      return () => void attachmentHandlers.delete(h);
    },
    onSyncChanged: (h) => subscribe('sync-changed', h),
    onSyncPairing: (h) => subscribe('sync-pairing', () => h(sync?.pairing ?? null)),
    onSyncPairingEnded: (h) => {
      pairingEndHandlers.add(h);
      return () => pairingEndHandlers.delete(h);
    },
    onSyncJoinProgress: (h) => subscribe('sync-join-progress', () => sync?.joining && h(sync.joining)),
    async setAgentAccess() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async setAgentAllowWrite() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async setAgentAllowPeople() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async setAgentAllowEdit() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async documentOpened(id: string) {
      openDocuments.set(id, (openDocuments.get(id) ?? 0) + 1);
    },
    async documentClosed(id: string) {
      const n = (openDocuments.get(id) ?? 0) - 1;
      if (n > 0) openDocuments.set(id, n);
      else {
        openDocuments.delete(id);
        pendingOps.delete(id);
      }
    },
    async setAgentPeopleDetails() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async setAgentPermission() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async chooseAgentImportDir() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async clearAgentImportDir() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async renewAgentToken() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async addToClaudeDesktop() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    async setAgentPort() {
      throw new Error(t('Den Zugang für KI-Agenten gibt es nur in der Desktop-App'));
    },
    onDocumentsChanged: (h) => subscribe('documents-changed', h),
    async listCalendars() {
      return clone(calendars.map((c) => ({ ...c, events: calendarEventList.filter((e) => e.calendarId === c.id).length })));
    },
    async addCalendar() {
      throw new Error(t('Kalender-Abos gibt es nur in der Desktop-App'));
    },
    async renameCalendar(id, name) {
      const c = calendars.find((x) => x.id === id);
      if (!c) throw new Error(`Nicht gefunden: Kalender ${id}`);
      if (!name.trim()) throw new Error('Ungültig: Name fehlt');
      c.name = name.trim();
      calendarEventList.filter((e) => e.calendarId === id).forEach((e) => (e.calendarName = c.name));
      emit('calendar-changed');
      return clone(c);
    },
    async removeCalendar(id) {
      const i = calendars.findIndex((x) => x.id === id);
      if (i >= 0) calendars.splice(i, 1);
      for (let j = calendarEventList.length - 1; j >= 0; j--) if (calendarEventList[j].calendarId === id) calendarEventList.splice(j, 1);
      for (const k of [...eventNotes.keys()]) if (k.startsWith(`${id}|`)) eventNotes.delete(k);
      emit('calendar-changed');
    },
    async refreshCalendars() {
      return api.listCalendars();
    },
    async calendarEvents(from, to) {
      return clone(
        calendarEventList
          .filter((e) => e.startAt < to && (e.endAt > from || (e.endAt === e.startAt && e.startAt >= from)))
          .sort((a, b) => a.startAt - b.startAt || a.summary.localeCompare(b.summary))
          .map((e) => {
            return { ...e, noteId: liveNotes(eventKey(e.calendarId, e.uid, e.instance))[0] ?? null };
          }),
      );
    },
    async linkEventNote(calendarId, uid, instance, documentId) {
      if (!docs.has(documentId)) throw new Error(`Nicht gefunden: Dokument ${documentId}`);
      const key = eventKey(calendarId, uid, instance);
      eventNotes.set(key, [...new Set([...(eventNotes.get(key) ?? []), documentId])]);
      emit('calendar-changed');
    },
    async eventNoteSiblings(id) {
      const events = [...eventNotes.keys()].map(liveNotes).filter((notes) => notes.includes(id));
      return [...new Set(events.flat())].filter((other) => other !== id).map((other) => clone(metaOf(get(other))));
    },
    onCalendarChanged: (h) => subscribe('calendar-changed', h),
    async mailInboxInfo() {
      return mailInfo();
    },
    async saveMailInbox(config, password, turnOff = [], wasEnabled = mailConfig.enabled) {
      const senders = config.allowedSenders
        .flatMap((x) => x.split(/[,;\s]+/))
        .map((x) => x.trim().replace(/^<|>$/g, '').toLowerCase())
        .filter(Boolean);
      const bad = senders.find((x) => !/^[^@\s]+@[^@\s]+\.[^@\s.]+$/.test(x));
      if (bad) throw new Error(`„${bad}“ ist keine gültige Mail-Adresse`);
      const next: MailConfig = { ...config, host: config.host.trim().toLowerCase(), username: config.username.trim(), allowedSenders: [...new Set(senders)] };
      if (next.enabled) {
        if (!next.host) throw new Error('Bitte den IMAP-Server angeben, z. B. imap.example.org');
        if (!next.username) throw new Error('Benutzername fehlt');
        if (next.allowedSenders.length === 0) throw new Error('Mindestens eine erlaubte Absender-Adresse angeben – sonst würde jede Mail eine Notiz');
        if (!password && !mailPassword) throw new Error('Bitte das Passwort eingeben');
      }
      if (password) mailPassword = true;
      // Inzwischen von einem anderen Gerät ausgeschaltet: Bloßes Speichern schaltet nicht wieder ein.
      if (wasEnabled && !mailConfig.enabled && !turnOff.length) next.enabled = false;
      mailConfig = next;
      if (next.enabled) mailTurnedOff = false;
      if (next.enabled) mailOthers = mailOthers.filter((o) => !turnOff.includes(o.deviceId));
      emit('mail-inbox-changed');
      return mailInfo();
    },
    async testMailInbox() {
      throw new Error(t('Den Mail-Eingang gibt es nur in der Desktop-App'));
    },
    async checkMailInbox() {
      throw new Error(t('Den Mail-Eingang gibt es nur in der Desktop-App'));
    },
    async removeMailInbox() {
      mailConfig = emptyMailConfig();
      mailStatus = emptyMailStatus();
      mailPassword = false;
      emit('mail-inbox-changed');
      return mailInfo();
    },
    onMailInboxChanged: (h) => subscribe('mail-inbox-changed', h),
    onMailTurnedOff: (h) => {
      const look = () => {
        const off = mailTurnedOff;
        mailTurnedOff = false;
        if (off) h();
      };
      const heard = ({ kind }: SyncNotice) => kind === 'mailTurnedOff' && look();
      noticeHandlers.add(heard);
      look();
      return () => void noticeHandlers.delete(heard);
    },
    async chooseExportDir() {
      calls.push('chooseExportDir');
      return 'Browser-Vorschau';
    },
    async exportAll(folder: string, files: ExportFile[], vcard?: string) {
      exports.push({ folder, files: clone(files), vcard });
      return t('Browser-Vorschau – nichts geschrieben ({folder}, {n} Markdown-Dateien)', { folder, n: files.length });
    },
    async saveDownload(name, text) {
      if (!name || /[/\\:*?"<>|]/.test(name)) throw new Error(`Ungültig: Dateiname "${name}"`);
      downloads.push({ name, text });
      return t('Browser-Vorschau – nichts geschrieben ({name})', { name });
    },
    async createPerson(data) {
      const d = normalizePerson(data);
      const now = clock();
      const id = `person-${String(++personSeq).padStart(4, '0')}`;
      const e: PersonEntry = { person: { ...clone(d), id, displayName: displayName(d), createdAt: now, updatedAt: now, deletedAt: null, agentCreated: false }, versions: [], stamps: new Map() };
      addVersion(e, now);
      people.set(id, e);
      return clone(e.person);
    },
    async getPerson(id) {
      const e = getPerson(id);
      return clone({ ...e.person, heads: markOf(e.stamps) });
    },
    async updatePerson(id, data, base) {
      let d = normalizePerson(data);
      const e = getPerson(id);
      const now = personData(e.person);
      const before = base && normalizePerson(base.before);
      if (e.person.deletedAt !== null) {
        // Ohne sein Wissen dorthin gelegt: Eine Bearbeitung holt sie zurück.
        const known = !base || knows(base.heads, e.stamps.get('deletedAt')?.at ?? 0);
        if (known) throw new Error(`Ungültig: Person ${id} liegt im Papierkorb`);
        if (exactKey(before) !== exactKey(d)) setPersonDeleted(e, null);
      }
      if (base) {
        const r = applyInput({ ...now }, e.stamps, { ...before }, { ...d }, base.heads);
        conflict('person', id, null, r.others);
        d = r.next as unknown as PersonData;
      }
      putPerson(e, d);
      return clone({ ...e.person, heads: markOf(e.stamps) });
    },
    async listPeople(query, company) {
      const terms = (query ?? '').split(/\s+/).filter(Boolean).map(fold);
      return clone(
        livePeople()
          .filter((p) => company === undefined || p.company === company.trim())
          .filter((p) => terms.every((t) => searchText(p).includes(t)))
          .sort(bySortKey),
      );
    },
    async companies() {
      const counts = new Map<string, number>();
      livePeople().forEach((p) => p.company && counts.set(p.company, (counts.get(p.company) ?? 0) + 1));
      return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
    },
    async departments(company) {
      const counts = new Map<string, number>();
      livePeople()
        .filter((p) => company === undefined || p.company === company.trim())
        .forEach((p) => p.department && counts.set(p.department, (counts.get(p.department) ?? 0) + 1));
      return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
    },
    async personHistory(id) {
      return clone(getPerson(id).versions);
    },
    async personDocuments(id) {
      getPerson(id);
      return [...docs.values()]
        .filter((e) => e.meta.deletedAt === null && extractBlocks(e.blocks).people.includes(id))
        .map(metaOf)
        .sort(byAnchorDesc);
    },
    async documentPeople(documentId) {
      const doc = get(documentId);
      return extractBlocks(doc.blocks)
        .people.map((pid) => people.get(pid))
        .filter((e): e is PersonEntry => !!e && e.person.deletedAt === null)
        .sort((a, b) => bySortKey(a.person, b.person))
        .map((e) => ({
          person: clone(e.person),
          then: clone(e.versions.filter((v) => v.validFrom <= doc.meta.anchorAt).pop()?.data ?? null),
        }));
    },
    async trashPerson(id) {
      const e = getPerson(id);
      setPersonDeleted(e, clock());
      emit('sync-changed');
      return clone(e.person);
    },
    async restorePerson(id) {
      const e = getPerson(id);
      setPersonDeleted(e, null);
      emit('sync-changed');
      return clone(e.person);
    },
    async listTrashedPeople() {
      return clone([...people.values()].map((e) => e.person).filter((p) => p.deletedAt !== null));
    },
    async purgePerson(id) {
      if (getPerson(id).person.deletedAt === null) throw new Error(`Ungültig: Person ${id} ist nicht im Papierkorb`);
      people.delete(id);
    },
    async importPeople(list) {
      const normalized = list.map(normalizePerson);
      const names = new Set<string>();
      const emails = new Set<string>();
      livePeople().forEach((p) => {
        const i = identity(p);
        if (i.name) names.add(i.name);
        i.emails.forEach((m) => emails.add(m));
      });
      const result: { created: Person[]; skipped: { name: string; reason: string }[] } = { created: [], skipped: [] };
      for (const d of normalized) {
        const i = identity(d);
        const mail = i.emails.find((m) => emails.has(m));
        const reason = i.name && names.has(i.name) ? t('gleicher Name schon vorhanden') : mail ? t('E-Mail {mail} schon vorhanden', { mail }) : null;
        if (reason) {
          result.skipped.push({ name: displayName(d), reason });
          continue;
        }
        if (i.name) names.add(i.name);
        i.emails.forEach((m) => emails.add(m));
        result.created.push(await api.createPerson(d));
      }
      return result;
    },
  };
  /** Für Tests: so tun, als wäre das systemweite Kürzel gedrückt worden. */
  const triggerQuickNote = (at: number) => quickNoteHandlers.forEach((h) => h(at));
  const triggerQuickTask = (at: number) => quickTaskHandlers.forEach((h) => h(at));
  const emit = (event: string, payload = '') => handlers.get(event)?.forEach((h) => h(payload));
  const recordAgentCall = (entry: Omit<AgentLogEntry, 'id'>) => {
    agentLog.unshift({ ...clone(entry), id: agentLog.length + 1 });
    emit('agent-activity');
  };
  const putCalendar: MemoryApiExtras['putCalendar'] = (name, events) => {
    const now = clock();
    const c: Calendar = { id: `cal-${calendars.length + 1}`, name, url: 'https://example.org/kalender.ics', createdAt: now, fetchedAt: now, error: '', warnings: [], events: events.length };
    calendars.push(c);
    calendarEventList.push(...events.map((e) => ({ ...clone(e), calendarId: c.id, calendarName: name })));
    emit('calendar-changed');
    return clone(c);
  };
  return Object.assign(api, {
    exports, downloads, triggerQuickNote, triggerQuickTask, emit, calls, pages, recordAgentCall, openDocuments, putCalendar, putSync, putMailOthers, turnMailOff, endPairing,
    testing: {
      foreignEdit,
      foreignTitle,
      foreignPerson,
      foreignPurge,
      decidedThere,
      attachmentAway: (hash: string) => void filesAway.add(hash),
      attachmentArrived: (hash: string) => {
        filesAway.delete(hash);
        attachmentHandlers.forEach((h) => h(hash));
      },
      conflicts,
      failNextSave: () => void (failNext = true),
    },
  });
}
