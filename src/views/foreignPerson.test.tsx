// Die offene Person, wenn ein anderes Gerät sie ändert oder das Speichern dauert und scheitert.
import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { PersonBase, PersonData } from '../api/types';
import { personStore } from '../editor/docLinkStore';
import { anythingOpen, clearLost, flushAll, saveState, unsavedTexts } from '../lib/pendingSaves';
import { completePerson } from '../lib/people';
import { pass, type MemoryApi } from '../test/editor';
import { field, focus, foreignPerson, openPerson, type } from '../test/person';

let api: MemoryApi;
let id: string;
/** Dieselbe Bibliothek, von dort benutzt: an `saves` vorbei. */
let outside: MemoryApi;
/** Angehaltene Speicherungen (`saves`). */
const held: (() => void)[] = [];
beforeEach(async () => {
  vi.useFakeTimers();
  api = createMemoryApi();
  outside = { ...api };
  id = (await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger', company: 'ACME', phones: [{ label: 'Mobil', value: '1' }] }))).id;
});
afterEach(async () => {
  cleanup();
  // Auch, was noch angehalten ist: Sonst wartete die nächste Seite mit derselben ID darauf.
  for (let i = 0; i < 4; i++) {
    held.splice(0).forEach((go) => go());
    await pass(2000);
  }
  clearLost();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const hint = () => document.querySelector('.wl-doc__foreign')?.textContent ?? '';
const stored = () => api.getPerson(id);
const there = (change: Partial<PersonData>, event = true) => foreignPerson(outside, id, change, event);
const phone = (value: string, label = 'Mobil') => ({ label, value });
const phones = () => screen.queryAllByLabelText<HTMLInputElement>(/^Telefon \d+$/).map((x) => x.value);
const click = async (name: string) => {
  await act(async () => fireEvent.click(screen.getByRole('button', { name })));
  await pass(50);
};

/** Speicherungen von hier: aufgezeichnet, auf Wunsch angehalten oder gescheitert. */
function saves() {
  const update = api.updatePerson;
  const log: { data: PersonData; base?: PersonBase }[] = [];
  const mode = { hold: false, fail: false };
  api.updatePerson = async (...args) => {
    log.push({ data: args[1], base: args[2] });
    const fail = mode.fail;
    if (mode.hold) await new Promise<void>((go) => held.push(go));
    if (fail) throw new Error('voll');
    return update(...args);
  };
  return { log, mode, go: () => act(async () => held.shift()!()) };
}

describe('Ausgangsstand', () => {
  it('Marke und Inhalt gehen zusammen mit und kommen zusammen aus der Antwort', async () => {
    const { log } = saves();
    const first = await stored();
    await openPerson(api, id);
    type('Vorname', 'Anne');
    await pass(600);
    const second = await stored();
    type('Position', 'Chefin');
    await pass(600);
    expect(log.map(({ base }) => [base!.before.firstName, base!.before.jobTitle, base!.heads])).toEqual([
      ['Anna', '', first.heads],
      ['Anne', '', second.heads],
    ]);
  });

  it('gilt auch, wenn nichts zu schreiben war', async () => {
    const { log } = saves();
    await openPerson(api, id);
    await there({ company: 'Dort' }, false);
    type('Vorname', 'Anna ');
    await pass(600);
    expect(field('Firma')).toHaveValue('Dort');
    expect(field('Vorname')).toHaveValue('Anna ');
    type('Firma', 'Hier');
    await pass(600);
    expect(log[1].base!.before.company).toBe('Dort');
    expect((await stored()).company).toBe('Hier');
    expect(api.testing.conflicts).toEqual([]);
  });

  it('nur ein Leerzeichen getippt, dasselbe Feld dort geändert: Das Neue erscheint', async () => {
    await openPerson(api, id);
    await there({ firstName: 'Anne' }, false);
    type('Vorname', 'Anna ');
    await pass(3000);
    expect(field('Vorname')).toHaveValue('Anne');
    expect((await stored()).firstName).toBe('Anne');
  });

  it('dasselbe Feld hier und dort: Das getippte bleibt, das andere ist wählbar', async () => {
    await openPerson(api, id);
    type('Firma', 'Hier');
    await there({ company: 'Dort' });
    await pass(3000);
    expect(field('Firma')).toHaveValue('Hier');
    expect((await stored()).company).toBe('Hier');
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'company', value: 'Dort' })]);
    expect(hint()).toBe('');
  });
});

