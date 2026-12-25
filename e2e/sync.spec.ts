import { expect, test, type Page } from '@playwright/test';
import type { MemoryApiExtras } from '../src/api/memory';
import type { SyncStatus, WeileApi } from '../src/api/types';
import { peer, syncStatus } from '../src/test/sync';

// Was nur mit dem echten Editor und einem echten Browser zu sehen ist: `inert`, Fokus, und dass der
// gespeicherte Stand mit dem übereinstimmt, was der Editor kennt.
test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

type Win = { __weileApi: WeileApi & MemoryApiExtras };

const put = (page: Page, over: Partial<SyncStatus>) =>
  page.evaluate((s) => (window as unknown as Win).__weileApi.putSync(s), syncStatus(over));

/** Öffnet „Einkauf“ und tippt am Anfang der zweiten Aufgabe. */
async function openNote(page: Page) {
  await page.goto('/');
  await page.getByText('Einkauf').first().click();
  const item = page.locator('.wl-editor [data-content-type="checkListItem"]', { hasText: 'Spielkarten' });
  await expect(item).toBeVisible();
  await item.locator('.bn-inline-content').click({ position: { x: 3, y: 8 } });
  // Wie in layout.spec.ts: ProseMirror setzt den Cursor erst kurz nach dem Klick.
  await page.waitForFunction(() => getSelection()?.anchorNode?.parentElement?.closest('.bn-editor'));
  return item;
}

test('Code mitten im Tippen: nichts landet in der Notiz, danach geht es dort weiter', async ({ page }) => {
  const item = await openNote(page);
  await page.keyboard.type('neue ');
  await expect(item).toContainText('neue Spielkarten');
  await put(page, { pairing: { code: '012345', name: 'Mac', confirmed: false, incoming: true, joining: true } });
  await expect(page.getByRole('dialog')).toContainText('012 345');
  await page.keyboard.type('verirrt');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Control+n');
  await expect(page.getByRole('dialog')).toBeVisible();
  await expect(item).not.toContainText('verirrt');
  expect(await page.evaluate(() => (window as unknown as Win).__weileApi.calls.filter((c) => c.startsWith('syncAnswer')))).toEqual([]);
  await page.evaluate(() => (window as unknown as Win).__weileApi.endPairing({ name: 'Mac', result: 'cancelled' }));
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.keyboard.type('und ');
  await expect(item).toContainText('neue und Spielkarten');
});

/** Ändert die offene Notiz wie ein anderes Gerät: ohne dass die Seite davon weiß. */
const fromThere = (page: Page, what: 'text' | 'above') =>
  page.evaluate(async (what) => {
    const api = (window as unknown as Win).__weileApi;
    const id = [...api.openDocuments.keys()][0];
    const { blocks } = await api.getDocument(id);
    const text = (s: string) => [{ type: 'text', text: s, styles: {} }];
    if (what === 'text') blocks[0].content = text('Von dort');
    else blocks.unshift(...Array.from({ length: 5 }, (_, i) => ({ id: `dort-${i}`, type: 'paragraph', props: {}, content: text(`Dort ${i}`), children: [] })));
    api.testing.foreignEdit(id, blocks);
    api.emit('documents-changed');
  }, what);

test('offene Notiz übernimmt eine Änderung von dort, der Cursor bleibt, eigenes Speichern meldet nichts', async ({ page }) => {
  const item = await openNote(page);
  const hint = page.getByText('Auf einem anderen Gerät geändert');
  await page.keyboard.type('neue ');
  await page.keyboard.press('Control+s');
  await page.evaluate(() => (window as unknown as Win).__weileApi.emit('documents-changed'));
  await page.waitForTimeout(1500);
  await expect(hint).toHaveCount(0);
  await page.keyboard.type('schöne ');
  const top = (await item.boundingBox())!.y;
  await fromThere(page, 'text');
  await expect(page.locator('.wl-editor')).toContainText('Von dort');
  await expect(hint).toBeVisible();
  expect((await item.boundingBox())!.y).toBeCloseTo(top, 0);
  await expect(page.locator('.wl-editor .bn-editor')).toBeFocused();
  await page.keyboard.type('große ');
  await expect(item).toContainText('neue schöne große Spielkarten');
  await expect(page.getByRole('button', { name: 'Gespeichert' })).toBeVisible();
  const stored = await page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    return JSON.stringify((await api.getDocument([...api.openDocuments.keys()][0])).blocks);
  });
  expect(stored).toContain('Von dort');
  expect(stored).toContain('neue schöne große Spielkarten');
});

test('offene Person übernimmt eine Änderung von dort, während der Name getippt wird', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'Personen', exact: true }).click();
  await page.getByText('Anna Berger').click();
  const name = page.getByLabel('Nachname');
  await name.click();
  await page.keyboard.press('End');
  await page.keyboard.type('-Hu');
  const top = (await name.boundingBox())!.y;
  await page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    const id = [...api.openDocuments.keys()][0];
    api.testing.foreignPerson(id, { company: 'Dort GmbH' }, 'Laptop');
  });
  await page.keyboard.type('ber');
  await expect(page.getByLabel('Firma')).toHaveValue('Dort GmbH');
  const hint = page.getByText('Auf Laptop geändert');
  await expect(hint).toBeVisible();
  const box = (await hint.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual((await page.getByRole('button', { name: 'Löschen' }).boundingBox())!.y);
  expect((await name.boundingBox())!.y).toBeCloseTo(top, 0);
  await expect(name).toBeFocused();
  await expect(name).toHaveValue('Berger-Huber');
  await expect(page.getByRole('heading', { level: 1, name: 'Anna Berger-Huber' })).toBeVisible();
  await expect(page.getByLabel('Firma')).toHaveValue('Dort GmbH');
});

