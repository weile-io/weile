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

    test('Dokument mit Seitenleiste', async ({ page }) => {
      await page.getByText('Architektur context').first().click();
      await expect(page.locator('.ctx-editor .bn-editor')).toBeVisible();
      await expectNoOverflow(page);
    });

    test('Papierkorb', async ({ page }) => {
      await page.getByRole('button', { name: 'Papierkorb' }).click();
      await expect(page.getByRole('button', { name: 'Papierkorb' })).toHaveAttribute('aria-pressed', 'true');
      await expectNoOverflow(page);
    });
  });
}
