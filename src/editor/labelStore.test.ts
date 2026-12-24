import { describe, expect, it } from 'vitest';
import { createLabelStore } from './labelStore';

/** Ein Speicher, dessen Ladevorgänge erst auf Zuruf antworten; alles in `shown` wird gezeigt, wie es React nach jeder Änderung täte. */
function world(shown: string[]) {
  const store = createLabelStore<{ id: string; name: string }>((m) => m.name);
  const names = new Map(shown.map((id) => [id, `${id}-0`]));
  const running: { id: string; go: () => void }[] = [];
  let loads = 0;
  store.setLoader((id) => {
    loads++;
    const name = names.get(id)!;
    return new Promise((ok) => running.push({ id, go: () => ok({ id, name }) }));
  });
  const draw = () => shown.forEach((id) => store.label(id));
  store.subscribe(draw);
  draw();
  return {
    store,
    running,
    loads: () => loads,
    rename: (id: string, name: string) => void names.set(id, name),
    answer: async () => {
      running.splice(0).forEach((r) => r.go());
      await new Promise((r) => setTimeout(r));
    },
  };
}

describe('Namen nachladen', () => {
  it('viele Meldungen auf einmal: je Eintrag läuft ein Laden, danach höchstens noch eines', async () => {
    const ids = Array.from({ length: 100 }, (_, i) => `n${i}`);
    const w = world(ids);
    await w.answer();
    expect(w.loads()).toBe(100);
    for (let i = 1; i <= 20; i++) {
      ids.forEach((id) => w.rename(id, `${id}-${i}`));
      w.store.outdate();
    }
    expect(w.loads()).toBe(200);
    expect(w.store.label('n0')).toBe('n0-0');
    await w.answer();
    expect(w.loads()).toBe(300);
    await w.answer();
    expect(ids.map((id) => w.store.label(id))).toEqual(ids.map((id) => `${id}-20`));
    expect(w.loads()).toBe(300);
    expect(w.running).toHaveLength(0);
  });

  it('auch vor dem ersten Namen; ein gemerkter Name beendet das Warten', async () => {
    const w = world(['a']);
    w.rename('a', 'neu');
    w.store.outdate('a');
    w.store.outdate('a');
    expect(w.loads()).toBe(1);
    await w.answer();
    await w.answer();
    expect(w.store.label('a')).toBe('neu');
    expect(w.loads()).toBe(2);
    w.store.outdate('a');
    w.store.outdate('a');
    w.store.remember([{ id: 'a', name: 'gemerkt' }]);
    await w.answer();
    expect(w.store.label('a')).toBe('gemerkt');
    expect(w.loads()).toBe(3);
  });
});