for (const width of [480, 700, 1200])
  test(`Hinweis auf der Personenseite verdeckt „Löschen“ nicht (${width} px)`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.goto('/');
    await page.getByRole('button', { name: 'Personen', exact: true }).click();
    await page.getByText('Anna Berger').click();
    await expect(page.getByLabel('Nachname')).toBeVisible();
    await page.evaluate(async () => {
      const api = (window as unknown as Win).__weileApi;
      const id = [...api.openDocuments.keys()][0];
      api.testing.foreignPerson(id, { company: 'Dort GmbH' }, 'Laptop');
    });
    const hint = page.getByText('Auf Laptop geändert');
    await expect(hint).toBeVisible();
    const [h, b] = [(await hint.boundingBox())!, (await page.getByRole('button', { name: 'Löschen' }).boundingBox())!];
    expect(h.y + h.height <= b.y || h.y >= b.y + b.height).toBe(true);
  });

test('offene Notiz: Kommt oberhalb etwas dazu, bleibt der sichtbare Text stehen', async ({ page }) => {
  await openNote(page);
  await page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    const id = [...api.openDocuments.keys()][0];
    const { blocks } = await api.getDocument(id);
    const line = (i: number) => ({ id: `z-${i}`, type: 'paragraph', props: {}, content: [{ type: 'text', text: `Zeile ${i}`, styles: {} }], children: [] });
    api.testing.foreignEdit(id, [...blocks, ...Array.from({ length: 80 }, (_, i) => line(i))]);
    api.emit('documents-changed');
  });
  const row = page.locator('.wl-editor .bn-block-content', { hasText: /^Zeile 40$/ });
  await row.locator('.bn-inline-content').click();
  await page.waitForTimeout(300);
  const top = (await row.boundingBox())!.y;
  await fromThere(page, 'above');
  await expect(page.locator('.wl-editor')).toContainText('Dort 4');
  await page.waitForTimeout(300);
  expect(Math.abs((await row.boundingBox())!.y - top)).toBeLessThan(2);
});

/** Der Editor, ohne das Bild des gezogenen Blocks. */
const text = (page: Page) => page.locator('.wl-docwrap .wl-editor').first();
/** Die offene Notiz bekommt diese Absätze. */
const lines = async (page: Page, ids: string[]) => {
  await openNote(page);
  await foreignBlocks(page, ids.map((id) => [id, `Text ${id}`]));
  await expect(page.locator('.wl-docwrap .wl-editor .bn-block-content')).toHaveText(ids.map((id) => `Text ${id}`));
};
const foreignBlocks = (page: Page, rows: string[][]) =>
  page.evaluate(async (rows) => {
    const api = (window as unknown as Win).__weileApi;
    const id = [...api.openDocuments.keys()][0];
    api.testing.foreignEdit(id, rows.map(([id, text]) => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] })));
  }, rows);
const shownLines = (page: Page) => page.locator('.wl-docwrap .wl-editor .bn-block-content').allInnerTexts();
const storedLines = (page: Page) =>
  page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    const { blocks } = await api.getDocument([...api.openDocuments.keys()][0]);
    return blocks.map((b) => (b.content as { text: string }[]).map((c) => c.text).join(''));
  });
/** Greift den Block am Griff und zieht ihn ein Stück, ohne loszulassen. */
const grab = async (page: Page, id: string) => {
  await page.locator(`.wl-editor .bn-block[data-id="${id}"]`).hover();
  const handle = (await page.locator('.bn-side-menu [draggable="true"]').boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x + 40, handle.y + 30, { steps: 5 });
};
const over = async (page: Page, id: string) => {
  const box = (await page.locator(`.wl-editor .bn-block[data-id="${id}"]`).boundingBox())!;
  await page.mouse.move(box.x + 60, box.y + box.height - 2, { steps: 5 });
};

test('Block am Griff gezogen, während er drüben geändert oder verschoben wird: fremder Text bleibt, nichts doppelt', async ({ page }) => {
  await lines(page, ['a', 'b', 'c', 'd']);
  await grab(page, 'b');
  await foreignBlocks(page, [['a', 'Text a'], ['c', 'Text c'], ['d', 'Text d'], ['b', 'Text b von dort']]);
  await page.waitForTimeout(1500);
  expect(await shownLines(page)).toEqual(['Text a', 'Text b', 'Text c', 'Text d']);
  await over(page, 'c');
  await page.mouse.up();
  await expect(text(page)).toContainText('Text b von dort');
  await page.waitForTimeout(2500);
  expect((await shownLines(page)).sort()).toEqual(['Text a', 'Text b von dort', 'Text c', 'Text d']);
  expect(await storedLines(page)).toEqual(await shownLines(page));
});

