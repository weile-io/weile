// Anhänge im Editor, in der App und im Notizfenster: Adresse, Öffnen, und was dasteht, solange die Datei hier fehlt.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { setLang } from '../i18n';
import { attachmentHost } from '../lib/attachments';
import { clearLost } from '../lib/pendingSaves';
import { clash } from '../test/conflicts';
import { editorIn, note, openNote, p, pass, stubLayout, type MemoryApi } from '../test/editor';
import { noteWindowApi, peer, syncStatus } from '../test/sync';

const unset = { ...attachmentHost };
let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  Object.assign(attachmentHost, unset);
  vi.stubGlobal('open', vi.fn());
  vi.stubGlobal('fetch', vi.fn((url: string) => Promise.resolve(url.startsWith('blob:') ? new Response('Zeile eins') : new Response('', { status: 404 }))));
  api = createMemoryApi();
  api.putSync(syncStatus({ peers: [peer()] }));
});
afterEach(async () => {
  cleanup();
  await pass(5000);
  clearLost();
  setLang('de');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'textFile' | 'file';
const NAMES: Record<Kind, string> = { image: 'Bild.png', video: 'Film.mp4', audio: 'Ton.mp3', pdf: 'Plan.pdf', textFile: 'Liste.txt', file: 'Daten.zip' };
const block = (url: string, kind: Kind, id: string = kind): BlockJson => ({ id, type: kind, props: { url, name: NAMES[kind], caption: '' }, children: [] });
/** Ein Anhang, der hier liegt. */
const attach = async (kind: Kind) => (await api.addAttachment(new File([`Inhalt ${kind}`], NAMES[kind]))).url;
const hash = (url: string) => url.slice('attachment:'.length);
const address = (url: string) => api.attachmentUrl(url);
const el = (id: string) => document.querySelector<HTMLElement>(`.wl-editor .bn-block[data-id="${id}"] .bn-block-content`)!;
const media = (id: string) => el(id).querySelector<HTMLElement & { src: string }>('img, video, audio, iframe')!;
const asked = () => api.calls.filter((c) => c.startsWith('attachmentState:')).length;

const KINDS: Kind[] = ['image', 'video', 'audio', 'pdf', 'textFile', 'file'];
/** Hier merkt der Browser selbst, dass etwas fehlt. */
const LOADED: string[] = ['image', 'video', 'audio'];
const SOON = 'Fehlt hier noch.';
const MISSING = 'Diese Datei fehlt auf diesem Gerät.';
const hint = (id: string) => el(id).querySelector('.wl-file__missing')?.textContent ?? '';
const fail = (id: string) => fireEvent.error(media(id));
const load = (id: string) => (media(id) instanceof HTMLImageElement ? fireEvent.load(media(id)) : fireEvent.loadedMetadata(media(id)));
const arrive = async (url: string) => {
  await act(async () => api.testing.attachmentArrived(hash(url)));
  await pass(50);
};
const putPeer = (...peers: Parameters<typeof peer>[0][]) => act(() => api.putSync(syncStatus({ peers: peers.map((x, i) => peer({ deviceId: `dev-${i}`, ...x })) })));

const openWindow = async (id: string) => {
  await import('../editor/Editor');
  render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
  await pass(300);
};
const openApp = async (title: string) => {
  await import('../editor/Editor');
  render(<App api={api} />);
  await pass(100);
  fireEvent.click(screen.getByRole('button', { name: new RegExp(title) }));
  await pass(500);
};

describe.each([
  ['Hauptfenster', openApp],
  ['Notizfenster', (_title: string, id: string) => openWindow(id)],
] as const)('%s', (_name, open) => {
  it('zeigt Anhänge mit ihrer Adresse und öffnet sie', async () => {
    const [pdf, text, image] = [await attach('pdf'), await attach('textFile'), await attach('image')];
    const id = await note(api, [block(pdf, 'pdf'), block(text, 'textFile'), block(image, 'image'), p('a')], 'Mit Dateien');
    await open('Mit Dateien', id);
    expect(media('pdf').getAttribute('src')).toBe(address(pdf));
    expect(media('image').getAttribute('src')).toBe(address(image));
    expect(el('textFile')).toHaveTextContent('Zeile eins');
    fireEvent.click(within(el('pdf')).getByRole('button', { name: 'Öffnen' }));
    await pass(10);
    expect(api.calls).toContain('openAttachment:Plan.pdf');
  });

  it('fehlt die Datei, steht da, was gilt; kommt sie an, lädt nur dieser Block neu', async () => {
    const urls = Object.fromEntries(await Promise.all(KINDS.map(async (k) => [k, await attach(k)]))) as Record<Kind, string>;
    KINDS.forEach((k) => api.testing.attachmentAway(hash(urls[k])));
    const other = (await api.addAttachment(new File(['da'], 'Da.png'))).url;
    const id = await note(api, [p('a', 'Text'), ...KINDS.map((k) => block(urls[k], k)), block(other, 'image', 'da'), p('z')], 'Fehlt');
    await open('Fehlt', id);
    LOADED.forEach(fail);
    await pass(50);
    for (const k of KINDS) expect([k, hint(k)]).toEqual([k, MISSING]);
    expect(hint('da')).toBe('');
    putPeer({ fetchingFiles: true });
    await pass(500);
    for (const k of KINDS) expect([k, hint(k)]).toEqual([k, `${SOON} Gerade werden Dateien von „Mac“ geladen …`]);

    const editor = editorIn();
    editor.cursor('a', 2);
    editor.type('+');
    await pass(3000);
    const before = { heads: (await api.getDocument(id)).heads, doc: JSON.stringify(editor.blocks()), other: media('da').outerHTML };
    const saves = vi.spyOn(api, 'saveDocument');
    for (const k of KINDS) {
      const rest = KINDS.filter((x) => x !== k).map((x) => el(x).innerHTML);
      await arrive(urls[k]);
      if (LOADED.includes(k)) {
        // Erst wenn sie geladen ist, geht der Hinweis: So springt nichts zweimal.
        expect([k, hint(k)]).toEqual([k, expect.stringContaining(SOON)]);
        expect(media(k).getAttribute('src')).toBe(address(urls[k]));
        load(k);
      }
      expect([k, hint(k)]).toEqual([k, '']);
      expect(KINDS.filter((x) => x !== k).map((x) => el(x).innerHTML)).toEqual(rest);
    }
    expect(media('pdf').getAttribute('src')).toBe(address(urls.pdf));
    expect(el('textFile')).toHaveTextContent('Zeile eins');
    expect(within(el('file')).getByRole('button', { name: 'Öffnen' })).toBeEnabled();
    await pass(5000);
    expect(media('da').outerHTML).toBe(before.other);
    // Nichts davon ist eine Änderung an der Notiz.
    expect(JSON.stringify(editor.blocks())).toBe(before.doc);
    expect(saves).not.toHaveBeenCalled();
    expect((await api.getDocument(id)).heads).toEqual(before.heads);
    expect(document.querySelector('.wl-doc__foreign')).toBeNull();
    expect(editor.where()).toEqual({ id: 'a', offset: 3 });
    editor.undo();
    expect(editor.text('a')).toBe('Text');
  });

  it('Bild im Dialog „Auf zwei Geräten geändert“', async () => {
    const [mine, theirs] = [await attach('image'), (await api.addAttachment(new File(['anderes'], 'Bild.png'))).url];
    const id = await note(api, [block(await attach('file'), 'image', 'b'), p('a')], 'Mit Bild');
    await clash(api, id, { b: block(theirs, 'image', 'b') }, { b: block(mine, 'image', 'b') });
    await open('Mit Bild', id);
    fireEvent.click(screen.getByRole('button', { name: /^Ansehen/ }));
    await pass(300);
    expect([...document.querySelectorAll<HTMLImageElement>('.wl-conflict__image')].map((x) => x.getAttribute('src'))).toEqual([address(mine), address(theirs)]);
  });

  it('im Dialog fehlt eine Datei: Hinweis statt Bild, bis sie ankommt', async () => {
    const [mine, theirs] = [await attach('image'), (await api.addAttachment(new File(['anderes'], 'Bild.png'))).url];
    api.testing.attachmentAway(hash(theirs));
    const id = await note(api, [block(await attach('file'), 'image', 'b'), p('a')], 'Mit Bild');
    await clash(api, id, { b: block(theirs, 'image', 'b') }, { b: block(mine, 'image', 'b') });
    await open('Mit Bild', id);
    fireEvent.click(screen.getByRole('button', { name: /^Ansehen/ }));
    await pass(300);
    const dialog = within(screen.getByRole('dialog'));
    const image = () => document.querySelectorAll<HTMLImageElement>('.wl-conflict__image')[1];
    fireEvent.error(image());
    await pass(50);
    expect(dialog.getAllByText(MISSING)).toHaveLength(1);
    expect(image()).not.toBeVisible();
    await arrive(theirs);
    expect(image().getAttribute('src')).toBe(address(theirs));
    fireEvent.load(image());
    expect(dialog.queryByText(MISSING)).toBeNull();
    expect(image()).toBeVisible();
  });
});

/** Ein Bild und eine Dateikarte, deren Dateien fehlen. */
const missing = async (kinds: Kind[] = ['image', 'file']) => {
  const urls = await Promise.all(kinds.map(attach));
  urls.forEach((u) => api.testing.attachmentAway(hash(u)));
  const id = await note(api, [...kinds.map((k, i) => block(urls[i], k)), p('z')]);
  const view = await openNote(api, id);
  kinds.filter((k) => LOADED.includes(k)).forEach(fail);
  await pass(50);
  return { ...view, id, urls };
};

describe('Worte', () => {
  beforeEach(() => {
    render(<App api={api} />); // verbindet die Blöcke
  });
  const loading = 'Gerade werden Dateien von „Mac“ geladen …';
  const loadingAny = 'Gerade werden Dateien von einem anderen Gerät geladen …';
  const away = 'Liegt die Datei auf „Mac“, kommt sie, sobald beide Geräte verbunden sind.';
  const awayAny = 'Liegt sie auf einem anderen Gerät, kommt sie, sobald es verbunden ist.';
  const gone = { connected: false } as const;

  it.each([
    ['verbunden, es lädt nichts', { peers: [peer()] }, ''],
    ['verbunden und lädt', { peers: [peer({ fetchingFiles: true })] }, loading],
    ['nicht verbunden', { peers: [peer(gone)] }, away],
    ['nicht erreichbar', { peers: [peer({ ...gone, problem: 'unreachable' })] }, away],
    ['ohne Namen, lädt', { peers: [peer({ name: '', fetchingFiles: true })] }, loadingAny],
    ['ohne Namen, nicht verbunden', { peers: [peer({ ...gone, name: '' })] }, awayAny],
    ['mehrere, eins lädt', { peers: [peer({ fetchingFiles: true }), peer({ ...gone, deviceId: 'b', name: 'Laptop' })] }, loadingAny],
    ['mehrere, eins ist weg', { peers: [peer(), peer({ ...gone, deviceId: 'b', name: 'Laptop' })] }, awayAny],
    ['mit dem Gerät ruht der Abgleich', { peers: [peer({ ...gone, problem: 'paused', paused: 'x' })] }, ''],
    ['muss neu verbunden werden', { peers: [peer({ ...gone, problem: 'device_id_changed' })] }, ''],
    ['pausiert', { paused: true, running: false, peers: [peer(gone)] }, ''],
    ['ausgeschaltet', { enabled: false, running: false, peers: [peer(gone)] }, ''],
    ['hier entfernt', { removedHere: true, peers: [peer(gone)] }, ''],
  ] as const)('%s', async (_name, status, more) => {
    api.putSync(syncStatus(status as never));
    await missing();
    for (const k of ['image', 'file']) expect(hint(k)).toBe(more ? `${SOON} ${more}` : MISSING);
    expect(within(el('file')).getByRole('button', { name: 'Öffnen' })).toBeDisabled();
    expect(el('image')).toHaveTextContent('Bild.png');
  });

  it.each([
    ['nicht gekoppelt', syncStatus()],
    ['Sync gibt es hier nicht (PROD)', syncStatus({ available: false, enabled: false, running: false, peers: [peer({ connected: false })] })],
    ['Browser', null],
  ])('%s: der Fehler bleibt, wie er war', async (_name, status) => {
    api.putSync(status);
    await missing(['image', 'pdf', 'textFile', 'file']);
    for (const k of ['image', 'pdf', 'textFile', 'file']) expect(hint(k)).toBe('');
    expect(el('image').querySelector('.wl-media--missing')).toBeNull();
    expect(el('textFile')).toHaveTextContent('Vorschau nicht verfügbar.');
    expect(media('pdf').hasAttribute('src')).toBe(true);
    fireEvent.click(within(el('file')).getByRole('button', { name: 'Öffnen' }));
    await pass(10);
    expect(el('file')).toHaveTextContent('Anhang nicht gefunden');
  });

  it('auf Englisch', async () => {
    setLang('en');
    api.putSync(syncStatus({ peers: [peer(gone)] }));
    await missing(['file']);
    expect(hint('file')).toBe('Not here yet. If the file is on “Mac”, it will arrive once both devices are connected.');
  });

  it('folgt der Verbindung, auch bei vielen Meldungen mit wenigen Nachfragen', async () => {
    await missing(['file']);
    putPeer({ fetchingFiles: true });
    await pass(500);
    expect(hint('file')).toContain(loading);
    const before = asked();
    for (let i = 0; i < 50; i++) {
      putPeer(gone);
      await pass(5);
    }
    await pass(500);
    expect(hint('file')).toContain(away);
    expect(asked() - before).toBeLessThanOrEqual(2);
    putPeer();
    await pass(500);
    expect(hint('file')).toBe('');
  });
});

describe('Nachfragen und Ereignisse', () => {
  beforeEach(() => {
    render(<App api={api} />);
  });

  it('was da ist, wird nicht nachgefragt; nur PDF und Karte sehen einmal nach', async () => {
    const urls = await Promise.all(KINDS.map(attach));
    await openNote(api, await note(api, KINDS.map((k, i) => block(urls[i], k))));
    LOADED.forEach(load);
    await pass(50);
    expect(asked()).toBe(2);
    for (const u of urls) await arrive(u);
    putPeer({ fetchingFiles: true });
    await pass(60_000);
    expect(asked()).toBe(2);
  });

  it('ohne Ereignis wird nicht nachgefragt', async () => {
    await missing();
    const before = asked();
    await pass(600_000);
    expect(asked()).toBe(before);
  });

  it('kommt eine andere Datei an, fragt keine nach', async () => {
    await missing();
    const before = asked();
    await arrive(await attach('video'));
    expect(asked()).toBe(before);
  });

  it.each(['image', 'textFile', 'pdf', 'file'] as Kind[])('kommt während des Ladens an: %s', async (kind) => {
    const url = await attach(kind);
    api.testing.attachmentAway(hash(url));
    // Das Laden scheitert, aber bis hier nachgefragt ist, ist sie da.
    let answer = (_: Response) => {};
    vi.mocked(fetch).mockImplementationOnce(() => new Promise((r) => (answer = r)));
    const state = api.attachmentState;
    api.attachmentState = async (h) => {
      const s = await state(h);
      await new Promise((r) => setTimeout(r, 100));
      return s;
    };
    await openNote(api, await note(api, [block(url, kind)]));
    if (kind === 'image') fail('image');
    act(() => api.testing.attachmentArrived(hash(url)));
    answer(new Response('', { status: 404 }));
    await pass(500);
    if (kind === 'image') load('image');
    expect(hint(kind)).toBe('');
    if (kind === 'textFile') expect(el(kind)).toHaveTextContent('Zeile eins');
    else if (kind !== 'file') expect(media(kind).getAttribute('src')).toBe(address(url));
    else expect(within(el(kind)).getByRole('button', { name: 'Öffnen' })).toBeEnabled();
  });

  it('war schon da, bevor der Block erscheint; und zweimal gemeldet lädt sie nur einmal neu', async () => {
    const early = await attach('image');
    api.testing.attachmentAway(hash(early));
    act(() => api.testing.attachmentArrived(hash(early)));
    await openNote(api, await note(api, [block(early, 'image')]));
    expect(media('image').getAttribute('src')).toBe(address(early));
    cleanup();
    render(<App api={api} />);
    const { urls } = await missing(['video']);
    const src = vi.spyOn(HTMLMediaElement.prototype, 'src', 'set');
    await arrive(urls[0]);
    await arrive(urls[0]);
    load('video');
    await arrive(urls[0]);
    expect(src).toHaveBeenCalledTimes(1);
    expect(hint('video')).toBe('');
  });

  it('ist sie da, aber nicht darstellbar, wird es ein zweites Mal versucht und dann nicht mehr', async () => {
    const url = await attach('image');
    await openNote(api, await note(api, [block(url, 'image')]));
    const src = vi.spyOn(HTMLImageElement.prototype, 'src', 'set');
    for (let i = 0; i < 5; i++) {
      fail('image');
      await pass(500);
    }
    expect(src).toHaveBeenCalledTimes(1);
    expect(hint('image')).toBe('');
  });

  it('nach einem Fehlschlag mit einer anderen Adresse, damit der Browser ihn nicht wiederholt', async () => {
    api.attachmentUrl = (u) => u.replace('attachment:', 'weile-file://localhost/');
    const { urls } = await missing(['image', 'pdf']);
    const plain = urls.map((u) => api.attachmentUrl(u));
    expect(media('image').getAttribute('src')).toBe(plain[0]);
    for (const u of urls) await arrive(u);
    expect([media('image'), media('pdf')].map((x) => x.getAttribute('src'))).toEqual(plain.map((u) => `${u}?1`));
  });

  it('viele fehlende Dateien: je Änderung eine Nachfrage für alle', async () => {
    const kinds = [...KINDS, ...KINDS];
    const urls = await Promise.all(kinds.map(async (k, i) => (await api.addAttachment(new File([`${k}${i}`], NAMES[k]))).url));
    urls.forEach((u) => api.testing.attachmentAway(hash(u)));
    await openNote(api, await note(api, kinds.map((k, i) => block(urls[i], k, `b${i}`))));
    kinds.forEach((k, i) => LOADED.includes(k) && fail(`b${i}`));
    await pass(50);
    const before = asked();
    for (let n = 1; n <= 3; n++) {
      putPeer({ connected: n === 2 });
      await pass(500);
      for (const i of kinds.keys()) expect([i, hint(`b${i}`)]).toEqual([i, expect.stringContaining(n === 2 ? MISSING : 'Liegt die Datei auf')]);
      expect(asked() - before).toBe(n);
    }
    // Ist die gefragte Datei inzwischen da, ohne dass es jemand meldete, antwortet die nächste für die übrigen.
    const first = api.calls.filter((c) => c.startsWith('attachmentState:')).at(-1)!.split(':')[1];
    api.attachmentState = ((read) => async (h) => (h === first ? { present: true, source: null, device: null } : read(h)))(api.attachmentState);
    putPeer({ fetchingFiles: true });
    await pass(500);
    for (const i of kinds.keys()) if (hash(urls[i]) !== first) expect([i, hint(`b${i}`)]).toEqual([i, expect.stringContaining('Gerade werden')]);
  });

  it('viele fehlende Dateien: Eine langsame ältere Antwort überschreibt die neuere nicht', async () => {
    await missing(['image', 'file']);
    const read = api.attachmentState;
    let late = () => {};
    api.attachmentState = () => {
      api.attachmentState = read;
      return new Promise((r) => (late = () => r({ present: false, source: 'loading', device: 'Alt' })));
    };
    putPeer({ fetchingFiles: true }); // fragt, die Antwort dauert
    await pass(500);
    putPeer({ connected: false });
    await pass(500);
    for (const id of ['image', 'file']) expect(hint(id)).toContain('Liegt die Datei auf');
    late();
    await pass(50);
    for (const id of ['image', 'file']) expect(hint(id)).toContain('Liegt die Datei auf');
  });

  it('lässt sich nicht nachsehen, steht das PDF da wie sonst', async () => {
    const url = await attach('pdf');
    api.attachmentState = () => Promise.reject(new Error('gesperrt'));
    await openNote(api, await note(api, [block(url, 'pdf')]));
    expect(media('pdf').getAttribute('src')).toBe(address(url));
    expect(hint('pdf')).toBe('');
  });

  it('eine überholte Antwort gilt nicht', async () => {
    const { urls } = await missing(['file']);
    const read = api.attachmentState;
    let late = () => {};
    api.attachmentState = (h) => {
      api.attachmentState = read;
      return new Promise((r) => (late = () => void read(h).then(() => r({ present: false, source: 'away', device: 'Alt' }))));
    };
    await act(async () => api.testing.attachmentArrived(hash(urls[0]))); // fragt, die Antwort dauert
    await arrive(urls[0]);
    expect(hint('file')).toBe('');
    late();
    await pass(50);
    expect(hint('file')).toBe('');
  });

  it('außerhalb der Seite aufgebaut (Kopieren) fragt ein Block nicht nach', async () => {
    const url = await attach('image');
    const { editor } = await openNote(api, await note(api, [p('a')]));
    const before = asked();
    editor().bn.blocksToFullHTML([{ ...block(url, 'image'), props: { ...block(url, 'image').props, showPreview: false } }]);
    await pass(500);
    expect(asked()).toBe(before);
  });

  it('eine geschlossene Notiz hört nicht mehr zu', async () => {
    const { unmount, urls } = await missing(KINDS);
    unmount();
    const before = asked();
    for (const u of urls) await arrive(u);
    putPeer({ fetchingFiles: true });
    await pass(1000);
    expect(asked()).toBe(before);
  });
});
