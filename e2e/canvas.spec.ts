import { expect, test, type Page } from '@playwright/test';

// Ziehen, Zoomen und Pfeile brauchen echte Maße; jsdom kennt keine.
test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

const canvas = (page: Page) => page.locator('.wl-canvas');
const card = (page: Page, text: string) => page.locator('.wl-canvas__card', { hasText: text });
const box = async (page: Page, text: string) => (await card(page, text).boundingBox())!;

async function openNew(page: Page) {
  await page.goto('/');
  await page.getByRole('button', { name: 'Was neu angelegt wird' }).click();
  await page.getByRole('menuitem', { name: /Canvas/ }).click();
  await canvas(page).waitFor();
}
async function write(page: Page, x: number, y: number, text: string) {
  const area = (await canvas(page).boundingBox())!;
  await page.mouse.dblclick(area.x + x, area.y + y);
  await page.getByLabel('Text der Karte').fill(text);
  await page.keyboard.press('Escape');
}
async function drag(page: Page, from: [number, number], to: [number, number]) {
  await page.mouse.move(...from);
  await page.mouse.down();
  await page.mouse.move((from[0] + to[0]) / 2, (from[1] + to[1]) / 2, { steps: 4 });
  await page.mouse.move(...to, { steps: 4 });
  await page.mouse.up();
}

test('Karten schreiben, verbinden, verschieben, zurücknehmen; nach dem Öffnen steht alles noch da', async ({ page }) => {
  await openNew(page);
  await page.getByPlaceholder('Titel (optional)').fill('Fest');
  await write(page, 250, 200, 'Sommerfest');
  await write(page, 700, 350, 'Musik klären');

  // Pfeil vom Griff rechts zur anderen Karte.
  const a = await box(page, 'Sommerfest');
  const b = await box(page, 'Musik klären');
  await page.mouse.move(a.x + 30, a.y + 10);
  await drag(page, [a.x + a.width, a.y + a.height / 2], [b.x + 40, b.y + 15]);
  await expect(page.getByRole('img', { name: 'Pfeil von „Sommerfest“ zu „Musik klären“' })).toHaveCount(1);

  // Karte ziehen: Der Pfeil folgt, und „Rückgängig“ holt sie zurück.
  const line = page.locator('.wl-canvas__line');
  const before = await line.getAttribute('d');
  await drag(page, [b.x + 100, b.y + 15], [b.x + 100, b.y + 135]);
  const moved = await box(page, 'Musik klären');
  expect(Math.abs(moved.y - b.y - 120)).toBeLessThan(6);
  expect(await line.getAttribute('d')).not.toBe(before);
  await page.keyboard.press('Control+z');
  expect((await box(page, 'Musik klären')).y).toBeCloseTo(b.y, 0);

  // Notiz als Karte.
  await page.getByRole('button', { name: '+ Notiz einfügen' }).click();
  await page.getByPlaceholder('Notiz oder Thema suchen …').fill('Wattturnier Planung');
  await page.getByRole('option', { name: /Wattturnier Planung/ }).first().click();
  await expect(card(page, 'Wattturnier Planung')).toHaveCount(1);

  await page.getByRole('button', { name: 'Schließen' }).first().click();
  const entry = page.locator('.wl-entry', { hasText: 'Fest' }).filter({ has: page.locator('.wl-kind') });
  await expect(entry).toHaveCount(1);
  await entry.click();
  await expect(page.locator('.wl-canvas__card')).toHaveCount(3);
  await expect(page.locator('.wl-canvas__edge')).toHaveCount(1);
});

test('Fläche verschieben und zoomen ändert die Karten nicht', async ({ page }) => {
  await openNew(page);
  await write(page, 300, 200, 'Anker');
  const area = (await canvas(page).boundingBox())!;
  const start = await box(page, 'Anker');
  await drag(page, [area.x + 600, area.y + 400], [area.x + 500, area.y + 300]);
  const panned = await box(page, 'Anker');
  expect(Math.round(panned.x - start.x)).toBe(-100);
  expect(Math.round(panned.y - start.y)).toBe(-100);
  await page.getByRole('button', { name: 'Vergrößern' }).click();
  expect((await box(page, 'Anker')).width).toBeCloseTo(start.width * 1.25, 0);
  await page.mouse.move(area.x + 300, area.y + 300);
  await page.mouse.wheel(0, -120);
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
  // Auch bei anderem Zoom bleibt die Karte beim Ziehen unter dem Zeiger.
  const at = await box(page, 'Anker');
  await drag(page, [at.x + 60, at.y + 15], [at.x + 160, at.y + 115]);
  const now = await box(page, 'Anker');
  expect(Math.abs(now.x - at.x - 100)).toBeLessThan(8);
  expect(Math.abs(now.y - at.y - 100)).toBeLessThan(8);
});

test('Ein Doppelklick auf eine Notizkarte öffnet die Notiz', async ({ page }) => {
  await openNew(page);
  await page.getByRole('button', { name: '+ Notiz einfügen' }).click();
  await page.getByPlaceholder('Notiz oder Thema suchen …').fill('Meeting Team');
  await page.getByRole('option', { name: /Meeting Team/ }).first().click();
  await card(page, 'Meeting Team').dblclick();
  await expect(page.getByPlaceholder('Titel (optional)')).toHaveValue('Meeting Team');
});
