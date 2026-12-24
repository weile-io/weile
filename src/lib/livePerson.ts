// Die offene Person: speichert Eingaben und übernimmt feldweise, was von einem anderen Gerät kam (docs/ARCHITECTURE.md 6.21e).
import type { AdoptedOver, LabeledValue, LoadedPerson, Person, PersonBase, PersonData, PostalAddress, WeileApi } from '../api/types';
import { t } from '../i18n';
import { exactKey } from './blocks';
import { ADOPT_PAUSE_MS, forgetFailure, keepLost, reportFailure, trackSave, whenSaved, type UnsavedText } from './pendingSaves';
import { displayName, emptyPerson, formatBirthday, normalizePerson, parseBirthday, personData } from './people';

export const PERSON_SAVE_DELAY_MS = 500;

type Key = keyof PersonData;
const KEYS = Object.keys(emptyPerson()) as Key[];
const same = (a: unknown, b: unknown) => exactKey(a) === exactKey(b);
const pick = (d: PersonData, keys: Key[]) => Object.fromEntries(keys.map((k) => [k, d[k]])) as Partial<PersonData>;

export const personNotFound = (e: unknown) => /Nicht gefunden: Person|Not found: Person/.test(String(e));

/** Alle Angaben untereinander, zum Kopieren. */
function unsavedPerson(d: PersonData): UnsavedText {
  const lines = (v: unknown): string[] => (typeof v === 'string' ? (v.trim() ? [v] : []) : v && typeof v === 'object' ? [Object.values(v).flatMap(lines).join(' ')].filter(Boolean) : []);
  return { title: displayName(d), text: Object.values(d).flatMap((v) => (Array.isArray(v) ? v.flatMap(lines) : lines(v))).join('\n') };
}

// ---------------------------------------------------------------- Zeilen (E-Mail, Telefon, Adresse, Web)

type Row = LabeledValue | PostalAddress;
const rowIds = new WeakMap<Row, number>();
let lastRowId = 0;

/** Kennung einer Zeile. Sie bleibt, wenn andere dazukommen oder gehen: Sonst stünde der Cursor plötzlich in einer anderen Angabe. */
export function rowId(row: Row): number {
  if (!rowIds.has(row)) rowIds.set(row, ++lastRowId);
  return rowIds.get(row)!;
}

/** `next` ist dieselbe Zeile wie `old`, nur geändert. */
export function sameRow<T extends Row>(next: T, old: Row): T {
  rowIds.set(next, rowId(old));
  return next;
}

/** Zeilen ohne Wert speichert die Bibliothek nicht; es gibt sie nur hier. */
const isStored = (row: Row) => Object.entries(row).some(([k, v]) => k !== 'label' && v.trim());

/** Zeilen von dort, dahinter die hier angefangenen. */
function adoptRows(there: Row[], live: Row[]): Row[] {
  const left = live.filter(isStored);
  const byPlace = left.length === there.length ? [...left] : [];
  const take = (row: Row | undefined) => row && left.includes(row) && left.splice(left.indexOf(row), 1)[0];
  const old = there.map((row) => take(left.find((x) => same(x, row))));
  const rows = there.map((row, i) => {
    const was = old[i] ?? take(byPlace[i]);
    return was ? sameRow({ ...row }, was) : { ...row };
  });
  return [...rows, ...live.filter((row) => !isStored(row))];
}

// ---------------------------------------------------------------- Speichern und Übernehmen

export interface PersonState {
  person: Person;
  data: PersonData;
  /** Der Geburtstag, wie er getippt ist; `data` hat den letzten gültigen. */
  birthday: string;
}

interface Ui {
  /** Der einzige Weg, sie zu lesen. */
  load: () => Promise<LoadedPerson>;
  /** `adopted`: Man sieht jetzt etwas, das nicht hier eingegeben wurde; darin die Marke davor. */
  show: (state: PersonState, adopted: AdoptedOver | null) => void;
  /** Das Feld mit dem Fokus. */
  focused: () => string | null;
  /** Es gibt eine neue Fassung. */
  onVersion: () => void;
  /** Endgültig gelöscht; was hier noch ungespeichert stand, ist jetzt in `lostTexts`. */
  onPurged: () => void;
  /** `behind`: Sie ging nicht vom neuesten Stand aus; daraus kann ein Konflikt geworden sein. */
  onSaved: (person: Person, behind: boolean) => void;
  /** Ein Stand ist geladen, der nicht von hier kommt. */
  onLoaded: () => void;
  onError: (message: string) => void;
}

export type LivePerson = ReturnType<typeof livePerson>;

