import { expect, test, type Locator, type Page } from '@playwright/test';
import type { MemoryApiExtras } from '../src/api/memory';
import type { WeileApi } from '../src/api/types';
import { syncStatus } from '../src/test/sync';

// Kein horizontaler Überlauf in schmalen Fenstern, in beiden Sprachen (englische Texte sind
// anders lang). Die Vorschau folgt der Browsersprache (F24).
// 400 und 680 px: Topbar brach nicht um. 720 px: Editor-Rand (-54 px) ragte über den Dokument-Rand hinaus.
const widths = [400, 680, 720];

const labels = {
  'de-DE': {
    more: 'Weitere Aktionen',
    trash: 'Papierkorb',
    people: 'Personen',
    topics: 'Themen',
    addAddress: '+ Adresse',
    street: 'Adresse 1: Straße',
    tasks: 'Aufgaben',
    board: 'Board',
    open: 'Offen',
    graph: 'Graph',
    choose: 'Fassung wählen',
    view: 'Ansehen',
    decide: 'Zu entscheiden',
    next: 'Weiter',
  },
  'en-US': {
    more: 'More actions',
    trash: 'Trash',
    people: 'People',
    topics: 'Topics',
    addAddress: '+ Address',
    street: 'Address 1: Street',
    tasks: 'Tasks',
    board: 'Board',
    open: 'Open',
    graph: 'Graph',
    choose: 'Choose version',
    view: 'View',
    decide: 'To decide',
    next: 'Continue',
  },
};

/** Breite der Seite und – falls sie überläuft – die Elemente, die über den rechten Rand ragen. */
async function overflow(page: Page) {
  return page.evaluate(() => {
    const de = document.documentElement;
    const vw = de.clientWidth;
    const culprits = [...document.querySelectorAll('body *')]
      .filter((e) => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && r.right > vw + 0.5;
      })
      .slice(0, 5)
      .map((e) => `${e.tagName.toLowerCase()}.${[...e.classList].join('.')} (right=${Math.round(e.getBoundingClientRect().right)})`);
    return { scrollWidth: de.scrollWidth, clientWidth: vw, culprits };
  });
}

/**
 * Klick in den Editor und warten, bis der Cursor dort steht. Am Zeilenanfang setzt ProseMirror ihn
 * erst ~20–30 ms nach dem Klick (gemessen unter Last); Playwright tippt schneller, und Tasten ohne
 * Cursor verwirft der Editor. Ein Mensch tippt so schnell nach einem Klick nicht.
 */
async function clickIntoEditor(page: Page, target: Locator, position?: { x: number; y: number }) {
  await target.click(position ? { position } : undefined);
  await page.waitForFunction(() => {
    const a = getSelection()?.anchorNode;
    const el = a?.nodeType === Node.TEXT_NODE ? a.parentElement : (a as Element | null | undefined);
    return !!el?.closest('.bn-editor');
  });
}

async function expectNoOverflow(page: Page) {
  const r = await overflow(page);
  expect(r.scrollWidth, `überläuft: ${r.culprits.join(', ')}`).toBeLessThanOrEqual(r.clientWidth);
}