describe('Übernehmen', () => {
  it('das Feld mit dem Fokus erst nach der Tipp-Pause, die anderen sofort', async () => {
    await openPerson(api, id);
    type('Vorname', 'Anne');
    await pass(600);
    await there({ firstName: 'Annette', company: 'Dort' });
    await pass(10);
    expect([field('Vorname').value, field('Firma').value]).toEqual(['Anne', 'Dort']);
    expect(hint()).toBe('Auf einem anderen Gerät geändert');
    await pass(300);
    expect(field('Vorname')).toHaveValue('Anne');
    await pass(200);
    expect(field('Vorname')).toHaveValue('Annette');
  });

  it('ohne Fokus gleich, auch mitten in der Pause', async () => {
    await openPerson(api, id);
    type('Vorname', 'Anne');
    await pass(600);
    await there({ firstName: 'Annette' });
    await pass(10);
    expect(field('Vorname')).toHaveValue('Anne');
    focus('Firma');
    await pass(10);
    expect(field('Vorname')).toHaveValue('Annette');
  });

  it('nie, während eine Eingabemethode läuft', async () => {
    await openPerson(api, id);
    focus('Vorname');
    fireEvent.compositionStart(field('Vorname'));
    await there({ firstName: 'Annette', company: 'Dort' });
    await pass(4000);
    expect([field('Vorname').value, field('Firma').value]).toEqual(['Anna', 'Dort']);
    fireEvent.compositionEnd(field('Vorname'));
    await pass(1100);
    expect(field('Vorname')).toHaveValue('Annette');
  });

  it('wartet ein Feld, überschreibt eine Speicherung aus einem anderen es nicht', async () => {
    const { log } = saves();
    await openPerson(api, id);
    type('Vorname', 'Anne');
    focus('Firma');
    await there({ company: 'Dort' });
    fireEvent.change(field('Vorname'), { target: { value: 'Annegret' } });
    await pass(600);
    expect(log).toHaveLength(2);
    expect(field('Firma')).toHaveValue('ACME');
    expect(await stored()).toMatchObject({ firstName: 'Annegret', company: 'Dort' });
    await pass(1000);
    expect(field('Firma')).toHaveValue('Dort');
  });

  it('weitergetippt, wo Fremdes wartet: Das getippte gilt, das Fremde ist wählbar, der Rest bleibt ohne Konflikt', async () => {
    await openPerson(api, id);
    type('Vorname', 'Anne');
    focus('Firma');
    await there({ company: 'Dort' });
    await pass(10);
    expect(field('Firma')).toHaveValue('ACME');
    fireEvent.change(field('Vorname'), { target: { value: 'Annegret' } });
    type('Firma', 'ACME 2');
    await pass(3000);
    expect(field('Firma')).toHaveValue('ACME 2');
    expect(await stored()).toMatchObject({ firstName: 'Annegret', company: 'ACME 2' });
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'company', value: 'Dort' })]);
  });

  it('der Cursor bleibt an seiner Stelle', async () => {
    await there({ note: 'eins drei' });
    await openPerson(api, id);
    focus('Notiz');
    field('Notiz').setSelectionRange(4, 4);
    await there({ note: 'eins drei vier' });
    await pass(10);
    expect(field('Notiz').selectionStart).toBe(4);
    await there({ note: 'null eins drei vier' });
    await pass(10);
    expect(field('Notiz').selectionStart).toBe(9);
  });

  it('auch in einem E-Mail-Feld', async () => {
    await there({ emails: [{ label: 'Arbeit', value: 'anna@x.example' }] });
    await openPerson(api, id);
    focus('E-Mail 1');
    field('E-Mail 1').setSelectionRange(4, 4);
    await there({ emails: [{ label: 'Arbeit', value: 'anna@neu.example' }] });
    await pass(10);
    expect(field('E-Mail 1')).toHaveValue('anna@neu.example');
    expect(field('E-Mail 1').selectionStart).toBe(4);
  });

  it('die eigene Eingabe zurückgenommen, bevor sie gespeichert ist: Das Wartende erscheint', async () => {
    const { log } = saves();
    await openPerson(api, id);
    type('Firma', 'Hier');
    await there({ company: 'Dort' });
    type('Firma', 'ACME');
    await pass(3000);
    expect(field('Firma')).toHaveValue('Dort');
    expect(log).toHaveLength(0);
  });

  it('ein halb getippter Geburtstag bleibt stehen, der fremde ist danach wählbar', async () => {
    await openPerson(api, id);
    type('Geburtstag', '6.12.198');
    focus('Vorname');
    await there({ birthday: '1980-01-01' });
    await pass(3000);
    expect(field('Geburtstag')).toHaveValue('6.12.198');
    type('Geburtstag', '6.12.1985');
    await pass(3000);
    expect((await stored()).birthday).toBe('1985-12-06');
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'birthday', value: '1980-01-01' })]);
  });

  it('ein fremder Geburtstag erscheint in der Schreibweise von hier', async () => {
    await openPerson(api, id);
    await there({ birthday: '1980-01-02' });
    await pass(10);
    expect(field('Geburtstag')).toHaveValue('2.1.1980');
  });
});