test('Ziehen abgebrochen oder außerhalb losgelassen: Das Neue von dort erscheint danach', async ({ page }) => {
  await lines(page, ['a', 'b', 'c']);
  await grab(page, 'b');
  await foreignBlocks(page, [['a', 'Text a'], ['b', 'eins von dort'], ['c', 'Text c']]);
  await page.waitForTimeout(1500);
  await expect(text(page)).not.toContainText('von dort');
  await page.keyboard.press('Escape');
  await expect(text(page)).toContainText('eins von dort');
  await page.mouse.up();
  await grab(page, 'b');
  await foreignBlocks(page, [['a', 'Text a'], ['b', 'zwei von dort'], ['c', 'Text c']]);
  await page.waitForTimeout(1500);
  await expect(text(page)).not.toContainText('zwei');
  await page.mouse.move(-20, -20);
  await page.mouse.up();
  await expect(text(page)).toContainText('zwei von dort');
});

for (const [key, name] of [['/', 'Befehle'], ['@', 'Erwähnungen'], ['#', 'Tags']])
  test(`offenes Menü für ${name}: Es bleibt offen, Enter wählt, danach erscheint das Neue von dort`, async ({ page }) => {
    await lines(page, ['a', 'b', 'c']);
    await page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content').click();
    await page.keyboard.press('End');
    await page.keyboard.type(` ${key}`);
    if (key === '#') await page.keyboard.type('neu');
    await expect(page.locator('.bn-suggestion-menu-item').first()).toBeVisible();
    await expect(page.getByRole('button', { name: 'Gespeichert' })).toBeVisible();
    // Der Block mit dem Menü ist drüben geändert und verschoben, davor steht ein neuer.
    const typed = key === '#' ? '#neu' : key;
    await foreignBlocks(page, [['neu', 'dort'], ['a', 'Text a'], ['c', 'Text c'], ['b', `Vorn Text b ${typed}`]]);
    await page.waitForTimeout(2500);
    await expect(page.locator('.bn-suggestion-menu-item').first()).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(page.locator('.bn-suggestion-menu')).toHaveCount(0);
    await expect(text(page)).toContainText('dort');
    if (key !== '/') await expect(page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] [data-inline-content-type]').first()).toBeVisible();
    else await expect(page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"]')).not.toContainText('/');
  });

test('Doppelpunkt mitten im Satz: Ohne sichtbares Menü hält er das Neue von dort nicht auf', async ({ page }) => {
  await lines(page, ['a', 'b']);
  await page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content').click();
  await page.keyboard.press('End');
  await page.keyboard.type(' am Montag: Zahnarzt');
  await foreignBlocks(page, [['a', 'eins von dort'], ['b', 'Text b am Montag: Zahnarzt']]);
  await expect(text(page)).toContainText('eins von dort');
  // Bei „:sm“ ist die Auswahl der Emojis offen: Sie bleibt es.
  await page.keyboard.type(' :sm');
  const emoji = page.locator('#bn-suggestion-menu');
  await expect(emoji).toBeVisible();
  await foreignBlocks(page, [['a', 'zwei von dort'], ['b', 'Text b am Montag: Zahnarzt :sm']]);
  await page.waitForTimeout(2500);
  await expect(emoji).toBeVisible();
  await expect(text(page)).not.toContainText('zwei von dort');
  await page.keyboard.press('Escape');
  await expect(text(page)).toContainText('zwei von dort');
});

for (const typed of ['um 12:30', ' 10:30 Uhr', '1:2', ' Raum:12', ' Text:smile', ' Thema:Haus']) {
  test(`„${typed}“: keine Auswahl der Emojis, Enter lässt sie stehen, Neues von dort erscheint`, async ({ page }) => {
    await lines(page, ['a', 'b']);
    await page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content').click();
    await page.keyboard.press('End');
    await page.keyboard.type(typed, { delay: 40 });
    await page.waitForTimeout(1500);
    await expect(page.locator('#bn-suggestion-menu')).toHaveCount(0);
    await foreignBlocks(page, [['a', 'eins von dort'], ['b', `Text b${typed}`]]);
    await expect(text(page)).toContainText('eins von dort');
    await page.keyboard.press('Enter');
    await expect(page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content')).toHaveText(`Text b${typed}`);
  });
}

test('„:smile“ nach Leerzeichen und am Zeilenanfang wählt weiter ein Emoji, auch nach einer Zahl mit Leerzeichen', async ({ page }) => {
  await lines(page, ['a', 'b']);
  await page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content').click();
  await page.keyboard.press('End');
  for (const [key, before] of [['', ' '], ['', ' 3 '], ['Enter', ''], ['Shift+Enter', '']]) {
    if (key) await page.keyboard.press(key);
    await page.keyboard.type(`${before}:smile`, { delay: 40 });
    // Enter wählt erst, wenn die Auswahl den ganzen Namen kennt und darin ein Emoji markiert ist (dann hat es eine Kennung).
    await expect(page.locator('#bn-suggestion-menu input')).toHaveValue('smile');
    await expect(page.locator('#bn-suggestion-menu [aria-selected="true"][id]')).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(page.locator('#bn-suggestion-menu')).toHaveCount(0);
    await expect(text(page)).not.toContainText(':smile');
  }
  await expect(text(page)).toContainText(/(\p{Extended_Pictographic}[^]*){4}/u);
});

test('offene Datumswahl und offenes Blockmenü überstehen eine Änderung von dort', async ({ page }) => {
  await openNote(page);
  await page.locator('.wl-docwrap .wl-editor .wl-due').first().click();
  const input = page.locator('.wl-popover--due input').first();
  await input.fill('Freitag');
  await fromThere(page, 'text');
  await page.waitForTimeout(1500);
  await expect(input).toHaveValue('Freitag');
  await page.keyboard.press('Escape');
  await expect(text(page)).toContainText('Von dort');
  await page.locator('.wl-docwrap .wl-editor .bn-block').first().hover();
  await page.locator('.bn-side-menu [draggable="true"]').click();
  await expect(page.locator('.bn-drag-handle-menu')).toBeVisible();
  await fromThere(page, 'above');
  await page.waitForTimeout(1500);
  await expect(page.locator('.bn-drag-handle-menu')).toBeVisible();
  await expect(text(page)).not.toContainText('Dort 0');
  await page.getByLabel('Titel').click();
  await expect(text(page)).toContainText('Dort 0');
});

test('offenes Bildfeld: Die eingetippte Adresse übersteht eine Änderung von dort', async ({ page }) => {
  await lines(page, ['a', 'b']);
  await page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content').click();
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  await page.keyboard.type('/bild');
  await page.locator('.bn-suggestion-menu-item').first().click();
  const panel = page.locator('.bn-panel');
  await expect(panel).toBeVisible();
  await expect(page.getByRole('button', { name: 'Gespeichert' })).toBeVisible();
  const input = panel.locator('input:not([type="file"])');
  if (!(await input.isVisible())) await panel.getByRole('tab').last().click();
  await input.fill('https://example.org/bi');
  // Drüben rückt das Bild nach oben.
  await page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    const id = [...api.openDocuments.keys()][0];
    const { blocks } = await api.getDocument(id);
    const at = blocks.findIndex((b) => b.type === 'image');
    api.testing.foreignEdit(id, [{ ...blocks[at], props: { ...blocks[at].props, caption: 'dort' } }, ...blocks.filter((_, i) => i !== at)]);
  });
  await page.waitForTimeout(2500);
  await expect(input).toHaveValue('https://example.org/bi');
  await page.getByLabel('Titel').click();
  await expect(panel).toHaveCount(0);
  await expect(page.locator('.wl-docwrap .wl-editor .bn-block-content').first()).toHaveAttribute('data-content-type', 'image');
});