for (const [locale, l] of Object.entries(labels)) for (const width of widths) {
  test.describe(`${locale} ${width} px`, () => {
    test.use({ viewport: { width, height: 800 }, locale });

    test.beforeEach(async ({ page }) => {
      await page.goto('/');
      await expect(page.getByText('Architektur Weile').first()).toBeVisible();
    });

    test('Timeline', async ({ page }) => {
      await expectNoOverflow(page);
    });

    test('Menü der Kopfleiste', async ({ page }) => {
      await page.getByRole('button', { name: l.more, exact: true }).click();
      await expect(page.getByRole('menu')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Dokument mit Seitenleiste', async ({ page }) => {
      await page.getByText('Architektur Weile').first().click();
      await expect(page.locator('.wl-editor .bn-editor')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Papierkorb', async ({ page }) => {
      await page.getByRole('button', { name: l.more, exact: true }).click();
      await page.getByRole('menuitem', { name: l.trash }).click();
      await expect(page.getByRole('heading', { name: l.trash })).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Personenliste', async ({ page }) => {
      await page.getByRole('button', { name: l.people, exact: true }).click();
      await expect(page.getByText('Anna Berger')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Themenliste und Thema mit Seitenleiste', async ({ page }) => {
      await page.getByRole('button', { name: l.topics, exact: true }).click();
      await expect(page.getByRole('heading', { name: l.topics })).toBeVisible();
      await expectNoOverflow(page);
      await page.getByText('Wattturnier', { exact: true }).click();
      await expect(page.locator('.wl-kind')).toBeVisible();
      await expect(page.locator('.wl-editor .bn-editor')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Aufgaben als Board', async ({ page }) => {
      await page.getByRole('button', { name: l.tasks, exact: true }).click();
      await page.getByRole('button', { name: l.board, exact: true }).click();
      await expect(page.getByRole('region', { name: l.open, exact: true })).toBeVisible();
      // Schmal stehen die Spalten unter- statt nebeneinander.
      await expectNoOverflow(page);
    });

    test('Graph', async ({ page }) => {
      await page.getByRole('button', { name: l.graph, exact: true }).click();
      await expect(page.locator('.wl-graphview canvas')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Konflikte: Liste, Notiz, Person und Dialog', async ({ page }) => {
      await page.evaluate(async (status) => {
        const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
        const { clash, titleClash, personClash } = await import(/* @vite-ignore */ `${location.origin}/src/test/conflicts.ts`);
        const block = (text: string) => ({ id: 'a', type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] }) as never;
        const { id } = await api.createDocument('Europe/Berlin');
        await api.saveDocument(id, [block('kurz')]);
        const long = 'Donaudampfschifffahrtsgesellschaftskapitänsmützenabzeichenverleihungsurkundenfälschung';
        await clash(api, id, { a: block(long) }, { a: block(`${long} hier`) }, 'Ein Gerät mit einem sehr langen Namen im Arbeitszimmer');
        await titleClash(api, id, `Titel ${long}`, `Titel ${long} hier`);
        await personClash(api, { company: long, phones: [{ label: 'Mobil', value: long }] }, { company: 'Hier', phones: [{ label: 'Mobil', value: '2' }] });
        api.emit('documents-changed');
        api.putSync(status);
      }, syncStatus());
      const list = page.getByRole('region', { name: l.decide });
      const sync = async () => {
        await page.getByRole('button', { name: l.more, exact: true }).click();
        await page.getByRole('menuitem', { name: 'Sync' }).click();
        await expect(list).toBeVisible();
      };
      await sync();
      await expectNoOverflow(page);
      await list.getByRole('button', { name: /Donau/ }).first().click();
      await expect(page.getByRole('button', { name: new RegExp(`^${l.view}`) })).toBeVisible();
      await expectNoOverflow(page);
      await page.getByRole('button', { name: new RegExp(`^${l.view}`) }).click();
      const dialog = page.getByRole('dialog');
      const fits = async () => {
        await expectNoOverflow(page);
        expect(await dialog.evaluate((d) => d.scrollWidth - d.clientWidth)).toBeLessThanOrEqual(0);
      };
      await fits();
      await dialog.getByRole('button', { name: l.next, exact: true }).click();
      await fits();
      await page.keyboard.press('Escape');
      await sync();
      await list.getByRole('list', { name: 'Anna Berger' }).getByRole('button').last().click();
      await expect(page.getByText(l.choose, { exact: true }).first()).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Personenseite mit Adresse', async ({ page }) => {
      await page.getByRole('button', { name: l.people, exact: true }).click();
      await page.getByText('Anna Berger').click();
      await page.getByRole('button', { name: l.addAddress }).click();
      await expect(page.getByLabel(l.street)).toBeVisible();
      await expectNoOverflow(page);
    });
  });
}

test.describe('Konflikte', () => {
  test.use({ locale: 'de-DE' });
  for (const width of [1200, 400])
    test(`${width} px: Text und Angaben stehen mit und ohne Zeile an derselben Stelle`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      await page.goto('/');
      await page.waitForFunction(() => '__weileApi' in window);
      await page.evaluate(async (status) => {
        const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
        const { clash, personClash } = await import(/* @vite-ignore */ `${location.origin}/src/test/conflicts.ts`);
        const block = (id: string, text: string) => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] }) as never;
        const all = (text: string) => Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`b${i}`, block(`b${i}`, text)]));
        const { id } = await api.createDocument('Europe/Berlin');
        await api.setTitle(id, 'Zelten');
        await api.saveDocument(id, Object.values(all('kurz')));
        await clash(api, id, all('dort'), all('hier'));
        await personClash(api, { company: 'Dort', note: 'Dort' }, { company: 'Hier', note: 'Hier' });
        api.emit('documents-changed');
        api.putSync(status);
      }, syncStatus());
      const line = page.locator('.wl-conflicts');
      for (const [name, frame, inside] of [
        ['Zelten', '.wl-doc', '.bn-editor'],
        ['Anna Berger', '.wl-person-page', '[data-field="company"]'],
      ]) {
        await page.getByRole('button', { name: 'Weitere Aktionen', exact: true }).click();
        await page.getByRole('menuitem', { name: 'Sync' }).click();
        await page.getByRole('list', { name }).getByRole('button').first().click();
        await expect(line).toBeVisible();
        await expect(page.locator(inside)).toBeVisible();
        const place = () => page.evaluate(([a, b]) => document.querySelector(b)!.getBoundingClientRect().top - document.querySelector(a)!.getBoundingClientRect().top, [frame, inside]);
        const sizes = await line.locator('span').evaluateAll((spans) => spans.map((s) => s.getBoundingClientRect().width > 1));
        const before = await place();
        // Entschieden, ohne dass sich der Text ändert: Zeile und Knöpfe sind weg.
        await page.evaluate(async () => {
          const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
          const { title } = (await api.syncConflicts())[0];
          for (const v of await api.syncConflicts()) if (v.title === title) await api.syncResolveConflict(v, v.conflict.winnerUid);
          api.emit('documents-changed');
        });
        await expect(line).toHaveCount(0);
        expect(await place()).toBe(before);
        // Zahl und Satz, „Ansehen“, kurze Form.
        expect(sizes).toEqual(width === 1200 ? [true, true, false] : [false, false, true]);
      }
    });
});