describe('Listen', () => {
  it('der Cursor bleibt in seiner Zeile, wenn davor eine dazukommt', async () => {
    await openPerson(api, id);
    focus('Telefon 1');
    const input = field('Telefon 1');
    await there({ phones: [phone('0'), phone('1')] });
    await pass(1100);
    expect(phones()).toEqual(['0', '1']);
    expect(document.activeElement).toBe(input);
    expect(input).toHaveValue('1');
  });

  it('die Zeile mit dem Cursor ist dort gelöscht: Er landet in keiner anderen', async () => {
    await there({ phones: [phone('1'), phone('2')] });
    await openPerson(api, id);
    focus('Telefon 1');
    await there({ phones: [phone('2')] });
    await pass(1100);
    expect(phones()).toEqual(['2']);
    expect(document.activeElement).toBe(document.body);
  });

  it('dort gelöscht und die andere geändert: Der Cursor landet auch dann in keiner anderen', async () => {
    await there({ phones: [phone('1'), phone('2')] });
    await openPerson(api, id);
    focus('Telefon 1');
    await there({ phones: [phone('22')] });
    await pass(1100);
    expect(phones()).toEqual(['22']);
    expect(document.activeElement).toBe(document.body);
  });

  it('dort geändert: dieselbe Zeile, der Cursor bleibt', async () => {
    await openPerson(api, id);
    focus('Telefon 1');
    await there({ phones: [phone('12')] });
    await pass(1100);
    expect(phones()).toEqual(['12']);
    expect(document.activeElement).toBe(field('Telefon 1'));
  });

  it('eine angefangene Zeile ohne Wert bleibt, und ihr Cursor auch', async () => {
    await openPerson(api, id);
    await click('+ Telefon');
    type('Telefon 2: Bezeichnung', 'Büro');
    await there({ phones: [phone('1'), phone('2')] });
    await pass(3000);
    expect(phones()).toEqual(['1', '2', '']);
    expect(document.activeElement).toBe(field('Telefon 3: Bezeichnung'));
    expect(field('Telefon 3: Bezeichnung')).toHaveValue('Büro');
    type('Telefon 3', '3');
    await pass(1000);
    expect((await stored()).phones).toEqual([phone('1'), phone('2'), phone('3', 'Büro')]);
    expect(api.testing.conflicts).toEqual([]);
  });
});