test('offenes Linkfeld: Die eingetippte Adresse übersteht eine Änderung von dort', async ({ page }) => {
  await lines(page, ['a', 'b']);
  await page.locator('.wl-docwrap .wl-editor .bn-block[data-id="b"] .bn-inline-content').dblclick();
  await page.locator('.bn-formatting-toolbar [data-test="createLink"]').click();
  const input = page.locator('.bn-popover-content input').first();
  await input.fill('https://example.org/li');
  await foreignBlocks(page, [['b', 'Text b von dort'], ['a', 'Text a']]);
  await page.waitForTimeout(2500);
  await expect(input).toHaveValue('https://example.org/li');
  await expect(text(page)).not.toContainText('von dort');
  await page.getByLabel('Titel').click();
  await expect(text(page)).toContainText('von dort');
});

test('ersetzte Bibliothek: Der Text der Notiz lässt sich kopieren', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const item = await openNote(page);
  await page.evaluate(() => {
    const api = (window as unknown as Win).__weileApi;
    api.saveDocument = async () => {
      api.emit('library-replaced');
      throw new Error('ersetzt');
    };
  });
  await page.keyboard.type('neue ');
  await page.getByRole('button', { name: 'Text kopieren' }).click();
  await expect(page.getByText('Kopiert.')).toBeVisible();
  await expect(item).toContainText('neue Spielkarten');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/^Einkauf\n\n- \[ \] Kaffee .*\n- \[ \] neue Spielkarten \[Wartet\]/);
});

/** Liegt das Element unter dem Dialog, und ist es gesperrt? */
const underneath = (page: Page, selector: string) =>
  page.evaluate((s) => {
    const el = document.querySelector(s)!;
    const r = el.getBoundingClientRect();
    const top = document.elementFromPoint(r.left + r.width / 2, r.top + Math.min(20, r.height / 2));
    return { inert: !!el.closest('[inert]'), covered: !!top?.closest('.wl-palette__backdrop') };
  }, selector);
const askCode = async (page: Page) => {
  await put(page, { pairing: { code: '012345', name: 'Mac', confirmed: false, incoming: true, joining: true } });
  await expect(page.getByRole('dialog', { name: /derselbe Code/ })).toBeVisible();
};

test('Datumswahl des Editors liegt unter dem Dialog und ist gesperrt', async ({ page }) => {
  await openNote(page);
  await page.locator('.wl-editor .wl-due').first().click();
  await expect(page.locator('.wl-popover--due input').first()).toBeFocused();
  await askCode(page);
  expect(await underneath(page, '.wl-popover--due')).toEqual({ inert: true, covered: true });
});