export function livePerson(api: WeileApi, id: string, ui: Ui) {
  let state: PersonState | null = null;
  // Je Feld der Inhalt, der nicht als Eingabe zählt, und das Paar, zu dem er gehört. Meist ist es für alle dasselbe; ein
  // Feld, dessen fremder Wert noch auf die Tipp-Pause wartet, behält das alte. Tippt man dort weiter, bleibt der fremde wählbar.
  let shown = emptyPerson();
  let pairs = {} as Record<Key, PersonBase>;
  let newest: PersonBase | null = null;

  let saving: Promise<void> | null = null;
  let again = false;
  /** Was die laufende Speicherung schickt. */
  let sending: { keys: Key[]; input: PersonData } | null = null;
  // Zählt Speicherungen: Was davor geladen wurde, ist danach überholt.
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pause: ReturnType<typeof setTimeout> | undefined;
  let typedAt = -Infinity;
  let composing = false;
  /** Es kam etwas an, das noch nicht geladen ist. */
  let stale = false;
  let looking = false;
  let gone = false;
  /** Nichts mehr speichern: Die Person ist weg. */
  let closed = false;

  const edited = () => (state ? KEYS.filter((k) => !same(state!.data[k], shown[k])) : []);
  const halfBirthday = () => state !== null && parseBirthday(state.birthday) === null;
  const unsaved = (): UnsavedText | null =>
    state && !closed && edited().length ? unsavedPerson(halfBirthday() ? { ...state.data, birthday: state.birthday } : state.data) : null;

  /** Ein halb getippter Geburtstag, wenn sonst alles gespeichert ist: `unsaved` nennt ihn sonst mit. */
  const draft = (): UnsavedText | null =>
    state && !closed && halfBirthday() && !edited().length ? { title: displayName(state.data), text: `${t('Geburtstag')}: ${state.birthday}` } : null;

  const set = (next: Partial<PersonState>, adopted: AdoptedOver | null = null) => {
    state = { ...state!, ...next };
    ui.show(state, adopted);
  };

  /** Zeigt, was wartet. Das Feld mit dem Fokus erst nach der Tipp-Pause und nie, während eine Eingabemethode läuft. */
  const adopt = () => {
    clearTimeout(pause);
    if (!state || !newest || gone || closed) return;
    const { base, data, open } = { base: newest, data: state.data, open: edited() };
    // Ein halb getippter Geburtstag steht nur im Feld, nicht in `data`.
    const waiting = KEYS.filter((k) => pairs[k] !== base && !open.includes(k) && !(k === 'birthday' && halfBirthday()));
    const rest = ADOPT_PAUSE_MS - (performance.now() - typedAt);
    const busy = composing || rest > 0 ? ui.focused() : null;
    const ready = waiting.filter((k) => k !== busy);
    if (ready.length < waiting.length) pause = setTimeout(adopt, composing ? ADOPT_PAUSE_MS : rest);
    if (!ready.length) return;
    const values = pick(base.before, ready) as Record<string, unknown>;
    const over = { meta: pairs[ready[0]].heads, blocks: {} };
    for (const k of ready) {
      if (Array.isArray(values[k])) values[k] = adoptRows(values[k] as Row[], data[k] as Row[]);
      pairs[k] = base;
    }
    shown = { ...shown, ...values };
    set({ data: { ...data, ...values }, ...('birthday' in values && { birthday: formatBirthday(base.before.birthday) }) }, over);
  };

  /**
   * Ein Stand der Bibliothek. `sure`: Felder, deren Wert darin von hier stammt. `false`: Dort liegt sie im Papierkorb, hier
   * steht noch eine Eingabe. Die holt sie zurück, aber nur mit einer Marke, die den Papierkorb nicht kennt.
   */
  const take = (p: LoadedPerson, sure: Key[] = []): boolean => {
    if (p.deletedAt !== null && edited().length) return false;
    const base = { before: personData(p), heads: p.heads };
    for (const k of KEYS) if (sure.includes(k) || same(base.before[k], pairs[k].before[k])) pairs[k] = base;
    newest = base;
    const was = state!.person;
    set({ person: p });
    if (was.deletedAt !== p.deletedAt || !same(personData(was), base.before)) ui.onVersion();
    adopt();
    return true;
  };

  /** Was zusammen zu speichern ist: Felder, die vom selben Stand ausgingen. */
  const request = (open: Key[]) => {
    const { data } = state!;
    const keys = open.filter((k) => pairs[k] === pairs[open[0]]);
    const base = pairs[keys[0]];
    return { base, keys, input: data, data: { ...base.before, ...pick(data, keys) } };
  };

  const saveOpen = async () => {
    for (let open = edited(); open.length && !closed; ) {
      const { base, keys, input, data } = request(open);
      sending = { keys, input };
      turn++;
      const p = await api.updatePerson(id, data, base);
      shown = { ...shown, ...pick(input, keys) };
      // Für die Bibliothek unverändert (ein Leerzeichen, eine leere Zeile): Dann kann ein anderer Wert von dort kommen.
      const [sent, now] = [normalizePerson(input), personData(p)];
      const sure = keys.filter((k) => !same(sent[k], base.before[k]) || same(now[k], sent[k]));
      ui.onSaved(p, base !== newest);
      if (!take(p, sure)) stale = true;
      open = open.filter((k) => !keys.includes(k));
    }
  };

  const purged = () => {
    if (closed) return;
    const text = unsaved() ?? (halfBirthday() ? unsavedPerson({ ...state!.data, birthday: state!.birthday }) : null);
    closed = true;
    if (text) keepLost(text, id);
    ui.onPurged();
  };

  /** Eine Speicherung nach der anderen: Erst die Antwort sagt der nächsten, wovon sie ausgeht. */
  const flush = (): Promise<void> => {
    clearTimeout(timer);
    if (closed) return Promise.resolve();
    if (saving) {
      again = true;
      return saving;
    }
    if (!edited().length) {
      if (stale) void look();
      // Zurückgenommen: Was dazu wartet, darf jetzt erscheinen; erst danach steht fest, welches Feld den Fokus bekommt.
      clearTimeout(pause);
      pause = setTimeout(adopt);
      return Promise.resolve();
    }
    const run = async () => {
      do {
        again = false;
        try {
          await saveOpen();
          forgetFailure(`person:${id}`);
        } catch (e) {
          // Eingabe und Paare bleiben, bis es gelingt.
          if (personNotFound(e) && !gone) purged();
          else if (!closed) reportFailure(`person:${id}`, () => ui.onError(t('Person nicht gespeichert: {e}', { e: String(e) })));
        }
      } while (again);
      saving = sending = null;
      // Ist die Seite schon zu, steht es nur noch hier.
      const text = gone && unsaved();
      if (text) keepLost(text, id);
      adopt();
    };
    saving = run();
    return trackSave(saving, id);
  };

  /** Lädt, was von dort kam. Scheitert es, bringt es die Antwort der nächsten Speicherung oder ein neuer Versuch beim nächsten Fokus. */
  const look = async () => {
    stale = true;
    if (looking || !state) return;
    looking = true;
    try {
      while (stale && !gone && !closed) {
        await saving;
        stale = false;
        const seen = turn;
        const p = await ui.load();
        if (gone || closed) break;
        ui.onLoaded();
        if (turn !== seen) stale = true;
        else if (!take(p)) {
          stale = true;
          break;
        }
      }
    } catch (e) {
      if (personNotFound(e) && !gone) purged();
      else stale = true;
    } finally {
      looking = false;
    }
  };

  const typed = () => {
    typedAt = performance.now();
  };

  return {
    /** Lädt sie, auch mit dem, was die eben verlassene Seite derselben Person noch schreibt. */
    load: async () => {
      await whenSaved(id);
      return ui.load();
    },
    /** Zeigt den geladenen Stand. */
    begin: (p: LoadedPerson) => {
      newest = { before: personData(p), heads: p.heads };
      shown = newest.before;
      pairs = Object.fromEntries(KEYS.map((k) => [k, newest])) as typeof pairs;
      state = { person: p, data: shown, birthday: formatBirthday(p.birthday) };
      ui.show(state, null);
      if (stale) void look();
    },
    enter: () => {
      gone = false;
    },
    leave: () => {
      gone = true;
      clearTimeout(pause);
      void flush();
    },
    change: (next: Partial<PersonData>) => {
      typed();
      forgetFailure(`person:${id}`);
      set({ data: { ...state!.data, ...next } });
      clearTimeout(timer);
      timer = setTimeout(() => void flush(), PERSON_SAVE_DELAY_MS);
    },
    typeBirthday: (birthday: string) => {
      typed();
      set({ birthday });
    },
    /** Für den Geburtstag ist eine Fassung gewählt: Ein halb getippter weicht. */
    dropHalfBirthday: () => {
      if (!state || !halfBirthday()) return;
      set({ birthday: formatBirthday(state.data.birthday) });
      adopt();
    },
    compose: (on: boolean) => {
      composing = on;
      typed();
      if (!on) adopt();
    },
    adopt,
    flush,
    unsaved,
    draft,
    look: () => void look(),
    /** Holt nach, was beim Laden scheiterte. */
    catchUp: () => {
      if (stale) void look();
    },
    /** Neuer Stand nach „Wiederherstellen“. */
    refresh: async () => {
      const p = await ui.load();
      ui.onSaved(p, true);
      take(p);
    },
    /** Hier in den Papierkorb gelegt: Was sich nicht speichern ließ, holt sie nicht wieder heraus, bleibt aber aufgehoben. */
    trashed: () => {
      const text = unsaved();
      closed = true;
      if (text) keepLost(text, id);
    },
    /** Das Fenster geht zu: Auf eine laufende Speicherung zu warten, käme zu spät. Schlimmstenfalls bleibt eine Fassung wählbar. */
    unload: () => {
      if (closed || !state) return;
      const { data: now } = state;
      const underWay = (k: Key) => !!sending?.keys.includes(k) && same(now[k], sending.input[k]);
      for (let open = edited().filter((k) => !underWay(k)); open.length; ) {
        const { base, keys, data } = request(open);
        api.updatePerson(id, data, base).catch(() => {});
        open = open.filter((k) => !keys.includes(k));
      }
    },
  };
}