describe('Speichern dauert', () => {
  it('weitergetippt: nacheinander, die Antwort ersetzt das Getippte nicht', async () => {
    const { log, mode, go } = saves();
    await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Eins');
    await pass(600);
    type('Vorname', 'Eins zwei');
    await pass(600);
    expect(log).toHaveLength(1);
    mode.hold = false;
    await go();
    await pass(10);
    expect(log).toHaveLength(2);
    expect(log[1].base!.before.firstName).toBe('Eins');
    expect(field('Vorname')).toHaveValue('Eins zwei');
    expect((await stored()).firstName).toBe('Eins zwei');
    expect(api.testing.conflicts).toEqual([]);
  });

  it('währenddessen ein anderes Feld begonnen, das dort geändert ist: Das Fremde bleibt wählbar', async () => {
    const { mode, go } = saves();
    await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Anne');
    await pass(600);
    await there({ company: 'Dort' });
    type('Firma', 'Hier');
    mode.hold = false;
    await go();
    await pass(3000);
    expect(field('Firma')).toHaveValue('Hier');
    expect(await stored()).toMatchObject({ firstName: 'Anne', company: 'Hier' });
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'company', value: 'Dort' })]);
  });

  it('verlassen und gleich zurück: nichts Altes zu sehen, nichts verloren', async () => {
    const { log, mode, go } = saves();
    const view = await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Eins');
    await pass(600);
    type('Vorname', 'Eins zwei');
    view.unmount();
    await openPerson(api, id);
    expect(screen.queryByLabelText('Vorname')).toBeNull();
    await go();
    await pass(10);
    expect(screen.queryByLabelText('Vorname')).toBeNull();
    expect(log).toHaveLength(2);
    await go();
    await pass(50);
    expect(field('Vorname')).toHaveValue('Eins zwei');
  });

  it('zu einer anderen Person gewechselt: Die wartet nicht, und beide behalten das Ihre', async () => {
    const other = (await api.createPerson(completePerson({ firstName: 'Bernd' }))).id;
    const { mode, go } = saves();
    const view = await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Anne');
    view.unmount();
    await openPerson(api, other);
    expect(field('Vorname')).toHaveValue('Bernd');
    mode.hold = false;
    await go();
    await pass(1000);
    expect((await stored()).firstName).toBe('Anne');
    expect((await api.getPerson(other)).firstName).toBe('Bernd');
  });

  it('abgemeldet wird erst nach der letzten Speicherung', async () => {
    const { mode, go } = saves();
    const view = await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Eins');
    await pass(600);
    type('Vorname', 'Zwei');
    view.unmount();
    await go();
    await pass(10);
    expect(api.openDocuments.size).toBe(1);
    await go();
    await pass(10);
    expect(api.openDocuments.size).toBe(0);
  });

  it('Beenden wartet auch auf das, was sich angestellt hat', async () => {
    const { mode, go } = saves();
    await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Eins');
    await pass(600);
    type('Vorname', 'Zwei');
    const quit = vi.fn();
    void flushAll().then(quit);
    await go();
    await pass(10);
    expect(quit).not.toHaveBeenCalled();
    await go();
    await pass(10);
    expect(quit).toHaveBeenCalled();
    expect((await stored()).firstName).toBe('Zwei');
  });

  it('das Fenster geht zu, während eine Speicherung läuft: Der letzte Stand geht sofort mit', async () => {
    const { log, mode } = saves();
    await openPerson(api, id);
    mode.hold = true;
    type('Vorname', 'Eins');
    await pass(600);
    window.dispatchEvent(new Event('beforeunload'));
    expect(log).toHaveLength(1); // es ist schon unterwegs
    type('Vorname', 'Zwei');
    window.dispatchEvent(new Event('beforeunload'));
    expect(log[1].data.firstName).toBe('Zwei');
  });

  it('das Fenster geht zu, während nur ein Teil unterwegs ist: Der Rest geht mit seinem eigenen Paar mit', async () => {
    const { log, mode } = saves();
    await openPerson(api, id);
    type('Vorname', 'Anne');
    focus('Firma');
    await there({ company: 'Dort' });
    fireEvent.change(field('Vorname'), { target: { value: 'Annegret' } });
    type('Firma', 'Hier');
    mode.hold = true;
    await pass(600);
    expect(log.slice(1).map(({ data }) => [data.firstName, data.company])).toEqual([['Annegret', 'Dort']]);
    window.dispatchEvent(new Event('beforeunload'));
    expect(log.slice(2).map(({ data, base }) => [data.company, base!.before.company])).toEqual([['Hier', 'ACME']]);
  });

  it('ein Laden, das eine Speicherung überholt hat, zählt nicht', async () => {
    await openPerson(api, id);
    const get = api.getPerson;
    const loads: (() => void)[] = [];
    api.getPerson = async (x) => {
      const p = await get(x);
      await new Promise<void>((go) => loads.push(go));
      return p;
    };
    await act(async () => api.emit('documents-changed'));
    type('Vorname', 'Anne');
    await pass(600);
    focus('Firma');
    api.getPerson = get;
    await act(async () => loads.shift()!());
    await pass(2000);
    expect(field('Vorname')).toHaveValue('Anne');
    expect(hint()).toBe('');
  });
});

