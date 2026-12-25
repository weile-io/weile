// Konflikte und Löschfragen der In-Memory-API, so streng wie `weile_core::sync::review`: Jede Ansicht trägt einen
// Fingerabdruck (`seen`), und beantwortet wird nur, was noch genauso da steht.
import { t } from '../i18n';
import { exactKey } from '../lib/blocks';
import { fieldText } from '../lib/people';
import { blockOf, changedFields, fitsAs, type Fields, type Other } from './memoryMarks';
import type { ConflictSide, ConflictView, PurgeQuestionView, SyncConflict, SyncObject } from './types';

/** Fehler mit Art, wie `ApiError` in tauri.ts. */
export const failure = (kind: string, message: string) => Object.assign(new Error(message), { kind, stillPaired: null, peer: null });
const settled = () => failure('settled', t('Das ist schon entschieden.'));
const changed = () => failure('settled', t('Hier hat sich inzwischen etwas geändert. Bitte noch einmal ansehen.'));

type Kind = 'block' | 'document' | 'person';

interface Variant {
  uid: string;
  device: string | null;
  at: number;
  /** Nur die strittigen Felder; `null`: gelöscht. */
  values: Fields | null;
  /** Der Block, wie er in dieser Fassung stand. */
  whole: Fields | null;
}

interface Open {
  kind: Kind;
  id: string;
  target: string;
  others: Variant[];
}

export interface PurgeThere {
  /** Name des Geräts, das endgültig gelöscht hat; `null`: dieses. */
  device?: string | null;
  /** Was das Gerät noch vom Titel weiß. Ohne Angabe: Wer selbst eine Notiz gelöscht hat, nichts mehr. */
  title?: string;
  /** Wer es bearbeitet hatte; `null`: dieses Gerät. */
  editedBy?: (string | null)[];
  presentHere?: boolean;
}

interface Question {
  target: SyncObject;
  uid: string;
  deletedBy: string | null;
  editedBy: (string | null)[];
  presentHere: boolean;
  title?: string;
  at: number;
}

interface Library {
  now: () => number;
  /** `null`: gibt es nicht (mehr). `state` ändert sich mit jeder Änderung. */
  object: (o: SyncObject) => { title: string; state: string; at: number; trashed: boolean } | null;
  /** Felder eines Blocks, `{ title }` oder die Angaben der Person; `null`: Den Block gibt es nicht. */
  fields: (kind: Kind, id: string, target: string) => Fields | null;
  /** IDs der Blöcke von oben nach unten. */
  order: (id: string) => string[];
  /** Wer zuletzt daran schrieb, gleich welches Feld (`null`: dieses Gerät). */
  writer: (kind: Kind, id: string, target: string) => string | null;
}

const deviceId = (name: string | null) => (name === null ? 'dev-here' : `dev-${name}`);