test('Menü des Editors liegt unter dem Dialog und ist gesperrt', async ({ page }) => {
  const item = await openNote(page);
  await page.keyboard.type('neue /');
  await expect(page.locator('.bn-suggestion-menu')).toBeVisible();
  await askCode(page);
  // Es darf auch zugegangen sein.
  if (await page.locator('.bn-suggestion-menu').count()) expect(await underneath(page, '.bn-suggestion-menu')).toEqual({ inert: true, covered: true });
  await page.keyboard.press('Enter');
  await expect(item).toContainText('neue /');
});

/** Eine Notiz mit Konflikten an einem Absatz, einer Datei, an und tief in Zugeklapptem und am Titel; öffnet sie über „Zu entscheiden“. */
async function openConflicts(page: Page, at: RegExp) {
  await page.goto('/');
  await page.waitForFunction(() => '__weileApi' in window);
  await page.evaluate(async (status) => {
    const api = (window as unknown as Win).__weileApi;
    const { clash, titleClash } = await import(/* @vite-ignore */ `${location.origin}/src/test/conflicts.ts`);
    const block = (id: string, type: string, text: string, props = {}, children: unknown[] = []) => ({ id, type, props, content: [{ type: 'text', text, styles: {} }], children }) as never;
    const file = (url: string) => ({ id: 'datei', type: 'file', props: { name: 'Route.pdf', url }, children: [] }) as never;
    const { id } = await api.createDocument('Europe/Berlin');
    await api.setTitle(id, 'Zelten');
    await api.saveDocument(id, [
      block('oben', 'paragraph', 'Freitag'),
      file('attachment:0'),
      ...Array.from({ length: 40 }, (_, i) => block(`f${i}`, 'paragraph', `Zeile ${i}`)),
      block('klappe', 'toggleListItem', 'Liste', {}, [block('innen', 'heading', 'Innen', { level: 2, isToggleable: true }, [block('tief', 'paragraph', 'Lampe')])]),
    ]);
    await clash(api, id, { oben: block('oben', 'paragraph', 'Samstag'), datei: file('attachment:1'), klappe: block('klappe', 'toggleListItem', 'Liste dort'), tief: block('tief', 'paragraph', 'Batterien') }, { oben: block('oben', 'paragraph', 'Sonntag'), datei: file('attachment:2'), klappe: block('klappe', 'toggleListItem', 'Liste hier'), tief: block('tief', 'paragraph', 'Kerze') });
    await titleClash(api, id, 'Zelten am See', 'Zelten im Wald');
    api.emit('documents-changed');
    api.putSync(status);
  }, syncStatus());
  await page.getByRole('button', { name: 'Weitere Aktionen', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Sync' }).click();
  await page.getByRole('region', { name: 'Zu entscheiden' }).getByRole('button', { name: at }).click();
  await expect(page.getByText('5 Stellen auf zwei Geräten geändert')).toBeVisible();
}
const deciding = (page: Page) => page.getByRole('dialog', { name: 'Auf zwei Geräten geändert' });
const strip = (page: Page, id: string) =>
  page.evaluate((id) => {
    const content = [...document.querySelectorAll(`.wl-editor .bn-block[data-id="${id}"] .bn-block-content`)][0];
    const [r, after] = [content.getBoundingClientRect(), getComputedStyle(content, '::after')];
    return { x: r.right + 10, y: r.top + r.height / 2, there: after.cursor === 'pointer' && after.display !== 'none', hit: document.elementFromPoint(r.right + 10, r.top + r.height / 2) === content };
  }, id);

test('Konflikt in Zugeklapptem: Der Sprung klappt auf und zeigt ihn; der Strich dort öffnet den Dialog', async ({ page }) => {
  await openConflicts(page, /Kerze/);
  await expect(page.locator('.wl-editor .bn-block[data-id="tief"]')).toBeInViewport();
  await page.waitForTimeout(300);
  const { x, y, there, hit } = await strip(page, 'tief');
  expect([there, hit]).toEqual([true, true]);
  await page.mouse.click(x, y);
  await expect(deciding(page)).toContainText('Kerze');
  await deciding(page).getByRole('button', { name: 'Diese Fassung nehmen' }).nth(1).click();
  await expect(page.locator('.wl-editor .bn-block[data-id="tief"]')).toContainText('Batterien');
  await expect(page.getByText('Auf einem anderen Gerät geändert')).toHaveCount(0);
});

test('Strich: auch an Datei und Aufklappbarem, verschiebt nichts und fehlt beim Kopieren und Drucken', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await openConflicts(page, /Sonntag/);
  await expect(page.locator('.wl-editor .bn-block[data-id="datei"]')).toBeVisible();
  await expect.poll(async () => (await strip(page, 'datei')).there).toBe(true);
  expect((await strip(page, 'klappe')).there).toBe(true);
  expect((await strip(page, 'f0')).there).toBe(false);
  // Gleiche Lage und Größe mit und ohne den Stil.
  const moved = await page.evaluate(() => {
    const boxes = () => JSON.stringify([...document.querySelectorAll('.wl-editor .bn-block-content')].map((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; }));
    const css = [...document.querySelectorAll('style')].find((s) => s.textContent!.includes('[data-id="datei"]'))!;
    const [text, before] = [css.textContent, boxes()];
    css.textContent = '';
    const without = boxes();
    css.textContent = text;
    return before !== without;
  });
  expect(moved).toBe(false);
  await page.locator('.wl-editor .bn-block[data-id="oben"] .bn-inline-content').click();
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Control+c');
  const copied = await page.evaluate(async () => {
    const [item] = await navigator.clipboard.read();
    return (await Promise.all(item.types.map(async (type) => (await item.getType(type)).text()))).join('\n');
  });
  expect(copied).toContain('Sonntag');
  expect(copied).not.toMatch(/conflict|Samstag|Geräten/);
  await page.emulateMedia({ media: 'print' });
  expect((await strip(page, 'oben')).there).toBe(false);
});

test('Dialog mit der Tastatur: Fokus bleibt darin und kommt zurück; der Kopplungscode liegt darüber', async ({ page }) => {
  await openConflicts(page, /Titel/);
  const pick = page.getByRole('button', { name: 'Titel: Fassung wählen' });
  await pick.focus();
  await page.keyboard.press('Enter');
  await expect(deciding(page)).toContainText('1 von 5 · Titel');
  for (let i = 0; i < 9; i++) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => !!document.activeElement?.closest('.wl-conflict'))).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(deciding(page)).toHaveCount(0);
  await expect(pick).toBeFocused();
  await page.keyboard.press('Enter');
  await askCode(page);
  expect(await page.evaluate(() => [...document.querySelectorAll('.wl-connect:not(.wl-conflict)')].some((d) => { const r = d.getBoundingClientRect(); return d.contains(document.elementFromPoint(r.left + r.width / 2, r.top + 30)); }))).toBe(true);
});