/** Dicht genug für jede Breite, bei der Beschriftungen wechseln; ab 901 px stehen zwei Notizen nebeneinander. */
const barWidths = [...Array.from({ length: 46 }, (_, i) => 400 + i * 20), 701, 901, 915].sort((a, b) => a - b);

test.describe('Kopfzeile: gleich hoch, egal was in ihr kommt und geht', () => {
  for (const [locale, failed] of [
    ['de-DE', 'Nicht gespeichert – erneut versuchen'],
    ['en-US', 'Not saved – try again'],
  ] as const)
    test.describe(locale, () => {
      test.use({ locale });
      for (const surface of ['Notiz', 'zwei Notizen', 'Person'])
        test(surface, async ({ page }) => {
          test.setTimeout(120_000);
          await page.goto('/');
          await page.waitForFunction(() => '__weileApi' in window);
          const ids = await page.evaluate(async (status) => {
            const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
            (api as { windowsSupported: boolean }).windowsSupported = true; // wie in der Desktop-App: ein Knopf mehr
            const block = (text: string) => ({ id: 'a', type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] }) as never;
            const made = [];
            for (const name of ['Links', 'Rechts']) {
              const { id } = await api.createDocument('Europe/Berlin');
              await api.setTitle(id, name);
              await api.saveDocument(id, [block('kurz')]);
              made.push(id);
            }
            const { completePerson } = await import(/* @vite-ignore */ `${location.origin}/src/lib/people.ts`);
            const person = await api.createPerson(completePerson({ firstName: 'Annemarie', lastName: 'Sondermann-Kleinschmidt' }));
            api.putSync(status); // ohne Zustand des Abgleichs gibt es keine Fragen
            api.emit('documents-changed');
            return { docs: made, person: person.id };
          }, syncStatus());
          const targets = surface === 'Person' ? [ids.person] : surface === 'Notiz' ? [ids.docs[0]] : ids.docs;
          const kind = surface === 'Person' ? 'person' : 'document';
          if (surface === 'Person') await page.getByRole('button', { name: labels[locale].people, exact: true }).click();
          await page.getByText(surface === 'Person' ? 'Annemarie Sondermann-Kleinschmidt' : 'Links', { exact: true }).first().click();
          if (surface === 'zwei Notizen') await page.locator('.wl-sidebar .wl-card__head', { hasText: 'Rechts' }).first().click({ modifiers: ['Control'] });
          const bars = page.locator(surface === 'Person' ? '.wl-person-page__head' : '.wl-doc__toolbar');
          await expect(bars).toHaveCount(targets.length);

          /** Je Breite die Höhe jeder Zeile; prüft, dass nichts übersteht oder sich überdeckt. */
          const measure = async (state: string) => {
            const all: Record<string, number[]> = {};
            for (const width of barWidths) {
              await page.setViewportSize({ width, height: 800 });
              const found = await bars.evaluateAll((els) =>
                els.map((bar) => {
                  const box = bar.getBoundingClientRect();
                  const shown = [...bar.querySelectorAll('button, h1')].map((e) => e.getBoundingClientRect()).filter((b) => b.width > 0).sort((a, b) => a.left - b.left);
                  const bad = shown.filter((b, i) => b.right > box.right + 0.5 || b.left < box.left - 0.5 || (i > 0 && b.left < shown[i - 1].right - 0.5)).length;
                  return { height: box.height, bad };
                }),
              );
              expect([state, width, ...found.map((f) => f.bad)]).toEqual([state, width, ...found.map(() => 0)]);
              all[width] = found.map((f) => f.height);
            }
            return all;
          };
          const set = async (what: 'question' | 'conflict' | 'none' | 'hint') => {
            await page.evaluate(
              async ([kind, what, ...ids]) => {
                const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
                const { clash, titleClash, personClash } = await import(/* @vite-ignore */ `${location.origin}/src/test/conflicts.ts`);
                const block = (text: string) => ({ id: 'a', type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] }) as never;
                for (const id of ids) {
                  if (what === 'question') api.testing.foreignPurge({ kind, id } as never, { device: 'Laptop' });
                  if (what === 'none') api.testing.decidedThere(id, true);
                  if (what === 'conflict' && kind === 'document') {
                    const n = Math.random();
                    await clash(api, id, { a: block(`dort ${n}`) }, { a: block(`hier ${n}`) });
                    await titleClash(api, id, `Dort ${n}`, `Hier ${n}`);
                  }
                  if (what === 'conflict' && kind === 'person') await personClash(api, { company: `Dort ${Math.random()}` }, { company: `Hier ${Math.random()}` }, undefined, id);
                  if (what === 'hint' && kind === 'document') api.testing.foreignTitle(id, `Neu ${Math.random()}`, 'Ein Gerät mit langem Namen');
                  if (what === 'hint' && kind === 'person') api.testing.foreignPerson(id, { company: `Neu ${Math.random()}` }, 'Ein Gerät mit langem Namen');
                }
                api.emit('documents-changed');
                api.emit('sync-changed');
              },
              [kind, what, ...targets],
            );
          };
          /** Das Menü der Zeile steht ganz im Fenster, auch in der linken Spalte. */
          const menusFit = async () => {
            for (const width of [400, 901, 1300]) {
              await page.setViewportSize({ width, height: 800 });
              for (const both of await page.locator('.wl-conflicts [aria-haspopup]').all()) {
                await both.click();
                await page.locator('.wl-conflicts [role=menuitem]').last().scrollIntoViewIfNeeded();
                const box = (await page.locator('.wl-conflicts [role=menu]').boundingBox())!;
                expect([width, box.x >= 0, box.x + box.width <= width]).toEqual([width, true, true]);
                const hit = await page.locator('.wl-conflicts [role=menuitem]').evaluateAll((items) => items.every((item) => { const b = item.getBoundingClientRect(); return [b.left + 3, b.right - 3].every((x) => item.contains(document.elementFromPoint(x, b.top + b.height / 2))); }));
                expect([width, hit]).toEqual([width, true]);
                await page.keyboard.press('Escape');
              }
            }
          };
          const count = (n: number) => expect(page.locator('.wl-conflicts')).toHaveCount(n);
          const plain = await measure('ohne'); // zuletzt 1300 px: Da ist Platz für die Beschriftungen
          if (surface === 'Notiz') expect(await bars.locator('.wl-tool span, .wl-save span').evaluateAll((all) => all.filter((x) => x.clientWidth < 20 || x.scrollWidth > x.clientWidth).length)).toBe(0);
          const same = async (state: string) => expect(await measure(state)).toEqual(plain);
          await set('question');
          await count(targets.length);
          await same('Frage');
          await set('conflict');
          await expect(page.locator('.wl-conflicts [aria-haspopup]')).toHaveCount(targets.length);
          await same('beides');
          await page.locator('.wl-notice--float button').last().click(); // sie liegt unten über der Ansicht
          await menusFit();
          await set('none');
          await count(0);
          await set('conflict');
          await count(targets.length);
          await same('Konflikt');
          await set('none');
          await count(0);
          await set('hint');
          await expect(page.locator('.wl-doc__foreign .wl-notice').first()).toBeVisible();
          await same('Hinweis');
          if (surface === 'Person') return;
          // Eine weitere Notiz zum selben Termin, allein und zusammen mit einem Konflikt.
          await page.evaluate(async (docs) => {
            const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
            const { id } = await api.createDocument('Europe/Berlin');
            await api.setTitle(id, 'Protokoll der gemeinsamen Planung für das nächste Vierteljahr mit allen Beteiligten');
            for (const [i, doc] of docs.entries()) for (const x of [doc, id]) await api.linkEventNote('k', 'u', i, x);
          }, targets);
          await count(targets.length);
          await same('Termin');
          await menusFit();
          await set('conflict');
          await expect(page.locator('.wl-conflicts--calm')).toHaveCount(0);
          await same('Termin und Konflikt');
          await menusFit();
          await set('none');
          await expect(page.locator('.wl-conflicts--calm')).toHaveCount(targets.length);
          // Der längste Text am Speichern-Knopf, und dazu eine Frage.
          await page.evaluate(() => {
            const api = (window as unknown as { __weileApi: WeileApi }).__weileApi;
            api.saveDocument = () => Promise.reject(new Error('voll'));
          });
          await page.locator('.wl-editor .bn-inline-content').first().click();
          await page.keyboard.type('x');
          await expect(page.locator('.wl-save').first()).toContainText(failed);
          await same('nicht gespeichert');
          await set('question');
          await count(targets.length);
          await same('nicht gespeichert, Frage');
        });
    });
});

