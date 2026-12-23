// Zufällige Abläufe im echten Editor: Jede Eingabe ist am Ende zu sehen, gespeichert oder wählbar, „Rückgängig“ nimmt nichts
// Fremdes mit, und in Ruhe zeigen Editor und Bibliothek dasselbe.
import { act, cleanup } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { clearLost, markSaved, saveState, unsavedTexts } from '../lib/pendingSaves';
import { random } from '../test/random';
import { asShown } from './adopt';
import { foreign, note, openNote, p, pass, stubLayout, task, textOf } from '../test/editor';

const SEEDS = Number(import.meta.env.VITE_SEEDS ?? 40);
const FIRST = Number(import.meta.env.VITE_SEED ?? 1);

beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
});
afterEach(() => {
  cleanup();
  clearLost();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const flat = (blocks: BlockJson[]): BlockJson[] => blocks.flatMap((b) => [b, ...flat(b.children ?? [])]);
const tokens = (blocks: BlockJson[]) => new Set(flat(blocks).flatMap((b) => textOf(b).match(/<\w+>/g) ?? []));

async function run(seed: number) {
  const r = random(seed);
  const api = createMemoryApi();
  const id = await note(api, [p('a'), task('b'), p('c', 'c', p('d')), p('e')]);
  // Speichern dauert verschieden lange.
  const save = api.saveDocument;
  // Bei jedem zweiten Ablauf scheitert ein Drittel der Speicherungen, bis er zur Ruhe kommt.
  const luck = random(seed + 1_000_000);
  let failing = seed % 2 === 0;
  api.saveDocument = async (...args) => {
    if (failing && luck.below(3) === 0) api.testing.failNextSave();
    if (r.below(3) === 0) await new Promise((go) => setTimeout(go, r.below(2500)));
    return save(...args);
  };
  let view = await openNote(api, id);
  const log: string[] = [];
  const excused = new Set<string>();
  const typed = new Set<string>();
  const arrived = new Set<string>();
  let count = 0;
  const why = () => `Seed ${seed}\n${log.join('\n')}`;
  const pick = <T,>(list: T[]) => list[r.below(list.length)];

  for (let i = 0; i < 24; i++) {
    const e = view.editor();
    const all = flat(e.blocks());
    const any = pick(all).id;
    const kind = r.below(19);
    if (kind < 4) {
      const token = `<h${count++}>`;
      typed.add(token);
      const back = r.below(2) ? 0 : r.below(e.text(any).length + 1);
      // Nicht mitten in ein anderes Stück: Sonst fände es der Test nicht wieder.
      const at = e.text(any).length - back;
      const cut = [...e.text(any).matchAll(/<\w+>/g)].some((m) => m.index < at && at < m.index + m[0].length);
      log.push(`tippt ${token} in ${any}`);
      e.cursor(any, cut ? 0 : back);
      for (const c of token) e.type(c);
    } else if (kind === 4) {
      const token = `<h${count++}>`;
      typed.add(token);
      log.push(`fügt ${token} nach ${any} ein`);
      e.act((bn) => bn.insertBlocks([p(`n${count}`, token)], any, 'after'));
    } else if (kind === 5 && all.length > 2) {
      log.push(`löscht ${any}`);
      tokens([e.bn.getBlock(any)]).forEach((t) => excused.add(t));
      e.act((bn) => bn.removeBlocks([any]));
    } else if (kind === 6 || kind === 15) {
      const before = tokens(e.blocks());
      if (kind === 6) e.undo();
      else e.redo();
      const after = tokens(e.blocks());
      const lost = [...before].filter((t) => !after.has(t));
      log.push(`${kind === 6 ? 'rückgängig' : 'wiederholen'}: ${lost.join(' ')}`);
      // Hier selbst gelöscht: „Wiederholen“ löscht es wieder.
      expect(lost.filter((t) => t.startsWith('<d') && !excused.has(t)), why()).toEqual([]);
      lost.forEach((t) => excused.add(t));
    } else if (kind === 7) {
      const list = flat((await api.getDocument(id)).blocks).filter((b) => b.type === 'checkListItem');
      if (!list.length) continue;
      const checked = !list[0].props!.checked;
      log.push(`Liste: ${list[0].id} ${checked}`);
      await act(async () => void (await api.setTaskChecked(id, list[0].id, checked)));
    } else if (kind > 15) {
      const key = ['Enter', 'Backspace', 'Tab'][kind - 16];
      const shiftKey = key === 'Tab' && r.below(2) === 0;
      // Enter teilt vorn, hinten oder zwischen zwei Stücken; Backspace vorn verbindet mit dem Block davor.
      const ends = [0, ...[...e.text(any).matchAll(/<\w+>/g)].map((m) => e.text(any).length - m.index), e.text(any).length];
      e.cursor(any, key === 'Backspace' ? e.text(any).length : pick(ends));
      const before = tokens(e.blocks());
      e.key(key, { shiftKey });
      log.push(`${shiftKey ? 'Umschalt+' : ''}${key} in ${any}`);
      const after = tokens(e.blocks());
      expect([...before].filter((t) => !after.has(t)), why()).toEqual([]);
    } else if (kind === 13) {
      const block = e.bn.getBlock(any);
      if (block.type !== 'checkListItem') continue;
      log.push(`hakt ${any} ${!block.props.checked}`);
      e.act((bn) => bn.updateBlock(any, { props: { checked: !block.props.checked } }));
    } else if (kind === 14) {
      log.push(`verschiebt ${any}`);
      e.act((bn) => (r.below(2) ? bn.moveBlocksUp(any) : bn.moveBlocksDown(any)));
    } else if (kind === 8) {
      log.push('nächste Speicherung scheitert');
      api.testing.failNextSave();
    } else if (kind === 9) {
      log.push('verlässt die Notiz und kommt wieder');
      view.unmount();
      await pass(6000);
      unsavedTexts().forEach((u) => (u.text.match(/<\w+>/g) ?? []).forEach((t) => excused.add(t)));
      view = await openNote(api, id);
    } else {
      const token = `<d${count++}>`;
      await foreign(api, id, (blocks) => {
        const there = flat(blocks);
        const what = there.length ? r.below(5) : 0;
        log.push(`dort: ${['neu', 'schreibt', 'schreibt', 'löscht', 'sortiert'][what]} ${token}`);
        if (what === 0) blocks.splice(r.below(blocks.length + 1), 0, p(`d${count}`, token));
        else if (what < 3) {
          const b = pick(there);
          const text = textOf(b);
          const at = r.below(2) ? text.length : 0;
          b.content = [{ type: 'text', text: text.slice(0, at) + token + text.slice(at), styles: {} }];
        } else if (what === 3) tokens(blocks.splice(r.below(blocks.length), 1)).forEach((t) => excused.add(t));
        else blocks.push(...blocks.splice(r.below(blocks.length), 1));
        if (what < 3) arrived.add(token);
      });
    }
    if (r.below(2)) await pass(r.below(2200));
  }

  // Zur Ruhe kommen: Nach einem Fehler speichert erst die nächste Eingabe wieder.
  await pass(8000);
  failing = false;
  const e = view.editor();
  for (let i = 0; i < 2; i++) {
    e.cursor(e.ids()[0]);
    e.type('.');
    await pass(8000);
  }
  const { blocks } = await api.getDocument(id);
  const shown = e.blocks();
  // Der leere Absatz einer leeren Notiz steht nur im Editor.
  // Nach dem Zusammenführen kann ein Absatz ein `checked` haben, das BlockNote nicht zeigt.
  expect(asShown(e.bn, blocks, []), why()).toEqual(shown);
  expect(saveState(), why()).toBe('saved');
  const there = tokens([...blocks, ...api.testing.conflicts.map((c) => ({ content: Array.isArray(c.value) ? c.value : [] }) as unknown as BlockJson)]);
  expect([...typed, ...arrived].filter((t) => !there.has(t) && !excused.has(t)), why()).toEqual([]);
  view.unmount();
  await pass(100);
  markSaved(`doc:${id}`);
}

it('Eingaben gehen nicht verloren, und in Ruhe stimmt alles überein', { timeout: 120_000 + SEEDS * 1000 }, async () => {
  for (let seed = FIRST; seed < FIRST + SEEDS; seed++) await run(seed);
});