/** Ein Bild (400 × 300) und eine Textdatei, deren Dateien hier fehlen, darunter und darüber viel Text. */
const withMissingFiles = (page: Page) =>
  page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    const canvas = Object.assign(document.createElement('canvas'), { width: 400, height: 300 });
    canvas.getContext('2d')!.fillRect(0, 0, 400, 300);
    const png = await new Promise<Blob>((r) => canvas.toBlob((b) => r(b!), 'image/png'));
    const files = [new File([png], 'Plan.png', { type: 'image/png' }), new File([Array.from({ length: 12 }, (_, i) => `Zeile ${i}`).join('\n')], 'Liste.txt', { type: 'text/plain' })];
    const hashes: string[] = [];
    for (const f of files) hashes.push((await api.addAttachment(f)).attachment.hash);
    hashes.forEach((h) => api.testing.attachmentAway(h));
    const line = (id: string) => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text: id, styles: {} }], children: [] });
    const file = (type: string, i: number) => ({ id: type, type, props: { url: `attachment:${hashes[i]}`, name: files[i].name, caption: '' }, children: [] });
    const { id } = await api.createDocument('Europe/Berlin');
    await api.setTitle(id, 'Fehlende Dateien');
    await api.saveDocument(id, [...Array.from({ length: 4 }, (_, i) => line(`oben-${i}`)), file('image', 0), file('textFile', 1), ...Array.from({ length: 40 }, (_, i) => line(`unten-${i}`))]);
    return hashes;
  });

test('Anhang kommt an, während darunter getippt wird: Er erscheint, die Zeile bleibt stehen', async ({ page }) => {
  await page.goto('/');
  const hashes = await withMissingFiles(page);
  await put(page, { peers: [peer({ connected: false })] });
  await page.getByRole('button', { name: 'Personen', exact: true }).click();
  await page.getByRole('button', { name: 'Timeline', exact: true }).click();
  await page.getByText('Fehlende Dateien').first().click();
  const hints = page.locator('.wl-file__missing');
  await expect(hints).toHaveText(Array(2).fill('Fehlt hier noch. Liegt die Datei auf „Mac“, kommt sie, sobald beide Geräte verbunden sind.'));
  const row = page.locator('.wl-editor .bn-block[data-id="unten-1"] .bn-inline-content');
  await row.click();
  await page.waitForFunction(() => getSelection()?.anchorNode?.parentElement?.closest('.bn-editor'));
  await page.keyboard.press('End');
  await page.keyboard.type(' a');
  for (const [i, hash] of hashes.entries()) {
    const top = (await row.boundingBox())!.y;
    await page.evaluate((h) => (window as unknown as Win).__weileApi.testing.attachmentArrived(h), hash);
    await expect(hints).toHaveCount(1 - i);
    expect((await row.boundingBox())!.y).toBeCloseTo(top, 0);
  }
  const image = page.locator('.wl-editor [data-content-type="image"] img');
  await expect(image).toBeVisible();
  expect((await image.boundingBox())!.height).toBeGreaterThan(200);
  await expect(page.locator('.wl-file__text')).toContainText('Zeile 11');
  await page.keyboard.type('b');
  await expect(row).toHaveText('unten-1 ab');
});