test.describe('Schwebende Meldung zu Löschfragen', () => {
  test.use({ locale: 'de-DE' });
  type Win = { __weileApi: WeileApi & MemoryApiExtras };

  /** Eine lange Notiz und eine zweite, zu der gleich eine Löschfrage kommt. */
  const start = async (page: Page) => {
    await page.goto('/');
    await page.waitForFunction(() => '__weileApi' in window);
    const ids = await page.evaluate(async (status) => {
      const api = (window as unknown as Win).__weileApi;
      const made = [];
      for (const name of ['Lang', 'Zelten']) {
        const { id } = await api.createDocument('Europe/Berlin');
        await api.setTitle(id, name);
        await api.saveDocument(id, Array.from({ length: 40 }, (_, i) => ({ id: `${name}-${i}`, type: 'paragraph', props: {}, content: [{ type: 'text', text: `Absatz ${i}`, styles: {} }], children: [] })) as never);
        made.push(id);
      }
      api.putSync(status);
      api.emit('documents-changed');
      return made;
    }, syncStatus());
    return ids;
  };
  const ask = async (page: Page, id: string) => {
    await page.evaluate((id) => (window as unknown as Win).__weileApi.testing.foreignPurge({ kind: 'document', id }, { device: 'Laptop' }), id);
    await expect(page.locator('.wl-notice--float')).toBeVisible();
  };
  /** Platz zwischen der Zeile mit dem Cursor und der Meldung. */
  const room = (page: Page) =>
    page.evaluate(() => {
      const { focusNode: node, focusOffset } = getSelection()!;
      const range = document.createRange();
      range.setStart(node!, focusOffset);
      const caret = [...range.getClientRects()].at(-1) ?? (node instanceof Element ? node : node!.parentElement!).getBoundingClientRect();
      return { above: document.querySelector('.wl-notice--float')!.getBoundingClientRect().top - caret.bottom, top: caret.top };
    });

  for (const [width, side] of [[1200, false], [800, false], [420, false], [1200, true]] as const)
    test(`verdeckt nie die Zeile mit dem Cursor: ${width} px${side ? ', zwei Notizen' : ''}`, async ({ page }) => {
      await page.setViewportSize({ width, height: 700 });
      const [, other] = await start(page);
      await page.getByText('Lang', { exact: true }).first().click();
      if (side) await page.locator('.wl-sidebar .wl-card__head').first().click({ modifiers: ['Control'] });
      const last = page.locator('.wl-editor').first().getByText('Absatz 39', { exact: true });
      await last.click();
      await page.waitForFunction(() => getSelection()?.anchorNode?.parentElement?.closest('.bn-editor'));
      await page.keyboard.press('End');
      // Der Cursor steht am unteren Rand, wie nach langem Schreiben.
      await last.evaluate((el) => el.scrollIntoView({ block: 'end' }));
      await ask(page, other);
      const free = async () => {
        await expect.poll(async () => (await room(page)).above).toBeGreaterThan(0);
        expect((await room(page)).top).toBeGreaterThan(56); // auch nicht unter der Kopfleiste
      };
      await free();
      await page.keyboard.type(' und noch viel mehr Text, der über das Ende der Zeile hinausgeht und umbricht, '.repeat(3));
      await free();
      for (let i = 0; i < 4; i++) {
        await page.keyboard.press('Enter');
        await free();
        await page.keyboard.type('weiter');
        await free();
      }
      await expect(page.locator('.wl-editor').first()).toContainText('weiter');
    });

  for (const width of [1200, 420])
    test(`auch das Ende jeder Ansicht bleibt erreichbar: ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 700 });
      const [, other] = await start(page);
      await ask(page, other);
      for (const view of ['Timeline', 'Sync']) {
        if (view === 'Sync') {
          await page.getByRole('button', { name: 'Weitere Aktionen' }).click();
          await page.getByRole('menuitem', { name: 'Sync' }).click();
          await expect(page.locator('.wl-questions')).toBeVisible();
        }
        await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
        const under = await page.evaluate(() => {
          const { top } = document.querySelector('.wl-notice--float')!.getBoundingClientRect();
          const all = [...document.querySelectorAll('.wl-app button')].filter((b) => !b.closest('.wl-notice--float, .wl-topbar') && b.checkVisibility({ contentVisibilityAuto: true }));
          return { n: all.length, covered: all.filter((b) => b.getBoundingClientRect().bottom > top).map((b) => b.textContent) };
        });
        expect([view, under.n > 0, under.covered]).toEqual([view, true, []]);
      }
    });

  for (const [width, side] of [[1200, false], [420, false], [1200, true]] as const)
    test(`kommt sie oder wechselt ihr Text, springt am Ende der Seite nichts: ${width} px${side ? ', zwei Notizen' : ''}`, async ({ page }) => {
      await page.setViewportSize({ width, height: 700 });
      const [long, other] = await start(page);
      await page.getByText('Lang', { exact: true }).first().click();
      if (side) await page.locator('.wl-sidebar .wl-card__head').first().click({ modifiers: ['Control'] });
      const last = page.locator('.wl-editor').first().getByText('Absatz 39', { exact: true });
      await expect(last).toBeVisible();
      const toEnd = () =>
        last.evaluate((el) => {
          for (let x: Element | null = el; x; x = x.parentElement) if (/auto|scroll/.test(getComputedStyle(x).overflowY)) x.scrollTop = x.scrollHeight;
          document.scrollingElement!.scrollTop = document.scrollingElement!.scrollHeight;
        });
      const top = () => last.evaluate((el) => el.getBoundingClientRect().top);
      await toEnd();
      const before = await top();
      await ask(page, other);
      expect(await top()).toBeCloseTo(before, 0);
      await toEnd();
      const free = await top();
      const text = await page.locator('.wl-notice--float').textContent();
      await page.evaluate((id) => (window as unknown as Win).__weileApi.testing.foreignPurge({ kind: 'document', id }, { device: 'Laptop' }), long);
      await expect(page.locator('.wl-notice--float')).not.toHaveText(text!);
      expect(await top()).toBeCloseTo(free, 0);
    });

  test('Eingabetaste gehalten: Der Dialog geht auf, beantwortet ist nichts', async ({ page }) => {
    await start(page).then(([, other]) => ask(page, other));
    await page.locator('.wl-notice--float button').last().click();
    await page.getByText('Zelten', { exact: true }).first().click();
    await page.locator('.wl-conflicts button').focus();
    await page.keyboard.down('Enter');
    await expect(page.getByRole('dialog').getByRole('button', { name: 'Behalten' })).toBeFocused();
    for (let i = 0; i < 5; i++) await page.keyboard.down('Enter');
    await page.keyboard.up('Enter');
    await page.waitForTimeout(200);
    await expect(page.getByRole('dialog')).toBeVisible();
    expect(await page.evaluate(async () => (await (window as unknown as Win).__weileApi.syncQuestions()).length)).toBe(1);
  });
});

test.describe('Editor', () => {
  test.use({ locale: 'de-DE' });

  test('@ erwähnt eine Person im Editor; Klick öffnet die Personenseite', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    await expect(editor).toBeVisible();
    await clickIntoEditor(page, editor.locator('li, p').last());
    await page.keyboard.press('End');
    await page.keyboard.type(' @Sepp');
    await expect(page.getByText('Schützenverein · Vorstand · Kassier')).toBeVisible();
    await page.keyboard.press('Enter');
    const chip = editor.locator('.wl-person', { hasText: 'Sepp Huber' });
    await expect(chip).toBeVisible();
    const side = page.getByRole('complementary', { name: 'Kontext' });
    await expect(side.getByRole('button', { name: /^Sepp Huber Schützenverein/ })).toBeVisible();
    // Zeitlich nah: das Dokument vom selben Tag erwähnt Sepp ebenfalls.
    await expect(side.getByText('gemeinsam: @Sepp Huber')).toBeVisible();
    await chip.click();
    await expect(page.getByRole('heading', { level: 1, name: 'Sepp Huber' })).toBeVisible();
    await expect(page.getByRole('complementary', { name: 'Zur Person' }).getByText('Einkauf')).toBeVisible();
  });
});

test.describe('Neue Aufgabe in eine offene Notiz', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('landet live im Editor; ungespeichertes Tippen geht nicht verloren', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    await expect(editor).toBeVisible();
    await clickIntoEditor(page, editor.locator('li, p').last());
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Gerade getippt');
    // Ohne zu warten (noch nicht gespeichert): Dialog per Kürzel, Ziel ist dieselbe Notiz.
    await page.keyboard.press('Control+Shift+N');
    const dialog = page.getByRole('dialog', { name: 'Neue Aufgabe' });
    await dialog.getByRole('textbox', { name: 'Aufgabe' }).fill('Butter holen morgen');
    await dialog.getByRole('button', { name: 'Notiz wählen …' }).click();
    await dialog.getByRole('textbox', { name: 'Notiz oder Thema suchen' }).fill('Einkauf');
    await dialog.getByRole('button', { name: /^Einkauf/ }).first().click();
    await dialog.getByRole('button', { name: 'Anlegen' }).click();
    await expect(page.getByText('Aufgabe an „Einkauf“ angehängt.')).toBeVisible();
    const task = editor.locator('[data-content-type="checkListItem"]', { hasText: 'Butter holen' });
    await expect(task).toBeVisible();
    await expect(task.locator('.wl-due')).toBeVisible();
    await expect(editor.getByText('Gerade getippt')).toBeVisible();
    // Weg und wieder hin: beides ist gespeichert, die Aufgabe genau einmal.
    await page.getByRole('button', { name: 'Timeline' }).click();
    await page.getByRole('button', { name: /^08:10 Einkauf/ }).click();
    await expect(editor.getByText('Gerade getippt')).toBeVisible();
    await expect(editor.locator('[data-content-type="checkListItem"]', { hasText: 'Butter holen' })).toHaveCount(1);
  });
});

test.describe('Aufgabe von außen ändern, während die Notiz offen ist', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('Haken und Fälligkeit erscheinen im Editor; gleichzeitig Getipptes bleibt', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    const kaffee = editor.locator('[data-content-type="checkListItem"]', { hasText: 'Kaffee' });
    await expect(kaffee).toBeVisible();
    // Im Editor in genau dieser Aufgabe tippen, noch nicht gespeichert …
    await clickIntoEditor(page, kaffee.locator('.bn-inline-content'), { x: 3, y: 8 }); // vor „Kaffee“, nicht auf den Chip
    await page.keyboard.type('Bohnen-');
    await expect(kaffee).toContainText('Bohnen-Kaffee');
    // … während ein anderes Fenster sie abhakt und die Fälligkeit entfernt (wie Aufgabenliste/Board).
    await page.evaluate(async () => {
      const api = (window as unknown as { __weileApi: import('../src/api/types').WeileApi }).__weileApi;
      const task = (await api.listTasks(false)).find((t) => t.text.startsWith('Kaffee'))!;
      await api.setTaskDue(task.documentId, task.blockId, null);
      await api.setTaskChecked(task.documentId, task.blockId, true);
    });
    await expect(kaffee.locator('input[type="checkbox"]')).toBeChecked();
    await expect(kaffee.locator('.wl-due')).toHaveCount(0);
    await expect(kaffee).toContainText('Bohnen-Kaffee');
    // Weg und wieder hin: gespeichert ist beides.
    await page.getByRole('button', { name: 'Timeline' }).click();
    await page.getByRole('button', { name: /^08:10 Einkauf/ }).click();
    await expect(kaffee).toContainText('Bohnen-Kaffee');
    await expect(kaffee.locator('input[type="checkbox"]')).toBeChecked();
  });
});

test.describe('Nicht verlinkte Erwähnungen', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('getippter Name wird vorgeschlagen; „Verknüpfen“ macht ihn im Editor zur Erwähnung', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    await expect(editor).toBeVisible();
    await clickIntoEditor(page, editor.locator('li, p').last());
    await page.keyboard.press('End');
    await page.keyboard.type(' Rückfrage an Sepp Huber.');
    const side = page.getByRole('complementary', { name: 'Kontext' });
    const card = side.locator('.wl-card--unlinked', { hasText: 'Sepp Huber' });
    await expect(card).toBeVisible();
    await card.getByRole('button', { name: 'Verknüpfen' }).click();
    await expect(editor.locator('.wl-person', { hasText: 'Sepp Huber' })).toBeVisible();
    await expect(editor).toContainText('Rückfrage an');
    await expect(card).toHaveCount(0);
    await expect(side.getByRole('button', { name: /^Sepp Huber Schützenverein/ })).toBeVisible();
  });
});

test.describe('Kalender-Abos', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('Termin in der Timeline → Notiz mit bekannter Person als Erwähnung', async ({ page }) => {
    await page.goto('/');
    const entry = page.locator('.wl-entry--event', { hasText: 'Jour fixe Vertrieb' });
    await expect(entry).toBeVisible();
    await entry.click();
    const dialog = page.getByRole('dialog', { name: 'Jour fixe Vertrieb' });
    await expect(dialog.getByRole('checkbox', { name: /Anna Berger/ })).toBeChecked();
    await expect(dialog.getByRole('checkbox', { name: /Max Muster/ })).not.toBeChecked();
    await dialog.getByRole('button', { name: 'Notiz anlegen' }).click();
    const editor = page.locator('.wl-editor .bn-editor');
    await expect(editor.locator('.wl-person', { hasText: 'Anna Berger' })).toBeVisible();
    const side = page.getByRole('complementary', { name: 'Kontext' });
    await expect(side.getByText('Termin dieser Notiz', { exact: false })).toBeVisible();
    await page.getByRole('button', { name: 'Timeline', exact: true }).click();
    await expect(page.locator('.wl-entry--event', { hasText: 'Jour fixe Vertrieb' })).toHaveCount(0);
  });
});

test.describe('Aufgabenliste', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('leerer „Fällig …“-Knopf erscheint erst beim Zeigen oder per Tastatur', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: 'Aufgaben', exact: true }).click();
    const row = page.locator('.wl-task', { hasText: 'Spielkarten' });
    const add = row.locator('.wl-due--add');
    await expect(add).toHaveCSS('opacity', '0');
    await row.hover();
    await expect(add).toHaveCSS('opacity', '0.75');
    await page.mouse.move(0, 0);
    await row.getByRole('checkbox').focus();
    await expect(add).toHaveCSS('opacity', '0.75');
  });
});

test.describe('Themen', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('@ legt ein neues Thema an und verlinkt es; die Seitenleiste des Themas zeigt die Notiz', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    await expect(editor).toBeVisible();
    await clickIntoEditor(page, editor.locator('li, p').last());
    await page.keyboard.press('End');
    await page.keyboard.type(' @Vereinsheim');
    await page.getByRole('option', { name: /Neues Thema „Vereinsheim“/ }).click();
    const link = editor.locator('.wl-doclink', { hasText: 'Vereinsheim' });
    await expect(link).toBeVisible();
    await link.click();
    await expect(page.locator('.wl-kind')).toHaveText('Thema');
    await expect(page.getByRole('button', { name: 'Themen', exact: true })).toHaveAttribute('aria-current', 'page');
    const side = page.getByRole('complementary', { name: 'Kontext' });
    await expect(side.getByRole('heading', { name: 'Notizen zum Thema' })).toBeVisible();
    await expect(side.getByText('Einkauf')).toBeVisible();
  });

  test('@ zeigt vorhandene Themen vor Dokumenten', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    await clickIntoEditor(page, editor.locator('li, p').last());
    await page.keyboard.press('End');
    await page.keyboard.type(' @Wattturnier');
    const options = page.getByRole('option');
    await expect(options.first()).toContainText('Jährliches Turnier');
    await expect(page.getByRole('option', { name: /Wattturnier Planung/ })).toBeVisible();
    await expect(page.getByRole('option', { name: /Neues Thema/ })).toHaveCount(0);
  });

  test('Notiz in Thema umwandeln und zurück', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    await page.getByRole('button', { name: 'Weitere Aktionen für dieses Dokument' }).click();
    await page.getByRole('menuitem', { name: 'In Thema umwandeln (ohne Zeitpunkt)' }).click();
    await expect(page.locator('.wl-kind')).toBeVisible();
    await page.getByRole('button', { name: 'Weitere Aktionen für dieses Dokument' }).click();
    await page.getByRole('menuitem', { name: 'In Notiz umwandeln (mit Zeitpunkt)' }).click();
    await expect(page.locator('.wl-kind')).toHaveCount(0);
    await expect(page.locator('.wl-anchor')).toBeVisible();
  });
});

test.describe('Board', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

  test('Karte ziehen ändert die Phase; der Chip im Dokument folgt', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: 'Aufgaben', exact: true }).click();
    await page.getByRole('button', { name: 'Board', exact: true }).click();
    const open = page.getByRole('region', { name: 'Offen', exact: true });
    const pending = page.getByRole('region', { name: 'Wartet', exact: true });
    await expect(page.getByRole('region', { name: 'In Arbeit', exact: true }).getByText('Spielplan drucken')).toBeVisible();
    await expect(pending.getByText('Spielkarten')).toBeVisible();
    await open.getByRole('listitem').filter({ hasText: 'Preise besorgen' }).dragTo(pending);
    await expect(pending.getByText('Preise besorgen')).toBeVisible();
    await expect(open.getByText('Preise besorgen')).toHaveCount(0);

    await pending.getByRole('button', { name: 'Preise besorgen', exact: true }).click();
    const editor = page.locator('.wl-editor .bn-editor');
    const block = editor.locator('[data-content-type="checkListItem"]', { hasText: 'Preise besorgen' });
    await expect(block.locator('.wl-status--pending')).toHaveText('Wartet');
  });

  test('Chip im Editor: Menü setzt die Phase samt Haken', async ({ page }) => {
    await page.goto('/');
    await page.locator('.wl-entry__title', { hasText: /^Wattturnier Planung$/ }).first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    const block = editor.locator('[data-content-type="checkListItem"]', { hasText: 'Spielplan drucken' });
    await block.getByRole('button', { name: 'Status: In Arbeit – ändern' }).click();
    await page.getByRole('menuitem', { name: 'Erledigt' }).click();
    await expect(block.locator('input[type=checkbox]')).toBeChecked();
    await expect(block.locator('.wl-status')).toHaveCount(0);
  });

  test('Slash-Menü „Wartet“ macht den Absatz zur wartenden Aufgabe', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Einkauf').first().click();
    const editor = page.locator('.wl-editor .bn-editor');
    await expect(editor).toBeVisible();
    await clickIntoEditor(page, editor.locator('li, p').last());
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Milch ');
    await page.keyboard.type('/wartet');
    await page.getByRole('option', { name: /Wartet/ }).click();
    const block = editor.locator('[data-content-type="checkListItem"]', { hasText: 'Milch' });
    await expect(block.locator('.wl-status--pending')).toBeVisible();
  });
});

/** Mitte (CSS-Pixel, relativ zur Seite) des ersten Pixels in der Farbe `hex` auf der Leinwand. */
async function findColor(page: Page, selector: string, hex: string) {
  return page.locator(selector).evaluate((el, hex) => {
    const c = el as HTMLCanvasElement;
    const ctx = c.getContext('2d')!;
    const want = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
    const { data, width, height } = ctx.getImageData(0, 0, c.width, c.height);
    for (let y = 0; y < height; y++)
      for (let x = 0; x < width; x++) {
        const i = (y * width + x) * 4;
        if (data[i + 3] === 255 && want.every((v, k) => Math.abs(data[i + k] - v) <= 2)) {
          const r = c.getBoundingClientRect();
          return { x: r.left + (x / width) * r.width, y: r.top + (y / height) * r.height };
        }
      }
    return null;
  }, hex);
}

test.describe('Graph', () => {
  test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 }, colorScheme: 'light' });

  test('zeichnet Notizen und Personen; Klick auf eine Person öffnet sie', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: 'Graph', exact: true }).click();
    await expect(page.getByRole('img', { name: /^Graph: \d+ Punkte/ })).toBeVisible();
    // Nach dem Einschwingen und Einpassen stehen Notizen (blau) und Personen (grün) auf der Leinwand.
    await expect.poll(() => findColor(page, '.wl-graphview canvas', '#2f54c8'), { timeout: 5000 }).not.toBeNull();
    await page.waitForTimeout(1500);
    const person = await findColor(page, '.wl-graphview canvas', '#1a7a50');
    expect(person).not.toBeNull();
    await page.mouse.move(person!.x, person!.y);
    await expect(page.locator('.wl-graph__tip')).toHaveText(/Anna Berger|Sepp Huber/);
    await page.mouse.click(person!.x, person!.y);
    await expect(page.getByRole('heading', { level: 1, name: /Anna Berger|Sepp Huber/ })).toBeVisible();
  });

  test('Seitenleiste zeigt den lokalen Graphen; „Im großen Graphen zeigen“ hebt das Dokument hervor', async ({ page }) => {
    await page.goto('/');
    await page.getByText('Architektur Weile').first().click();
    const side = page.getByRole('complementary', { name: 'Kontext' });
    // Zugeklappt, bis man ihn einblendet.
    await expect(side.getByRole('img', { name: /^Lokaler Graph:/ })).toHaveCount(0);
    await side.getByRole('button', { name: 'Graph', exact: true }).click();
    await expect(side.getByRole('img', { name: /^Lokaler Graph:/ })).toBeVisible();
    await side.getByRole('button', { name: 'Im großen Graphen zeigen' }).click();
    await expect(page.getByText('Hervorgehoben: Architektur Weile und seine Verbindungen')).toBeVisible();
  });
});
