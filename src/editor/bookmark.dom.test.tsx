// Der echte Editor: eine eingefügte Adresse wird zur Karte, Titel und Beschreibung kommen nach.
import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { linkHost } from '../lib/webLinks';
import { clearLost } from '../lib/pendingSaves';
import { note, openNote, p, pass, stubLayout, type MemoryApi } from '../test/editor';

const URL = 'https://a.example/x';
const PAGE = '<title>Alpha</title><meta name="description" content="Erster">';
const empty = (id: string): BlockJson => ({ ...p(id), content: [] });
const card = (id: string, props = {}): BlockJson => ({ id, type: 'bookmark', props: { url: URL, title: '', description: '', tags: '', ...props }, children: [] });

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  // jsdom kennt es nicht; der Editor braucht es, um gewöhnlich einzufügen.
  vi.stubGlobal('ClipboardEvent', class extends Event {});
  api = createMemoryApi();
  api.pages.set(URL, PAGE);
  linkHost.api = api;
});
afterEach(async () => {
  cleanup();
  await pass(100);
  clearLost();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function open(blocks: BlockJson[]) {
  const id = await note(api, blocks);
  const view = await openNote(api, id);
  await pass(50);
  const paste = (text: string) => {
    const event = new Event('paste', { bubbles: true, cancelable: true });
    Object.assign(event, { clipboardData: { getData: (k: string) => (k === 'text/plain' ? text : ''), types: ['text/plain'], files: [], items: [] } });
    act(() => void view.container.querySelector('.ProseMirror')!.dispatchEvent(event));
  };
  const saved = async () => (await api.getDocument(id)).blocks;
  return { ...view, id, paste, saved };
}

describe('Adresse einfügen', () => {
  it('in einen leeren Absatz: Karte, danach geht es darunter weiter; Titel und Beschreibung folgen', async () => {
    const { editor, paste, saved } = await open([p('a', 'vorher'), empty('b')]);
    const e = editor();
    e.cursor('b');
    paste(`${URL}\n`);
    e.type('weiter');
    await pass(3000);
    const blocks = await saved();
    expect(blocks.map((b) => b.type)).toEqual(['paragraph', 'bookmark', 'paragraph']);
    expect(blocks[1].props).toMatchObject({ url: URL, title: 'Alpha', description: 'Erster' });
    expect(JSON.stringify(blocks[2].content)).toContain('weiter');
    expect(api.calls.filter((c) => c.startsWith('fetchPage'))).toHaveLength(1);
  });

  it('in einen Satz oder mit Text davor: ein gewöhnlicher Link, kein Abruf', async () => {
    const { editor, paste, saved } = await open([p('a', 'siehe ')]);
    editor().cursor('a');
    paste(URL);
    await pass(3000);
    expect((await saved())[0].type).toBe('paragraph');
    expect(await api.listLinks()).toEqual([]);
    expect(api.calls.filter((c) => c.startsWith('fetchPage'))).toEqual([]);
  });

  it('Notiz geschlossen, bevor die Seite da ist: Der Titel kommt trotzdem hinein', async () => {
    let give = (_: string) => {};
    api.pages.set(URL, new Promise((r) => (give = r)));
    const { editor, paste, unmount } = await open([empty('a')]);
    editor().cursor('a');
    paste(URL);
    await pass(20);
    unmount();
    await pass(1000);
    await act(async () => give(PAGE));
    await pass(100);
    expect(await api.listLinks()).toMatchObject([{ url: URL, title: 'Alpha' }]);
  });
});

describe('Karte', () => {
  it('Anzeigen ruft nichts ab; öffnen geht an den Browser', async () => {
    await open([card('l'), p('z')]);
    expect(api.calls.filter((c) => c.startsWith('fetchPage'))).toEqual([]);
    fireEvent.click(screen.getByRole('button', { name: 'a.example' }));
    await pass(10);
    expect(api.calls).toContain(`openLink:${URL}`);
  });

  it('bearbeiten: Titel und Tags, Enter speichert, Esc verwirft', async () => {
    const { saved } = await open([card('l'), p('z')]);
    const form = () => within(screen.getByRole('group', { name: 'Link bearbeiten' }));
    fireEvent.click(screen.getByRole('button', { name: 'selbst eintragen' }));
    fireEvent.change(form().getByLabelText('Titel'), { target: { value: '  Mein   Titel ' } });
    fireEvent.change(form().getByLabelText('Tags'), { target: { value: '#Verein, rust verein' } });
    fireEvent.keyDown(form().getByLabelText('Tags'), { key: 'Enter' });
    await pass(3000);
    expect((await saved())[0].props).toMatchObject({ url: URL, title: 'Mein Titel', tags: 'verein,rust' });
    expect(screen.queryByRole('group', { name: 'Link bearbeiten' })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Weitere Aktionen für „Mein Titel“' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Bearbeiten' }));
    fireEvent.change(form().getByLabelText('Titel'), { target: { value: 'weg' } });
    fireEvent.keyDown(form().getByLabelText('Titel'), { key: 'Escape' });
    await pass(3000);
    expect((await saved())[0].props).toMatchObject({ title: 'Mein Titel' });
  });

  it('in Text umwandeln: verlinkter Titel, Beschreibung, Tags', async () => {
    const { saved } = await open([card('l', { title: 'Alpha', description: 'Erster', tags: 'verein' }), p('z')]);
    fireEvent.click(screen.getByRole('button', { name: 'Weitere Aktionen für „Alpha“' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'In Text umwandeln' }));
    await pass(3000);
    const [b] = await saved();
    expect(b.type).toBe('paragraph');
    expect(b.content).toMatchObject([{ type: 'link', href: URL }, { type: 'text', text: ' – Erster ' }, { type: 'tag', props: { name: 'verein' } }]);
  });

  it('von außen geändert, während die Notiz offen ist: erscheint und bleibt', async () => {
    const { id, container, saved, editor } = await open([card('l'), p('z')]);
    await act(async () => void (await api.editLink(id, 'l', { title: 'Von', tags: ['außen'] })));
    await pass(100);
    expect(container.textContent).toContain('#außen');
    editor().cursor('z');
    editor().type('!');
    await pass(3000);
    expect((await saved())[0].props).toMatchObject({ title: 'Von', tags: 'außen' });
  });
});
