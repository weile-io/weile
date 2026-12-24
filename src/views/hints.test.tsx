// Ruhige Hinweise: aus dem Papierkorb zurück, und mehrere Notizen zum selben Termin.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { createMemoryApi } from '../api/memory';
import { setLang } from '../i18n';
import { completePerson } from '../lib/people';
import { clearLost } from '../lib/pendingSaves';
import { clash } from '../test/conflicts';
import { editorIn, note, openNote, p, pass, stubLayout, type MemoryApi } from '../test/editor';
import { noteWindowApi, syncStatus } from '../test/sync';

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
  api.putSync(syncStatus());
});
afterEach(async () => {
  cleanup();
  await pass(5000);
  clearLost();
  setLang('de');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const click = async (name: string | RegExp, root: HTMLElement = document.body) => {
  fireEvent.click(within(root).getByRole('button', { name }));
  await pass(100);
  await pass(400); // `act` zeichnet erst am Ende; danach lädt die Ansicht
};
const app = async () => {
  await import('../editor/Editor');
  render(<App api={api} />);
  await pass(100);
};

describe('Aus dem Papierkorb zurück', () => {
  const notices = () => [...document.querySelectorAll<HTMLElement>('.wl-notice--app')];
  const text = () => notices().map((n) => n.querySelector('span')!.textContent).join('|');
  const trashed = async (title: string) => {
    const id = await note(api, [p('a', 'Text')], title);
    await api.trash(id);
    return id;
  };
  const back = (id: string, device?: string) => act(async () => api.testing.foreignEdit(id, [p('a', 'dort')], device));
  const zelten = '„Zelten“ ist aus dem Papierkorb zurück: auf Laptop geändert oder wiederhergestellt.';

  it('eine Notiz: einmal gesagt, und „Öffnen“ zeigt sie', async () => {
    const id = await trashed('Zelten');
    await app();
    expect(text()).toBe('');
    await back(id, 'Laptop');
    expect(text()).toBe(zelten);
    await click('Öffnen');
    expect(text()).toBe('');
    expect(screen.getByLabelText('Titel')).toHaveValue('Zelten');
    await back(id, 'Laptop'); // nur geändert, sie war nicht mehr im Papierkorb
    expect(text()).toBe('');
  });

  it('eine Person, auch ohne Namen des Geräts', async () => {
    const { id } = await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger' }));
    await api.trashPerson(id);
    await app();
    await act(async () => api.testing.foreignPerson(id, { company: 'ACME' }));
    expect(text()).toBe('„Anna Berger“ ist aus dem Papierkorb zurück: auf einem anderen Gerät geändert oder wiederhergestellt.');
    await click('Öffnen');
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Anna Berger');
  });

  it('ohne Titel; und auf Englisch', async () => {
    const id = await trashed('');
    setLang('en');
    await app();
    await back(id, 'Laptop');
    expect(text()).toBe('“Untitled note” is back from the trash: changed or restored on Laptop.');
  });

  const elsewhere = 'sind aus dem Papierkorb zurück: auf einem anderen Gerät geändert oder wiederhergestellt.';
  it('mehrere: eine Meldung, die sie nennt, ohne „Öffnen“; weggeklickt kommt sie nicht wieder', async () => {
    const ids: string[] = [];
    for (const title of ['Zelten', 'Umzug', '', 'Garten', 'Steuer']) ids.push(await trashed(title));
    await app();
    const said = [
      zelten,
      `„Zelten“ und „Umzug“ ${elsewhere}`,
      `„Zelten“, „Umzug“ und „Notiz ohne Titel“ ${elsewhere}`,
      `„Zelten“, „Umzug“ und 2 weitere ${elsewhere}`,
      `„Zelten“, „Umzug“ und 3 weitere ${elsewhere}`,
    ];
    for (const [i, id] of ids.entries()) {
      await back(id, 'Laptop');
      expect(text()).toBe(said[i]);
    }
    expect(notices()).toHaveLength(1);
    expect(within(notices()[0]).queryByRole('button', { name: 'Öffnen' })).toBeNull();
    await click('Hinweis schließen', notices()[0]);
    expect(text()).toBe('');
    act(() => api.emit('sync-changed'));
    await pass(1000);
    expect(text()).toBe('');
  });

  it('mehrere auf Englisch; lange Titel gekürzt; ohne Ursache, wenn eine von hier kam', async () => {
    setLang('en');
    const long = 'Protokoll der gemeinsamen Planung für das nächste Vierteljahr';
    const ids: string[] = [];
    for (const title of [long, 'B', 'C', 'D']) ids.push(await trashed(title));
    const told: Parameters<MemoryApi['onSyncNotice']>[0][] = [];
    const on = api.onSyncNotice;
    api.onSyncNotice = (h) => (told.push(h), on(h));
    await app();
    const cause = 'are back from the trash: changed or restored on another device.';
    const cut = '“Protokoll der gemeinsamen Planung für d…”';
    for (const id of ids.slice(0, 2)) await back(id, 'Laptop');
    expect(text()).toBe(`${cut} and “B” ${cause}`);
    await back(ids[2], 'Laptop');
    expect(text()).toBe(`${cut}, “B” and “C” ${cause}`);
    act(() => told.forEach((h) => h({ kind: 'restoredFromTrash', object: { kind: 'document', id: ids[3] }, title: 'D', device: null })));
    expect(text()).toBe(`${cut}, “B” and 2 more are back from the trash.`);
  });

  it('kürzt zwischen ganzen Zeichen: Ein Emoji am Schnitt bleibt heil', async () => {
    const family = '👨‍👩‍👧‍👦';
    const ids = [await trashed(`${'x'.repeat(38)}${family} und noch mehr`), await trashed('B'), await trashed(family.repeat(40))];
    await app();
    for (const id of ids) await back(id, 'Laptop');
    expect(text()).toBe(`„${'x'.repeat(38)}${family}…“, „B“ und „${family.repeat(40)}“ ${elsewhere}`);
  });

  it('dieselbe zweimal zählt einmal; hier wieder in den Papierkorb gelegt, ist die Meldung weg', async () => {
    const id = await trashed('Zelten');
    await app();
    await back(id, 'Laptop');
    await act(async () => void (await api.trash(id)));
    await back(id, 'Laptop');
    expect(text()).toBe(zelten);
    await click(/^Timeline$/);
    fireEvent.click(screen.getByRole('button', { name: /Zelten/ }));
    await pass(500);
    await click('Weitere Aktionen für dieses Dokument');
    fireEvent.click(screen.getByRole('menuitem', { name: 'In den Papierkorb' }));
    await pass(500);
    expect(document.querySelector('.wl-notice--float')).toBeNull();
  });

  it('zusammen mit einer Löschfrage geht keine der beiden Meldungen verloren, in jeder Reihenfolge', async () => {
    for (const first of ['frage', 'zurück']) {
      const [a, b] = [await trashed('Zelten'), await note(api, [p('b')], 'Umzug')];
      await app();
      const ask = () => act(async () => api.testing.foreignPurge({ kind: 'document', id: b }, { device: 'Laptop' }));
      if (first === 'frage') await ask();
      await back(a, 'Laptop');
      if (first !== 'frage') await ask();
      await pass(200);
      expect(notices()).toHaveLength(1);
      expect(text()).toContain('„Umzug“ wurde auf Laptop endgültig gelöscht.');
      await click('Hinweis schließen', notices()[0]);
      expect(text()).toBe(zelten);
      cleanup();
      api = createMemoryApi();
      api.putSync(syncStatus());
    }
  });

  it.each([
    ['wieder im Papierkorb', (id: string) => api.trash(id), '„Zelten“ liegt inzwischen wieder im Papierkorb.'],
    ['endgültig gelöscht', (id: string) => api.trash(id).then(() => api.purge(id)), '„Zelten“ wurde inzwischen endgültig gelöscht.'],
  ])('vor „Öffnen“ %s: ein Satz statt einer Fehlerseite', async (_name, away, said) => {
    const id = await trashed('Zelten');
    await app();
    await back(id, 'Laptop');
    await act(async () => void (await away(id)));
    await click('Öffnen');
    expect(text()).toBe(said);
    expect(screen.queryByLabelText('Titel')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Öffnen' })).toBeNull();
    // Eine andere kommt zurück, während das dasteht: Nur sie wird genannt.
    await back(await trashed('Umzug'), 'Laptop');
    expect(text()).toBe('„Umzug“ ist aus dem Papierkorb zurück: auf Laptop geändert oder wiederhergestellt.');
    await click('Hinweis schließen', notices()[0]);
    expect(text()).toBe('');
  });

  it('kommt eine andere zurück, während „Öffnen“ nachsieht, geht sie nicht verloren', async () => {
    const [a, b] = [await trashed('Zelten'), await trashed('Umzug')];
    await app();
    await back(a, 'Laptop');
    await act(async () => void (await api.trash(a)));
    const read = api.getDocument;
    api.getDocument = async (...x) => {
      await new Promise((r) => setTimeout(r, 1000));
      return read(...x);
    };
    await click('Öffnen');
    await back(b, 'Laptop');
    await pass(2000);
    expect(text()).toBe('„Zelten“ liegt inzwischen wieder im Papierkorb.');
    await click('Hinweis schließen', notices()[0]);
    expect(text()).toBe('„Umzug“ ist aus dem Papierkorb zurück: auf Laptop geändert oder wiederhergestellt.');
  });

  it('öffnet sie, und eine andere kam inzwischen zurück: Die andere steht noch da', async () => {
    const [a, b] = [await trashed('Zelten'), await trashed('Umzug')];
    await app();
    await back(a, 'Laptop');
    const read = api.getDocument;
    api.getDocument = async (...x) => {
      await new Promise((r) => setTimeout(r, 1000));
      return read(...x);
    };
    await click('Öffnen');
    await back(b, 'Laptop');
    api.getDocument = read;
    await pass(2000);
    await pass(500);
    expect(screen.getByLabelText('Titel')).toHaveValue('Zelten');
    expect(text()).toBe('„Umzug“ ist aus dem Papierkorb zurück: auf Laptop geändert oder wiederhergestellt.');
  });

  it('ist die Bibliothek ersetzt, steht nur das da', async () => {
    const id = await trashed('Zelten');
    await app();
    await back(id, 'Laptop');
    act(() => api.emit('library-replaced'));
    await pass(100);
    expect(screen.getByText('Die Bibliothek wurde ersetzt')).toBeInTheDocument();
    expect(document.querySelector('.wl-notice--float')).toBeNull();
  });

  it('im Notizfenster steht davon nichts', async () => {
    const [id, other] = [await note(api, [p('a')], 'Offen'), await trashed('Zelten')];
    await import('../editor/Editor');
    render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
    await pass(300);
    await back(other, 'Laptop');
    expect(document.body).not.toHaveTextContent('Papierkorb zurück');
  });
});

describe('Mehrere Notizen zu einem Termin', () => {
  let cal: string;
  beforeEach(() => {
    const at = Date.now();
    cal = api.putCalendar('Arbeit', [{ uid: 'serie', instance: 0, startAt: at, endAt: at + 1, allDay: false, tz: null, summary: 'Planung', location: '', description: '', attendees: [] }] as never).id;
  });
  const linked = async (title: string, instance = 0) => {
    const id = await note(api, [p(`${title}-1`, title)], title);
    await api.linkEventNote(cal, 'serie', instance, id);
    return id;
  };
  const line = () => document.querySelector('.wl-decide')!.textContent;
  const said = (n: number) => `Zu diesem Termin gibt es ${n} NotizenAnsehen Termin: ${n}`;
  /** Titel, dahinter der Zeitpunkt in einem eigenen Feld, das nicht gekürzt wird. */
  const when = (title: string) => expect.stringMatching(new RegExp(`^${title}\\S+, \\d+\\. \\S+ · \\d\\d:\\d\\d$`));
  const items = async () => {
    await click(/^Ansehen/);
    return screen.getAllByRole('menuitem').map((x) => x.textContent);
  };

  it('steht in beiden, auch ohne Kopplung, und führt zur anderen', async () => {
    api.putSync(null);
    const [a, b] = [await linked('A'), await linked('B')];
    const onOpen = vi.fn();
    const view = await openNote(api, b, { onOpen });
    expect(line()).toBe(said(2));
    const button = screen.getByRole('button', { name: 'Ansehen: 2 Notizen zum Termin' });
    expect(button).toHaveAttribute('title', 'Ansehen: 2 Notizen zum Termin');
    expect(await items()).toEqual([when('A')]);
    fireEvent.click(screen.getByRole('menuitem'));
    expect(onOpen).toHaveBeenCalledWith(a);
    view.unmount();
    await openNote(api, a);
    expect(line()).toBe(said(2));
  });

  it('drei; eine andere Wiederholung und eine Notiz ohne Termin zählen nicht', async () => {
    const [a, next, lone] = [await linked('A'), await linked('Nächste Woche', 7), await note(api, [p('x')], 'Ohne')];
    await linked('B');
    await linked('C');
    await openNote(api, a);
    expect(line()).toBe(said(3));
    expect(await items()).toEqual([when('B'), when('C')]);
    for (const id of [next, lone]) {
      cleanup();
      await openNote(api, id);
      expect(line()).toBe('');
    }
  });

  it('folgt: andere kommt an, in den Papierkorb, zurück, endgültig weg', async () => {
    const a = await linked('A');
    await openNote(api, a);
    expect(line()).toBe('');
    let b = '';
    await act(async () => void (b = await linked('B')));
    await pass(500);
    expect(line()).toBe(said(2));
    await act(async () => void (await api.trash(b)));
    await pass(500);
    expect(line()).toBe('');
    await act(async () => api.testing.foreignEdit(b, [p('b')], 'Laptop'));
    await pass(500);
    expect(line()).toBe(said(2));
    await act(async () => void (await api.trash(b), await api.purge(b)));
    await pass(500);
    expect(line()).toBe('');
  });

  it('fragt beim Tippen nicht nach und fasst viele Meldungen zusammen', async () => {
    const a = await linked('A');
    await linked('B');
    const e = (await openNote(api, a)).editor();
    const ask = vi.spyOn(api, 'eventNoteSiblings');
    e.cursor('A-1');
    e.type('mehr');
    await pass(5000);
    expect(ask).not.toHaveBeenCalled();
    act(() => {
      for (let i = 0; i < 50; i++) api.emit('documents-changed');
    });
    await pass(1000);
    expect(ask).toHaveBeenCalledTimes(1);
  });

  it.each(['Hauptfenster', 'Notizfenster'])('%s: eigenes Speichern fragt nicht nach', async (where) => {
    const a = await linked('A');
    await linked('B');
    const save = api.saveDocument;
    // Wie im Programm: Jedes Speichern ändert den Zustand des Abgleichs.
    api.saveDocument = async (...x) => {
      const r = await save(...x);
      api.emit('documents-changed', a);
      api.emit('sync-changed');
      return r;
    };
    if (where === 'Hauptfenster') await openNote(api, a);
    else {
      await import('../editor/Editor');
      render(<DocWindow api={noteWindowApi(api)} id={a} onClose={() => {}} />);
      await pass(500);
    }
    const saves = vi.spyOn(api, 'saveDocument');
    const ask = vi.spyOn(api, 'eventNoteSiblings');
    const e = editorIn();
    e.cursor('A-1');
    for (let i = 0; i < 3; i++) {
      e.type('mehr');
      await pass(5000);
    }
    expect(saves.mock.calls.length).toBeGreaterThanOrEqual(3);
    expect(ask).not.toHaveBeenCalled();
  });

  it('liegt diese Notiz selbst im Papierkorb, steht dort nichts, zurück wieder', async () => {
    const a = await linked('A');
    await linked('B');
    api.onCalendarChanged = () => () => {}; // von dort nennt das Ereignis nur diese Notiz
    await openNote(api, a);
    await act(async () => {
      await api.trash(a);
      api.emit('documents-changed', a);
    });
    await pass(1000);
    expect(line()).toBe('');
    await act(async () => api.testing.foreignEdit(a, [p('A-1', 'dort')], 'Laptop'));
    await pass(1000);
    expect(line()).toBe(said(2));
  });

  it('ohne Titel steht im Menü nur der Zeitpunkt', async () => {
    const a = await linked('A');
    await api.setTitle(await linked('B'), ' ');
    await openNote(api, a);
    expect(await items()).toEqual([when('')]);
  });

  it('ist etwas zu entscheiden, geht das vor; die Notizen stehen im Menü', async () => {
    const [a, b] = [await linked('A'), await linked('B')];
    await clash(api, a, { 'A-1': p('A-1', 'dort') }, { 'A-1': p('A-1', 'hier') });
    const onOpen = vi.fn();
    await openNote(api, a, { onOpen });
    expect(line()).toBe('1 Stelle auf zwei Geräten geändertAnsehen 1 Stelle');
    expect(await items()).toEqual(['1 Stelle auf zwei Geräten geändert', when('Zum Termin: B')]);
    fireEvent.click(screen.getAllByRole('menuitem')[1]);
    expect(onOpen).toHaveBeenCalledWith(b);
  });

  it('auch im Notizfenster; die andere öffnet sich im Hauptfenster', async () => {
    const [a, b] = [await linked('A'), await linked('B')];
    const window = noteWindowApi(api);
    window.showInMain = vi.fn(async () => {});
    await import('../editor/Editor');
    render(<DocWindow api={window} id={a} onClose={() => {}} />);
    await pass(500);
    expect(line()).toBe(said(2));
    await items();
    fireEvent.click(screen.getByRole('menuitem'));
    expect(window.showInMain).toHaveBeenCalledWith({ view: 'doc', id: b });
  });

  it('auf Englisch', async () => {
    const a = await linked('A');
    await linked('B');
    setLang('en');
    await openNote(api, a);
    expect(line()).toBe('There are 2 notes for this eventView Event: 2');
    expect(screen.getByRole('button', { name: 'View: 2 notes for the event' })).toBeInTheDocument();
  });
});