describe('Speichern oder Laden scheitert', () => {
  it('Eingabe und Paar bleiben, die nächste Speicherung bringt beides', async () => {
    const { log, mode } = saves();
    const { errors } = await openPerson(api, id);
    mode.fail = true;
    type('Vorname', 'Anne');
    await pass(600);
    expect(errors).toEqual([expect.stringContaining('Person nicht gespeichert')]);
    expect(unsavedTexts()).toEqual([expect.objectContaining({ title: 'Anne Berger' })]);
    await there({ company: 'Dort' });
    await pass(50);
    expect([field('Vorname').value, field('Firma').value]).toEqual(['Anne', 'Dort']);
    mode.fail = false;
    type('Position', 'Chefin');
    await pass(600);
    expect(log[1].base!.before.firstName).toBe('Anna');
    expect(await stored()).toMatchObject({ firstName: 'Anne', jobTitle: 'Chefin', company: 'Dort' });
    expect([unsavedTexts(), api.testing.conflicts, saveState()]).toEqual([[], [], 'saved']);
  });

  it('beim Verlassen: Der Text ist aufgehoben, mit dem zuletzt Getippten', async () => {
    const { mode, go } = saves();
    const view = await openPerson(api, id);
    mode.hold = mode.fail = true;
    type('Vorname', 'Eins');
    await pass(600);
    type('Vorname', 'Zwei');
    view.unmount();
    await go();
    await pass(10);
    await go();
    await pass(10);
    expect(unsavedTexts()).toEqual([expect.objectContaining({ title: 'Zwei Berger' })]);
  });

  it.each(['Speicherung', 'Fokus'])('gescheitertes Laden, nachgeholt bei: %s', async (when) => {
    await openPerson(api, id);
    const get = api.getPerson;
    api.getPerson = async () => Promise.reject(new Error('gesperrt'));
    await act(async () => {
      api.getPerson = get;
      await api.updatePerson(id, { ...(await get(id)), company: 'Dort' });
      api.getPerson = async () => Promise.reject(new Error('gesperrt'));
      api.emit('documents-changed');
    });
    await pass(100);
    api.getPerson = get;
    expect(field('Firma')).toHaveValue('ACME');
    if (when === 'Fokus') act(() => void window.dispatchEvent(new Event('focus')));
    else type('Vorname', 'Anne');
    await pass(700);
    expect(field('Firma')).toHaveValue('Dort');
  });
});

describe('Laden und Melden', () => {
  it('ein Ereignis während des Öffnens: Der Stand danach erscheint', async () => {
    const get = api.getPerson;
    let go = () => {};
    api.getPerson = async (x) => {
      const p = await get(x);
      await new Promise<void>((r) => (go = r));
      return p;
    };
    await openPerson(api, id);
    api.getPerson = get;
    await there({ company: 'Dort' });
    await act(async () => go());
    await pass(50);
    expect(field('Firma')).toHaveValue('Dort');
  });

  it('Gespeichertes und Zurückgeholtes erfahren auch die Erwähnungen', async () => {
    await api.trashPerson(id);
    const remember = vi.spyOn(personStore, 'remember');
    await openPerson(api, id);
    await click('Wiederherstellen');
    expect(remember).toHaveBeenLastCalledWith([expect.objectContaining({ id, deletedAt: null })]);
    type('Vorname', 'Anne');
    await pass(600);
    expect(remember).toHaveBeenLastCalledWith([expect.objectContaining({ displayName: 'Anne Berger' })]);
  });

  it('der Verlauf wird nur neu geladen, wenn sich etwas geändert hat', async () => {
    const history = vi.spyOn(api, 'personHistory');
    await openPerson(api, id);
    type('Vorname', 'Anna ');
    await pass(600);
    expect(history).toHaveBeenCalledTimes(1);
    type('Vorname', 'Anne');
    await pass(600);
    expect(history).toHaveBeenCalledTimes(2);
  });
});