test('Fehlende Datei, langer Gerätename ohne Leerstelle: Die Seite wird nicht breiter als das Fenster (360 px)', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await page.goto('/');
  await withMissingFiles(page);
  await put(page, { peers: [peer({ connected: false, name: 'Arbeitszimmerrechner'.repeat(5) })] });
  await page.getByRole('button', { name: 'Personen', exact: true }).click();
  await page.getByRole('button', { name: 'Timeline', exact: true }).click();
  await page.getByText('Fehlende Dateien').first().click();
  const hints = page.locator('.wl-file__missing');
  await expect(hints).toHaveCount(2);
  await expect(hints.first()).toContainText('Arbeitszimmer');
  for (const hint of await hints.all()) expect(await hint.evaluate((x) => x.scrollWidth - x.clientWidth)).toBeLessThanOrEqual(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
});

for (const width of [480, 700, 1200])
  test(`Mehrere Notizen zum Termin: Kommt die Zeile dazu, rückt nichts (${width} px)`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    const item = await openNote(page);
    const before = [(await page.locator('.wl-doc__toolbar').boundingBox())!.height, (await item.boundingBox())!.y];
    await page.evaluate(async () => {
      const api = (window as unknown as Win).__weileApi;
      const at = Date.now();
      const event = { uid: 'u', instance: 0, startAt: at, endAt: at + 3_600_000, allDay: false, tz: '', summary: 'Planung', location: '', description: '', attendees: [] };
      const { id: cal } = api.putCalendar('Arbeit', [event]);
      const other = await api.createDocument('Europe/Berlin');
      await api.setTitle(other.id, 'Protokoll der gemeinsamen Planung für das nächste Vierteljahr mit allen Beteiligten');
      for (const id of [[...api.openDocuments.keys()][0], other.id]) await api.linkEventNote(cal, 'u', 0, id);
    });
    const button = page.getByRole('button', { name: 'Ansehen: 2 Notizen zum Termin' });
    await expect(button).toBeVisible();
    await page.waitForTimeout(300);
    expect([(await page.locator('.wl-doc__toolbar').boundingBox())!.height, (await item.boundingBox())!.y]).toEqual(before);
    await page.keyboard.type('neue ');
    await expect(item).toContainText('neue Spielkarten');
    await button.click();
    const menu = (await page.getByRole('menu').boundingBox())!;
    expect(menu.x).toBeGreaterThanOrEqual(0);
    expect(menu.x + menu.width).toBeLessThanOrEqual(width);
    await page.getByRole('menuitem').click();
    await expect(page.getByLabel('Titel', { exact: true })).toHaveValue(/^Protokoll/);
  });

for (const width of [480, 1200])
  for (const [kind, n] of [['image', 3], ['video', 2]] as const)
    for (const scrolled of [false, true])
      test(`Zustand der Geräte wechselt, während unter ${n} × ${kind} getippt wird: 0 px (${width} px, ${scrolled ? 'geblättert' : 'am Anfang'})`, async ({ page }) => {
        await page.setViewportSize({ width, height: 900 });
        await page.goto('/');
        await page.evaluate(
          async ([kind, n, scrolled]) => {
            const api = (window as unknown as Win).__weileApi;
            const line = (id: string) => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text: id, styles: {} }], children: [] });
            const blocks = [];
            for (let i = 0; i < n; i++) {
              const { url, attachment } = await api.addAttachment(new File([`Datei ${i}`], `Datei ${i}`));
              api.testing.attachmentAway(attachment.hash);
              blocks.push({ id: `d${i}`, type: kind, props: { url, name: `Datei ${i}`, caption: '' }, children: [] });
            }
            const { id } = await api.createDocument('Europe/Berlin');
            await api.setTitle(id, 'Fehlende Dateien');
            await api.saveDocument(id, [...blocks, line('zeile'), ...Array.from({ length: scrolled ? 40 : 0 }, (_, i) => line(`unten-${i}`))]);
          },
          [kind, n, scrolled] as const,
        );
        await put(page, { peers: [peer({ connected: false })] });
        await page.getByRole('button', { name: 'Personen', exact: true }).click();
        await page.getByRole('button', { name: 'Timeline', exact: true }).click();
        await page.getByText('Fehlende Dateien').first().click();
        const hints = page.locator('.wl-file__missing');
        await expect(hints).toHaveCount(n);
        const row = page.locator('.wl-editor .bn-block[data-id="zeile"] .bn-inline-content');
        await row.click();
        await page.waitForFunction(() => getSelection()?.anchorNode?.parentElement?.closest('.bn-editor'));
        await page.keyboard.press('End');
        if (scrolled) await page.evaluate(() => scrollTo(0, 150));
        const top = (await row.boundingBox())!.y;
        for (const [peers, text] of [
          [[peer({ fetchingFiles: true })], 'Gerade werden'],
          [[peer()], 'fehlt auf diesem'],
          [[peer({ connected: false })], 'Liegt die Datei'],
        ] as const) {
          await put(page, { peers: [...peers] });
          await expect(hints.first()).toContainText(text);
          await page.keyboard.type('x');
          expect([text, (await row.boundingBox())!.y - top]).toEqual([text, 0]);
        }
        if (!scrolled) return;
        // Ein anderer Name kann mehr Zeilen brauchen: Dann blättert die Ansicht mit.
        await put(page, { peers: [peer({ connected: false, name: 'Rechner im Arbeitszimmer '.repeat(8) })] });
        await expect(hints.first()).toContainText('Arbeitszimmer');
        expect((await row.boundingBox())!.y).toBeCloseTo(top, 0);
      });

