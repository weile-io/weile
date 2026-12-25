import { expect, test, type Page } from '@playwright/test';
import type { MemoryApiExtras } from '../src/api/memory';
import type { WeileApi } from '../src/api/types';

// „Zurück“ aus einer Notiz führt an dieselbe Stelle der Timeline (jsdom kennt kein Scrollen).
test.use({ locale: 'de-DE', viewport: { width: 1000, height: 600 } });

const entry = (page: Page, title: string) => page.locator('.wl-entry', { hasText: title });
/**
 * Oberste sichtbare Zeile und ihr Abstand zum Fensterrand. Nur sie steht fest: Das erste Öffnen einer Notiz lädt die
 * Schrift Inter, und wo sie nicht installiert ist, werden die Zeilen darunter dann etwas höher.
 */
const firstRow = (page: Page) =>
  page.evaluate(() => {
    const under = document.querySelector('.wl-topbar')!.getBoundingClientRect().bottom;
    const row = [...document.querySelectorAll<HTMLElement>('[data-row]')].find((el) => el.getBoundingClientRect().bottom > under)!;
    return { key: row.dataset.row, top: row.getBoundingClientRect().top };
  });
const expectSamePlace = async (page: Page, before: { key?: string; top: number }) => {
  const now = await firstRow(page);
  expect(now.key).toBe(before.key);
  expect(Math.abs(now.top - before.top)).toBeLessThan(2);
  await expect(entry(page, 'Meeting Team')).toBeInViewport();
};

async function openScrolled(page: Page) {
  await page.goto('/');
  await entry(page, 'Meeting Team').waitFor();
  await entry(page, 'Meeting Team').scrollIntoViewIfNeeded();
  await page.waitForTimeout(100); // die Stelle wird mit dem nächsten Bild gemerkt
  expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(100);
  const before = await firstRow(page);
  await entry(page, 'Meeting Team').click();
  await page.locator('.bn-editor').waitFor();
  return before;
}

for (const [name, leave] of [
  ['Zurück', (p: Page) => p.getByRole('button', { name: 'Zurück' }).first().click()],
  ['Schließen', (p: Page) => p.getByRole('button', { name: 'Schließen' }).first().click()],
] as const) {
  test(`${name} zeigt dieselbe Stelle der Timeline`, async ({ page }) => {
    const before = await openScrolled(page);
    await leave(page);
    await entry(page, 'Meeting Team').waitFor();
    await expectSamePlace(page, before);
  });
}

test('Die Stelle bleibt, auch wenn oben inzwischen eine Notiz dazukam', async ({ page }) => {
  const before = await openScrolled(page);
  await page.evaluate(async () => {
    const api = (window as unknown as { __weileApi: WeileApi & MemoryApiExtras }).__weileApi;
    const m = await api.createDocument('Europe/Berlin', Date.now());
    await api.setTitle(m.id, 'Vom anderen Gerät');
  });
  await page.getByRole('button', { name: 'Zurück' }).first().click();
  await entry(page, 'Meeting Team').waitFor();
  await expect(entry(page, 'Vom anderen Gerät')).toHaveCount(1);
  await expectSamePlace(page, before);
});

test('Der Reiter „Timeline“ fängt oben an', async ({ page }) => {
  await openScrolled(page);
  await page.getByRole('button', { name: 'Timeline', exact: true }).click();
  await entry(page, 'Meeting Team').waitFor();
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
});