describe('Papierkorb', () => {
  const trashThere = () =>
    act(async () => {
      await api.trashPerson(id);
      api.emit('documents-changed');
    });

  it('dort hineingelegt, hier nichts offen: schreibgeschützt; dort zurückgeholt: wieder bearbeitbar', async () => {
    const { errors } = await openPerson(api, id);
    await trashThere();
    await pass(50);
    expect(screen.getByText(/liegt im Papierkorb/)).toBeInTheDocument();
    expect(field('Vorname').readOnly).toBe(true);
    await act(async () => {
      await api.restorePerson(id);
      api.emit('documents-changed');
    });
    await pass(50);
    type('Vorname', 'Anne');
    await pass(600);
    expect([(await stored()).firstName, errors]).toEqual(['Anne', []]);
  });

  it('hier steht noch eine Eingabe: Sie holt sie zurück, auch nach einem Fehler', async () => {
    const { mode } = saves();
    await openPerson(api, id);
    mode.fail = true;
    type('Vorname', 'Anne');
    await trashThere();
    await pass(600);
    expect(field('Vorname').readOnly).toBe(false);
    mode.fail = false;
    type('Vorname', 'Annegret');
    await pass(600);
    expect(await stored()).toMatchObject({ firstName: 'Annegret', deletedAt: null });
  });

  it('die Eingabe wird zurückgenommen: dann doch schreibgeschützt', async () => {
    await openPerson(api, id);
    type('Vorname', 'Anne');
    await trashThere();
    type('Vorname', 'Anna');
    await pass(600);
    expect(field('Vorname').readOnly).toBe(true);
    expect((await stored()).deletedAt).not.toBeNull();
  });

  it('hier hineingelegt, das Speichern davor scheitert: Sie bleibt darin, der Text ist aufgehoben', async () => {
    const { mode } = saves();
    const onTrashed = vi.fn();
    const view = await openPerson(api, id, { onTrashed });
    mode.fail = true;
    type('Vorname', 'Anne');
    await click('Löschen');
    expect(onTrashed).toHaveBeenCalled();
    mode.fail = false;
    view.unmount();
    await pass(50);
    expect((await stored()).deletedAt).not.toBeNull();
    expect(unsavedTexts()).toEqual([expect.objectContaining({ title: 'Anne Berger' })]);
  });

  it('hier zurückgeholt: Danach gilt die neue Marke', async () => {
    await api.trashPerson(id);
    const { errors } = await openPerson(api, id);
    await there({}, false).catch(() => {});
    await click('Wiederherstellen');
    type('Vorname', 'Anne');
    await pass(600);
    expect([await stored(), errors]).toEqual([expect.objectContaining({ firstName: 'Anne', deletedAt: null }), []]);
  });
});

describe('Endgültig gelöscht', () => {
  const purgeThere = (event = true) =>
    act(async () => {
      await api.trashPerson(id);
      await api.purgePerson(id);
      if (event) api.emit('documents-changed');
    });

  it('ohne Ungespeichertes: nur der Hinweis', async () => {
    const view = await openPerson(api, id);
    await purgeThere();
    await pass(50);
    expect(screen.getByText(/Person wurde endgültig gelöscht/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Text kopieren' })).toBeNull();
    view.unmount();
    await pass(50);
    expect([unsavedTexts(), view.errors]).toEqual([[], []]);
  });

  it.each([true, false])('mit Ungespeichertem, auch einem halben Geburtstag, lässt es sich kopieren (Ereignis: %s)', async (event) => {
    const view = await openPerson(api, id);
    type('Geburtstag', '6.12.198');
    type('Vorname', 'Anne');
    await purgeThere(event);
    await pass(600);
    const writeText = vi.fn(async (_: string) => {});
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
    await click('Text kopieren');
    expect(writeText.mock.calls[0][0]).toMatch(/^Anne Berger\n\n[^]*Mobil 1[^]*6\.12\.198$/);
    expect(screen.getByText('Kopiert.')).toBeInTheDocument();
    view.unmount();
    await pass(50);
    expect([anythingOpen(), view.errors]).toEqual([false, []]); // kopiert ist es erledigt
  });

  it('nur der halbe Geburtstag stand noch da: auch er lässt sich kopieren', async () => {
    await openPerson(api, id);
    type('Geburtstag', '6.12.198');
    await purgeThere();
    await pass(50);
    expect(unsavedTexts()[0].text).toContain('6.12.198');
    expect(screen.getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
  });
});

describe('Ein Gerät, ein Fenster', () => {
  it('keine weiteren Speicherungen, kein Hinweis, nichts ersetzt das Getippte', async () => {
    const { log } = saves();
    const get = vi.spyOn(api, 'getPerson');
    await openPerson(api, id);
    type('Vorname', ' Anne ');
    await pass(600);
    await click('+ Telefon');
    await pass(600);
    await act(async () => api.emit('documents-changed'));
    await pass(3000);
    expect(field('Vorname')).toHaveValue(' Anne ');
    expect(phones()).toEqual(['1', '']);
    expect([log.length, hint()]).toEqual([2, '']);
    expect(get).toHaveBeenCalledTimes(2); // Öffnen und das Ereignis
  });

  it('Ereignisse zu Notizen laden die Person nicht neu', async () => {
    await openPerson(api, id);
    const get = vi.spyOn(api, 'getPerson');
    const doc = await api.createDocument('Europe/Berlin');
    await act(async () => api.testing.foreignEdit(doc.id, []));
    await pass(50);
    expect(get).not.toHaveBeenCalled();
  });
});