export function memoryReview(library: Library) {
  let open: Open[] = [];
  let questions: Question[] = [];
  let seq = 0;

  const record = (kind: Kind, id: string, block: string | null, others: Other[]) => {
    const add = (target: string, device: string | null, values: Fields | null) => {
      let entry = open.find((o) => o.kind === kind && o.id === id && o.target === target);
      if (!entry) open.push((entry = { kind, id, target, others: [] }));
      entry.others.push({ uid: `v${++seq}`, device, at: library.now(), values: structuredClone(values), whole: kind === 'block' ? library.fields(kind, id, target) : null });
    };
    if (block === null) return others.forEach((o) => add(o.field, o.device, { [o.field]: o.value }));
    // Je Gerät eine Fassung, auch wenn mehrere Felder strittig sind.
    for (const device of new Set(others.map((o) => o.device))) {
      const own = others.filter((o) => o.device === device);
      add(block, device, own.some((o) => o.field === 'deleted') ? null : Object.fromEntries(own.map((o) => [o.field, o.value])));
    }
  };

  const objectOf = (o: Open) => library.object({ kind: o.kind === 'person' ? 'person' : 'document', id: o.id });

  /** Was die Wahl von `v` ergäbe: das Gezeigte mit ihren strittigen Feldern; passt das nicht zusammen, sie ganz. */
  const resultOf = (v: Variant, now: Fields): Fields => {
    const result = { ...now, ...v.values };
    return !v.whole || fitsAs(result, now, v.whole) ? result : v.whole;
  };

  /** `null`: nichts mehr zu entscheiden. */
  const view = (o: Open): ConflictView | null => {
    const object = objectOf(o);
    const now = object && library.fields(o.kind, o.id, o.target);
    if (!object || !now) return null;
    const deletions = o.others.filter((v) => v.values === null);
    const side = (uid: string, device: string | null, at: number, fields: Fields | null): ConflictSide => ({
      uid,
      device,
      at,
      current: uid === 'v0',
      block: o.kind === 'block' && fields ? structuredClone(blockOf(o.target, fields)) : null,
      text: o.kind === 'block' ? null : fieldText(fields?.[o.target]),
    });
    const results: Fields[] = [now];
    const sides = [side('v0', library.writer(o.kind, o.id, o.target), object.at, now)];
    if (deletions.length) sides.push(side(deletions[0].uid, deletions[0].device, deletions[0].at, null));
    const more: ConflictSide[] = [];
    for (const v of o.others) {
      if (v.values === null) continue;
      const result = resultOf(v, now);
      if (results.some((r) => !changedFields(r, result).length)) continue;
      results.push(result);
      (deletions.length ? more : sides).push(side(v.uid, v.device, v.at, result));
    }
    if (sides.length < 2) return null;
    const fields = deletions.length ? [] : [...new Set(results.slice(1).flatMap((r) => changedFields(now, r)))].sort();
    const conflict: SyncConflict = {
      objectKind: o.kind,
      objectId: o.id,
      target: o.target,
      kind: deletions.length ? 'deleted' : 'edit',
      winnerUid: 'v0',
      otherUids: sides.slice(1).map((s) => s.uid),
    };
    return {
      conflict,
      title: object.title,
      sides,
      more,
      fields,
      // Neben einer Löschung stehen auch Fassungen, die gerade nicht zur Wahl stehen.
      seen: exactKey([conflict, results, o.others.map((v) => [v.uid, v.values])]),
    };
  };

  /** Im Papierkorb steht nichts zur Wahl. */
  const conflicts = (id?: string) =>
    open
      .filter((o) => (id === undefined || o.id === id) && !objectOf(o)?.trashed)
      .flatMap((o) => view(o) ?? [])
      .map((v) => {
        const { objectKind, objectId, target } = v.conflict;
        // Je Notiz erst der Titel, dann die Blöcke von oben nach unten; danach die Personen.
        const place = objectKind === 'block' ? 1 + library.order(objectId).indexOf(target) : 0;
        return { v, key: `${objectKind === 'person' ? 1 : 0}\n${objectId}\n${String(place).padStart(9, '0')}\n${target}` };
      })
      .sort((a, b) => (a.key < b.key ? -1 : 1))
      .map(({ v }) => v);

  /**
   * Prüft die Wahl. Ergebnis: Felder, die jetzt gelten sollen, `null`: löschen; bei `v0` bleibt alles. `kept`: Der
   * Block wird unverändert neu geschrieben.
   */
  const choose = (c: SyncConflict, seen: string, uid: string): { values: Fields | null; kept: boolean } => {
    const o = open.find((x) => x.kind === c.objectKind && x.id === c.objectId && x.target === c.target);
    const now = o && view(o);
    if (!o || !now) throw settled();
    if (now.seen !== seen || objectOf(o)?.trashed) throw changed();
    if (!now.sides.some((s) => s.uid === uid)) throw failure('other', `Ungültig: Fassung ${uid} gehört nicht zu diesem Konflikt`);
    const kept = uid === 'v0' && now.conflict.kind === 'deleted';
    const picked = o.others.find((v) => v.uid === uid);
    const rewrite = (v: Variant) => Object.assign(v, { device: null, at: library.now() });
    // „Behalten“ löst nur die Löschung ab und schreibt jede lebende Fassung von hier aus neu.
    const left = kept ? o.others.filter((v) => v.values !== null) : [];
    if (left.length) o.others = left.map(rewrite);
    else open = open.filter((x) => x !== o);
    // Eine Person hat je Gerät eine Fassung mit allen Feldern: Neu geschrieben wird, wo noch ein anderer Wert stand.
    if (o.kind === 'person') {
      const current = library.fields(o.kind, o.id, o.target)!;
      const valueOf = (v: Variant | undefined) => ({ ...current, ...v?.values })[o.target];
      const [value, there] = [valueOf(picked), new Map(o.others.map((v) => [v.device, valueOf(v)]))];
      const same = (device: string | null) => exactKey(there.has(device) ? there.get(device) : current[o.target]) === exactKey(value);
      for (const x of open) if (x.kind === o.kind && x.id === o.id) x.others.filter((v) => !same(v.device)).forEach(rewrite);
    }
    if (!picked) return { values: {}, kept };
    const current = library.fields(o.kind, o.id, o.target)!;
    const values = picked.values && resultOf(picked, current);
    // Was es darin nicht gibt, gibt es danach nicht mehr.
    const missing = Object.keys(current).map((k) => [k, undefined]);
    return { values: values && (o.kind === 'block' ? { ...Object.fromEntries(missing), ...values } : picked.values), kept };
  };

  const questionSeen = (q: Question) => JSON.stringify([q.uid, library.object(q.target)?.state]);
  const asked = () => questions.filter((q) => library.object(q.target));
  const questionViews = (): PurgeQuestionView[] =>
    asked().map((q) => ({
      question: {
        target: q.target,
        title: q.title ?? (q.deletedBy === null && q.target.kind === 'document' ? '' : library.object(q.target)!.title),
        deletionUid: q.uid,
        deletedBy: deviceId(q.deletedBy),
        editedBy: q.editedBy.map(deviceId).sort(),
        presentHere: q.presentHere,
      },
      deletedBy: q.deletedBy,
      editedBy: [...new Set(q.editedBy)].sort((a, b) => (a === null ? -1 : b === null ? 1 : a < b ? -1 : 1)),
      deletedAt: q.at,
      seen: questionSeen(q),
    }));

  const answer = (target: SyncObject, uid: string, seen: string, keep: boolean) => {
    const q = asked().find((x) => x.uid === uid && x.target.kind === target.kind && x.target.id === target.id);
    if (!q) throw settled();
    if (!keep && questionSeen(q) !== seen) throw changed();
    questions = questions.filter((x) => x !== q);
  };

  return {
    record,
    conflicts,
    choose,
    questions: questionViews,
    answer,
    ask: (target: SyncObject, { device = t('einem anderen Gerät'), editedBy = [null], presentHere = true, title }: PurgeThere) => {
      questions = questions.filter((q) => q.target.id !== target.id);
      questions.push({ target, uid: `del-${++seq}`, deletedBy: device, editedBy, presentHere, title, at: library.now() });
      return device;
    },
    /** Auf einem anderen Gerät beantwortet. */
    forget: (id: string) => {
      open = open.filter((o) => o.id !== id);
      questions = questions.filter((q) => q.target.id !== id);
    },
    /** Nach einer Änderung: Wo inzwischen überall dasselbe steht oder der Block weg ist, bleibt nichts zu entscheiden. */
    prune: () => {
      open = open.filter(view);
    },
  };
}
