import { t } from '../i18n';
import { applyTaskEdit, extractBlocks, findTasks, normalizeTag, TASK_TYPE, taskEditApplied } from '../lib/blocks';
import { displayName, fold, normalizePerson, searchText, sortKey } from '../lib/people';
import {
  HIT_END,
  HIT_START,
  PROJECT_LINKS,
  type AgentLogEntry,
  type BlockJson,
  type TaskEdit,
  type Attachment,
  type Calendar,
  type CalendarEvent,
  type MailConfig,
  type MailInboxInfo,
  type MailStatus,
  type BlockVersion,
  type WeileApi,
  type DocumentData,
  type DocumentMeta,
  type ExportFile,
  type Person,
  type PersonData,
  type PersonVersion,
  type ProjectLink,
  type LangChoice,
  type SaveResult,
  type SyncPairingEnd,
  type SyncStatus,
  type Task,
} from './types';

interface PersonEntry {
  person: Person;
  /** Ein Stand pro Änderung (ohne Zusammenfassen). */
  versions: PersonVersion[];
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
}

/** Hat ein Block Inhalt (Text/Inline-Elemente, Tabelle) oder einen Anhang – wie `never_had_content` in Rust. */
const hasContent = (blocks: BlockJson[]): boolean =>
  blocks.some(
    (b) =>
      (Array.isArray(b.content) ? b.content.length > 0 : b.content != null) ||
      (typeof b.props?.url === 'string' && b.props.url.startsWith('attachment:')) ||
      hasContent(b.children ?? []),
  );

const clone = <T,>(v: T): T => structuredClone(v);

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

function structureOf(blocks: BlockJson[]): string {
  const s = (bs: BlockJson[]): unknown => bs.map((b) => [b.id, s(b.children ?? [])]);
  return JSON.stringify(s(blocks));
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
  emit: (event: 'background-ask' | 'window-hidden' | 'quit-requested' | 'open-tasks' | 'documents-changed' | 'calendar-changed' | 'mail-inbox-changed' | 'sync-changed' | 'sync-pairing' | 'sync-join-progress' | 'library-replaced') => void;
  /** Aufrufe von requestQuit/quitApp/answerClose, in Reihenfolge. */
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
  /** Eine Kopplung von einem anderen Gerät ist vorbei: Zustand ohne Code, dazu der Ausgang. */
  endPairing: (end: SyncPairingEnd) => void;
}

