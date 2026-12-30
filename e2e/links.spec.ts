import { expect, test } from '@playwright/test';

test.use({ locale: 'de-DE', viewport: { width: 1280, height: 800 } });

test('Adresse in eine leere Zeile einfügen, Tags vergeben, im Reiter danach filtern', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.goto('/');
  await page.evaluate(() => {
    (window as unknown as { __weileApi: { pages: Map<string, string> } }).__weileApi.pages.set('https://a.example/x', '<title>Alpha</title><meta name="description" content="Erster">');
  });
  await page.getByRole('button', { name: '+ Neu', exact: true }).click();
  await page.locator('.wl-editor .ProseMirror').click();
  await page.evaluate(() => navigator.clipboard.writeText('https://a.example/x'));
  await page.keyboard.press('ControlOrMeta+V');
  const card = page.locator('.wl-link--card');
  await expect(card).toContainText('Alpha');
  await page.keyboard.type('danach');
  await expect(page.locator('.wl-editor')).toContainText('danach');

  await card.getByRole('button', { name: /Weitere Aktionen/ }).click();
  await page.getByRole('menuitem', { name: 'Bearbeiten' }).click();
  await page.getByRole('textbox', { name: 'Tags' }).fill('rezepte');
  await page.keyboard.press('Enter');
  await expect(card).toContainText('#rezepte');
  await expect(page.getByText('Gespeichert', { exact: true })).toBeVisible();

  await page.getByRole('button', { name: 'Links', exact: true }).click();
  await expect(page.locator('.wl-links__list .wl-link')).toHaveCount(2);
  await page.getByRole('group', { name: 'Nach Tag filtern' }).getByRole('button', { name: '#rezepte' }).click();
  await expect(page.locator('.wl-links__list .wl-link')).toHaveCount(1);
  await expect(page.locator('.wl-links__list')).toContainText('Alpha');
});
