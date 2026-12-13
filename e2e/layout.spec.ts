import { expect, test, type Page } from '@playwright/test';

// Kein horizontaler Überlauf in schmalen Fenstern.
// 400 und 680 px: Topbar brach nicht um. 720 px: Editor-Rand (-54 px) ragte über den Dokument-Rand hinaus.
const widths = [400, 680, 720];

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

async function expectNoOverflow(page: Page) {
  const r = await overflow(page);
  expect(r.scrollWidth, `überläuft: ${r.culprits.join(', ')}`).toBeLessThanOrEqual(r.clientWidth);
}

for (const width of widths) {
  test.describe(`${width} px`, () => {
    test.use({ viewport: { width, height: 800 } });

    test.beforeEach(async ({ page }) => {
      await page.goto('/');
      await expect(page.getByText('Architektur context').first()).toBeVisible();
    });

    test('Timeline', async ({ page }) => {
      await expectNoOverflow(page);
    });

    test('Menü der Kopfleiste', async ({ page }) => {
      await page.getByRole('button', { name: 'Weitere Aktionen', exact: true }).click();
      await expect(page.getByRole('menu')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Dokument mit Seitenleiste', async ({ page }) => {
      await page.getByText('Architektur context').first().click();
      await expect(page.locator('.ctx-editor .bn-editor')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Papierkorb', async ({ page }) => {
      await page.getByRole('button', { name: 'Weitere Aktionen', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Papierkorb' }).click();
      await expect(page.getByRole('heading', { name: 'Papierkorb' })).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Personenliste', async ({ page }) => {
      await page.getByRole('button', { name: 'Personen', exact: true }).click();
      await expect(page.getByText('Anna Berger')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Personenseite mit Adresse', async ({ page }) => {
      await page.getByRole('button', { name: 'Personen', exact: true }).click();
      await page.getByText('Anna Berger').click();
      await page.getByRole('button', { name: '+ Adresse' }).click();
      await expect(page.getByLabel('Adresse 1: Straße')).toBeVisible();
      await expectNoOverflow(page);
    });
  });
}

test('@ erwähnt eine Person im Editor; Klick öffnet die Personenseite', async ({ page }) => {
  await page.goto('/');
  await page.getByText('Einkauf').first().click();
  const editor = page.locator('.ctx-editor .bn-editor');
  await expect(editor).toBeVisible();
  await editor.locator('li, p').last().click();
  await page.keyboard.press('End');
  await page.keyboard.type(' @Sepp');
  await expect(page.getByText('Schützenverein · Vorstand · Kassier')).toBeVisible();
  await page.keyboard.press('Enter');
  const chip = editor.locator('.ctx-person', { hasText: 'Sepp Huber' });
  await expect(chip).toBeVisible();
  const side = page.getByRole('complementary', { name: 'Kontext' });
  await expect(side.getByRole('button', { name: /^Sepp Huber Schützenverein/ })).toBeVisible();
  // Zeitlich nah: das Dokument vom selben Tag erwähnt Sepp ebenfalls.
  await expect(side.getByText('gemeinsam: @Sepp Huber')).toBeVisible();
  await chip.click();
  await expect(page.getByRole('heading', { level: 1, name: 'Sepp Huber' })).toBeVisible();
  await expect(page.getByRole('complementary', { name: 'Zur Person' }).getByText('Einkauf')).toBeVisible();
});
