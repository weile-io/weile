// Zufällige Abläufe auf der Personenseite: Jede Eingabe ist am Ende zu sehen, gespeichert, wählbar oder kopierbar, nichts von
// dort verschwindet still, und in Ruhe zeigen Seite und Bibliothek dasselbe.
import { act, cleanup } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import { clearLost, unsavedTexts } from '../lib/pendingSaves';
import { completePerson, personData } from '../lib/people';
import { pass } from '../test/editor';
import { field, focus, openPerson, type } from '../test/person';
import { random } from '../test/random';

const SEEDS = Number(import.meta.env.VITE_SEEDS ?? 40);
const FIRST = Number(import.meta.env.VITE_SEED ?? 1);
const FIELDS = { Vorname: 'firstName', Firma: 'company', Notiz: 'note' } as const;
const NAMES = Object.keys(FIELDS) as (keyof typeof FIELDS)[];

beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  cleanup();
  clearLost();
  vi.useRealTimers();
});

const settle = () => act(async () => {});

async function run(seed: number) {
  const r = random(seed);
  const api = createMemoryApi();
  const { id } = await api.createPerson(completePerson({ firstName: 'a', company: 'b', note: 'c', phones: [{ label: 'Mobil', value: 'd' }] }));
  const log: string[] = [];
  let failing = seed % 2 === 0;
  const update = api.updatePerson;
  api.updatePerson = async (...args) => {
    if (!args[2]) return update(...args);
    if (r.below(2)) await new Promise((go) => setTimeout(go, r.below(2000)));
    if (failing && r.below(3) === 0) throw new Error('voll');
    return update(...args);
  };
  // Je Feld das zuletzt Getippte und das zuletzt von dort Gekommene, bis jemand es sah und selbst darüber schrieb.
  const typed = new Map<string, string>();
  const arrived = new Map<string, string>();
  const kept = () => JSON.stringify([api.testing.conflicts, unsavedTexts()]);
  const why = () => `Seed ${seed}\n${log.join('\n')}`;
  let view = await openPerson(api, id);

  for (let i = 0; i < 24; i++) {
    const name = NAMES[r.below(NAMES.length)];
    const kind = r.below(12);
    if (kind < 5) {
      const token = `<h${i}>`;
      if (field(name).value === arrived.get(name)) arrived.delete(name);
      typed.set(name, token);
      type(name, token);
      await settle();
      log.push(`hier ${name} ${token}`);
    } else if (kind < 8) {
      const token = `<d${i}>`;
      const p = await api.getPerson(id);
      const before = personData(p);
      if (before[FIELDS[name]] === typed.get(name)) typed.delete(name); // gespeichert und dort gesehen
      arrived.set(name, token);
      // Mit Ausgangsstand: Kommt gerade eine Speicherung von hier dazwischen, überschreibt das keine anderen Felder.
      await act(async () => {
        await update(id, { ...before, [FIELDS[name]]: token }, { before, heads: p.heads });
        if (r.below(4)) api.emit('documents-changed');
      });
      log.push(`dort ${name} ${token}`);
    } else if (kind === 8) {
      focus(name);
      await settle();
    } else if (kind === 9) {
      log.push('weg und zurück');
      view.unmount();
      if (r.below(2)) await pass(r.below(3000));
      view = await openPerson(api, id);
      await pass(6000);
    } else {
      const ms = r.below(2500);
      log.push(`${ms} ms`);
      await pass(ms);
    }
  }
  failing = false;
  type('Position', 'Ende');
  await settle();
  await act(async () => api.emit('documents-changed'));
  await pass(15_000);

  const now = personData(await api.getPerson(id));
  for (const name of NAMES) {
    expect(field(name).value, why()).toBe(now[FIELDS[name]]);
    for (const token of [typed.get(name), arrived.get(name)]) if (token) expect(now[FIELDS[name]] + kept(), `${token} fehlt\n${why()}`).toContain(token);
  }
}

it(`${SEEDS} zufällige Abläufe`, async () => {
  for (let seed = FIRST; seed < FIRST + SEEDS; seed++) {
    await run(seed);
    cleanup();
    await pass(5000);
    clearLost();
  }
}, 600_000);