test('Zwei Notizen zum Termin bei 1280 px: Die übrigen Knöpfe behalten ihre Beschriftung, das Datum im Menü ist ganz zu sehen', async ({ page }) => {
  await openNote(page);
  await page.evaluate(async () => {
    const api = (window as unknown as Win).__weileApi;
    const other = await api.createDocument('Europe/Berlin');
    await api.setTitle(other.id, 'Protokoll der gemeinsamen Planung für das nächste Vierteljahr mit allen Beteiligten');
    for (const id of [[...api.openDocuments.keys()][0], other.id]) await api.linkEventNote('k', 'u', 0, id);
  });
  const bar = page.locator('.wl-doc__toolbar');
  await expect(bar.getByText('Termin: 2')).toBeVisible();
  for (const name of ['Zurück', 'Historie', 'Schließen']) expect((await bar.getByText(name, { exact: true }).boundingBox())!.width).toBeGreaterThan(30);
  for (const width of [1280, 480]) {
    await page.setViewportSize({ width, height: 800 });
    await bar.getByRole('button', { name: 'Ansehen: 2 Notizen zum Termin' }).click();
    const [note, menu] = [page.locator('.wl-menu__note'), page.getByRole('menu')];
    expect(await note.evaluate((x) => x.scrollWidth <= x.clientWidth)).toBe(true);
    const [a, b] = [(await note.boundingBox())!, (await menu.boundingBox())!];
    expect(a.x + a.width).toBeLessThanOrEqual(b.x + b.width);
    await page.keyboard.press('Escape');
  }
});

test.describe('Mail-Eingang auf zwei Geräten', () => {
  test.use({ viewport: { width: 400, height: 760 } });
  const LONG = 'Arbeitszimmer-Windows-Rechner-von-Maximiliane-Oberhuber-Schützenverein-2026';

  const setUp = (page: Page, enabled: boolean) =>
    page.evaluate(
      async ({ enabled, name }) => {
        const api = (window as unknown as Win).__weileApi;
        await api.saveMailInbox({ enabled, host: 'imap.example.org', port: 993, username: 'notizen', allowedSenders: ['ich@example.org'] }, 'geheim');
        api.putMailOthers([{ deviceId: 'a', name }]);
      },
      { enabled, name: LONG },
    );

  test('Rückfrage: Escape behält alles, der Fokus kehrt zurück; nichts ragt hinaus', async ({ page }) => {
    await page.goto('/');
    await setUp(page, false);
    await page.keyboard.press('Control+,');
    await page.getByRole('checkbox', { name: 'Mails abrufen' }).check();
    const password = page.getByLabel('Passwort');
    await password.fill('anderes');
    await password.press('Enter');
    const dialog = page.getByRole('dialog', { name: 'Mail-Eingang' });
    await expect(dialog).toContainText(`„${LONG}“ holt schon Mails ab.`);
    // Eine gehaltene Eingabetaste oder weiteres Tippen antwortet nicht und landet nirgends.
    await page.keyboard.type('verirrt');
    await page.keyboard.press('Enter');
    await expect(dialog).toBeVisible();
    expect(await dialog.evaluate((d) => d.scrollWidth - d.clientWidth)).toBe(0);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(password).toBeFocused();
    await expect(password).toHaveValue('anderes');
    const save = page.getByRole('button', { name: 'Speichern' });
    await save.click();
    await dialog.getByRole('button', { name: 'Dort ausschalten' }).click();
    await expect(page.getByText('Wird dort ausgeschaltet, sobald es verbunden ist.')).toBeVisible();
    await expect(save).toBeFocused();
  });

  test('Ausgeschaltet: Die Meldung führt zum Abschnitt, auch wenn die Einstellungen erst laden', async ({ page }) => {
    await page.goto('/');
    await setUp(page, true);
    // Was darüber steht, kommt später und schiebt.
    await page.evaluate(() => {
      const api = (window as unknown as Win).__weileApi;
      const read = api.language;
      const open = new Promise<void>((done) => ((window as unknown as { __go: () => void }).__go = done));
      api.language = async () => (await open, read());
      api.turnMailOff('PC');
    });
    const notice = page.getByText('Der Mail-Eingang ist hier jetzt aus: Er läuft auf einem anderen Gerät.');
    await expect(notice).toHaveCount(1);
    await page.locator('.wl-notice--float').getByRole('button', { name: 'Einstellungen' }).click();
    await expect(notice).toHaveCount(0);
    const heading = page.getByRole('heading', { name: 'Mail-Eingang' });
    await expect(heading).toBeFocused();
    const free = () => page.evaluate(() => document.getElementById('wl-settings-mail')!.getBoundingClientRect().top - document.querySelector('.wl-topbar')!.getBoundingClientRect().bottom);
    const inPlace = async () => {
      await expect.poll(free).toBeGreaterThanOrEqual(0);
      await expect.poll(free).toBeLessThan(60);
    };
    await inPlace();
    await page.evaluate(() => (window as unknown as { __go: () => void }).__go());
    await expect(page.getByLabel('Oberfläche')).toBeAttached();
    await inPlace();
  });
});
