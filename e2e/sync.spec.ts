import { expect, test, type Page } from '@playwright/test';
import type { MemoryApiExtras } from '../src/api/memory';
import type { SyncStatus, WeileApi } from '../src/api/types';
import { syncStatus } from '../src/test/sync';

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