export function createMemoryApi(clock: () => number = Date.now): WeileApi & MemoryApiExtras {
  const docs = new Map<string, Entry>();
  const people = new Map<string, PersonEntry>();
  const settings = new Map<string, unknown>();
  const exports: { folder: string; files: ExportFile[]; vcard?: string }[] = [];
  const downloads: { name: string; text: string }[] = [];
  const quickNoteHandlers = new Set<(at: number) => void>();
  const quickTaskHandlers = new Set<(at: number) => void>();
  const appendHandlers = new Set<(e: { id: string; blocks: BlockJson[] }) => void>();
  const taskEditHandlers = new Set<(e: { id: string; blockId: string; edit: TaskEdit }) => void>();
  // Wie open_docs.rs, nur mit einem Fenster: Änderungen von außen an offenen Dokumenten, die eine
  // Speicherung nachträgt, bis sie sie enthält.
  type PendingOp = { kind: 'append'; blocks: BlockJson[] } | { kind: 'task'; blockId: string; edit: TaskEdit };
  const pendingOps = new Map<string, PendingOp[]>();
  const addPending = (id: string, op: PendingOp) => {
    const list = (pendingOps.get(id) ?? []).filter(
      (p) => !(op.kind === 'task' && p.kind === 'task' && p.blockId === op.blockId && p.edit.kind === op.edit.kind),
    );
    pendingOps.set(id, [...list, op]);
  };
  /** Trägt ausstehende Änderungen in `blocks` nach; erledigte fallen weg. */
  const mergePending = (id: string, input: BlockJson[]): BlockJson[] => {
    const list = pendingOps.get(id);
    if (!list) return input;
    let blocks = clone(input);
    const left = list.filter((op) => {
      if (op.kind === 'append') {
        const have = flatIds(blocks);
        const missing = op.blocks.filter((b) => !have.has(b.id));
        blocks = [...blocks, ...clone(missing)];
        return missing.length > 0;
      }
      let keep = false;
      const visit = (bs: BlockJson[]): BlockJson[] =>
        bs.map((b) => {
          if (b.id === op.blockId) {
            if (taskEditApplied(b, op.edit)) return b;
            keep = true;
            return { ...b, ...applyTaskEdit(b, op.edit) };
          }
          return { ...b, children: visit(b.children ?? []) };
        });
      blocks = visit(blocks);
      return keep;
    });
    if (left.length) pendingOps.set(id, left);
    else pendingOps.delete(id);
    return blocks;
  };
  /** Aufgaben-Änderung von außen speichern; ist das Dokument offen, dem Editor melden. */
  const editTask = async (documentId: string, blockId: string, edit: TaskEdit) => {
    const e = get(documentId);
    let found = false;
    const visit = (bs: BlockJson[]): BlockJson[] =>
      bs.map((b) => {
        if (b.id === blockId && b.type === TASK_TYPE) {
          found = true;
          return { ...b, ...applyTaskEdit(b, edit) };
        }
        return { ...b, children: visit(b.children ?? []) };
      });
    const next = visit(e.blocks);
    if (!found) throw new Error(`Nicht gefunden: Aufgabe ${blockId} in Dokument ${documentId}`);
    const res = await api.saveDocument(documentId, next);
    if (openDocuments.has(documentId)) {
      addPending(documentId, { kind: 'task', blockId, edit });
      taskEditHandlers.forEach((h) => h({ id: documentId, blockId, edit }));
    }
    return res;
  };
  const handlers = new Map<string, Set<() => void>>();
  const calls: string[] = [];
  const agentLog: AgentLogEntry[] = [];
  const openDocuments = new Map<string, number>();
  const calendars: Calendar[] = [];
  const calendarEventList: Omit<CalendarEvent, 'noteId'>[] = [];
  const eventNotes = new Map<string, string>();
  const eventKey = (c: string, uid: string, instance: number) => `${c}|${uid}|${instance}`;
  // Mail-Eingang: Die Vorschau kann keinen Server erreichen; Einstellungen werden nur gemerkt.
  const emptyMailConfig = (): MailConfig => ({ enabled: false, host: '', port: 993, username: '', allowedSenders: [] });
  const emptyMailStatus = (): MailStatus => ({ checkedAt: null, error: '', lastImported: 0, lastRejected: [] });
  let mailConfig = emptyMailConfig();
  let mailStatus = emptyMailStatus();
  let mailPassword = false;
  const mailInfo = (): MailInboxInfo =>
    clone({
      config: mailConfig,
      status: mailStatus,
      hasPassword: mailPassword,
      keyringError: null,
      importedTotal: 0,
      importedFolder: 'Weile-Imported',
      rejectedFolder: 'Weile-Rejected',
    });
  let languageChoice: LangChoice = 'system';
  // Abgleich: Die Vorschau erreicht kein anderes Gerät; die Befehle ändern nur den vorgegebenen Zustand.
  let sync: SyncStatus | null = null;
  const putSync = (status: SyncStatus | null) => {
    sync = clone(status);
    emit('sync-changed');
  };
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
    return clone(sync);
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
  const fakeHash = async (bytes: ArrayBuffer) => {
    if (globalThis.crypto?.subtle) {
      const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
      return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
    }
    let h = 2166136261;
    for (const b of new Uint8Array(bytes)) h = Math.imul(h ^ b, 16777619);
    return (h >>> 0).toString(16).padStart(8, '0').repeat(8);
  };
  const subscribe = (event: string, h: () => void) => {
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
      };
      docs.set(id, e);
      return metaOf(e);
    },
    async appendBlocks(id, blocks) {
      if (get(id).meta.deletedAt !== null) throw new Error(`Ungültig: Dokument ${id} liegt im Papierkorb`);
      const res = await api.saveDocument(id, [...get(id).blocks, ...clone(blocks)]);
      if (openDocuments.has(id)) {
        addPending(id, { kind: 'append', blocks: clone(blocks) });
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
    async getDocument(id) {
      const e = get(id);
      return { ...metaOf(e), blocks: clone(e.blocks) } satisfies DocumentData;
    },
    async saveDocument(id, input) {
      const blocks = mergePending(id, input);
      const e = get(id);
      if (e.meta.deletedAt !== null) throw new Error(`Ungültig: Dokument ${id} liegt im Papierkorb`);
      const before = flatIds(e.blocks);
      const after = flatIds(blocks);
      const res: SaveResult = { created: [], updated: [], deleted: [], structureChanged: structureOf(e.blocks) !== structureOf(blocks) };
      after.forEach((v, k) => {
        if (!before.has(k)) res.created.push(k);
        else if (before.get(k) !== v) res.updated.push(k);
      });
      before.forEach((_, k) => !after.has(k) && res.deleted.push(k));
      if (res.created.length || res.updated.length || res.deleted.length || res.structureChanged) {
        const now = clock();
        e.blocks = clone(blocks);
        e.meta.updatedAt = now;
        const done = new Set(findTasks(blocks).filter((t) => t.checked).map((t) => t.blockId));
        [...e.checkedAt.keys()].forEach((k) => !done.has(k) && e.checkedAt.delete(k));
        done.forEach((k) => !e.checkedAt.has(k) && e.checkedAt.set(k, now));
        e.versions.push({ at: now, blocks: clone(blocks) });
      }
      return res;
    },
    async setTitle(id, title) {
      const e = get(id);
      e.meta.title = title;
      e.everTitled ||= title.trim() !== '';
      e.meta.updatedAt = clock();
      return metaOf(e);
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
    async setKind(id, kind) {
      const e = get(id);
      if (e.meta.deletedAt !== null) throw new Error(`Ungültig: Dokument ${id} liegt im Papierkorb`);
      if (e.meta.kind !== kind) Object.assign(e.meta, { kind, updatedAt: clock() });
      return metaOf(e);
    },
    async listTopics() {
      const notes = live().filter((m) => m.kind === 'note');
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
        .filter((m) => m.kind === 'note')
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
      return api.saveDocument(id, await api.documentAt(id, at));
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
      return api.saveDocument(id, blocks);
    },
    async near(id, windowMs) {
      const me = metaOf(get(id));
      if (me.kind === 'topic') return [];
      return live()
        .filter((m) => m.id !== id && m.kind === 'note' && Math.abs(m.anchorAt - me.anchorAt) <= windowMs)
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
    // Wie `Store::search`: Jedes Wort trifft als Wortanfang, alle Wörter in derselben Zeile des
    // Suchindex (Titel oder ein einzelner Block ohne seine Kinder); `#tag` filtert nach Tags.
    async search(query) {
      const words = query.split(/\s+/).filter(Boolean);
      const tags = words.filter((w) => w.startsWith('#')).map(normalizeTag).filter(Boolean);
      const terms = words.filter((w) => !w.startsWith('#')).map(tokens);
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
          const hit = units(e).find((u) => {
            const ts = tokens(u);
            return terms.every((term) => matchesTerm(ts, term));
          });
          return hit === undefined ? [] : [{ ...m, excerpt: markFirst(hit, terms) }];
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
    async trash(id) {
      const e = get(id);
      e.meta.deletedAt = clock();
      return metaOf(e);
    },
    async restore(id) {
      const e = get(id);
      e.meta.deletedAt = null;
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
    async showInMain() {},
    onOpenInMain: () => () => {},
    async setWindowTitle() {},
    async notifyDocumentsChanged() {
      emit('documents-changed');
    },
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
      return (settings.has(key) ? clone(settings.get(key)) : null) as T | null;
    },
    async setSetting(key, value) {
      settings.set(key, clone(value));
    },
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
    async quitApp() {
      calls.push('quitApp');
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
    onQuitRequested: (h) => subscribe('quit-requested', h),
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
      const e = hash ? attachments.get(hash) : undefined;
      if (!e) return url;
      if (!e.objectUrl) e.objectUrl = typeof URL.createObjectURL === 'function' ? URL.createObjectURL(e.file) : `blob:vorschau/${hash}`;
      return e.objectUrl;
    },
    async openAttachment(hash: string) {
      const e = attachments.get(hash);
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
      return clone(sync);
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
    onDocumentsChanged: (h) => subscribe('documents-changed', () => h('')),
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
            const note = eventNotes.get(eventKey(e.calendarId, e.uid, e.instance));
            const live = note !== undefined && docs.get(note)?.meta.deletedAt === null;
            return { ...e, noteId: live ? note! : null };
          }),
      );
    },
    async linkEventNote(calendarId, uid, instance, documentId) {
      if (!docs.has(documentId)) throw new Error(`Nicht gefunden: Dokument ${documentId}`);
      eventNotes.set(eventKey(calendarId, uid, instance), documentId);
      emit('calendar-changed');
    },
    onCalendarChanged: (h) => subscribe('calendar-changed', h),
    async mailInboxInfo() {
      return mailInfo();
    },
    async saveMailInbox(config, password) {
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
      mailConfig = next;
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
      const e: PersonEntry = { person: { ...clone(d), id, displayName: displayName(d), createdAt: now, updatedAt: now, deletedAt: null, agentCreated: false }, versions: [] };
      addVersion(e, now);
      people.set(id, e);
      return clone(e.person);
    },
    async getPerson(id) {
      return clone(getPerson(id).person);
    },
    async updatePerson(id, data) {
      const d = normalizePerson(data);
      const e = getPerson(id);
      if (e.person.deletedAt !== null) throw new Error(`Ungültig: Person ${id} liegt im Papierkorb`);
      if (JSON.stringify(e.versions[e.versions.length - 1].data) !== JSON.stringify(d)) writePerson(e, d, clock());
      return clone(e.person);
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
      e.person.deletedAt = clock();
      addVersion(e, clock());
      return clone(e.person);
    },
    async restorePerson(id) {
      const e = getPerson(id);
      e.person.deletedAt = null;
      addVersion(e, clock());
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
  const emit = (event: string) => handlers.get(event)?.forEach((h) => h());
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
  return Object.assign(api, { exports, downloads, triggerQuickNote, triggerQuickTask, emit, calls, recordAgentCall, openDocuments, putCalendar, putSync, endPairing });
}
