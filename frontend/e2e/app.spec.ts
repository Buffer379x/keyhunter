import { test, expect } from '@playwright/test';
import { saveSettings, signInToFixture, navTo, signOut, settingsCountry } from './helpers';

test('owner can set up, save service fees, use keyboard dialog, and log in again', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await signInToFixture(page);
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.screenshot({ path: 'test-results/wishlist-desktop.png', fullPage: true });
  await navTo(page, 'Allgemein');
  // 0.9.0: Austria counts like Germany (same EU market); outside the EU the offers are only shown.
  await settingsCountry(page).selectOption('AT');
  await expect(page.getByTestId('activation-note')).toHaveCount(0);
  await settingsCountry(page).selectOption('CH');
  await expect(page.getByRole('note').filter({ hasText: 'Die Shop-Preise gelten für Käufe aus der EU. Für Schweiz werden Angebote angezeigt' })).toBeVisible();
  await settingsCountry(page).selectOption('DE');
  await expect(page.getByTestId('activation-note')).toHaveCount(0);
  // Changes stay a draft: leaving the page asks first, and after "Speichern" the wishlist uses the new country.
  await settingsCountry(page).selectOption('FR');
  await navTo(page, 'Wunschliste');
  await page.getByRole('dialog', { name: 'Änderungen speichern?', exact: true }).getByRole('button', { name: 'Speichern', exact: true }).click();
  await expect(page.locator('.wishlist-page .page-head p')).toContainText('Zielland Frankreich');
  await navTo(page, 'Allgemein');
  await settingsCountry(page).selectOption('DE');
  await saveSettings(page);
  await navTo(page, 'Wunschliste');
  await expect(page.locator('.wishlist-page .page-head p')).toContainText('Zielland Deutschland');
  await navTo(page, 'Allgemein');
  await navTo(page, 'Key-Shops');
  const eneba = page.getByRole('tabpanel', { name: /^Eneba/ });
  await eneba.getByRole('switch', { name: /Geschätzte Gebühren berücksichtigen/ }).click();
  await eneba.getByLabel('Geschätzte Gebühren (%)', { exact: true }).fill('2,50');
  await saveSettings(page);
  await page.reload();
  await navTo(page, 'Allgemein');
  await navTo(page, 'Allgemein');
  await expect(settingsCountry(page)).toHaveValue('DE');
  await navTo(page, 'Key-Shops');
  await expect(eneba.getByLabel('Geschätzte Gebühren (%)', { exact: true })).toHaveValue('2,50');
  // 0.8.3: the fee explanation is the popup of the help symbol (before, a dialog).
  const help = eneba.getByRole('button', { name: 'Hilfe zu Gebühren', exact: true });
  await expect(help).toHaveAccessibleDescription(/Aufschlag in Prozent auf den Grundpreis/);
  await help.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('tooltip').filter({ hasText: 'Ein Schätzwert ersetzt weder' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('tooltip')).toHaveCount(0);
  await expect(help).toBeFocused();
  await page.locator('#main-content').focus();
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({ path: 'test-results/settings-desktop.png', fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: 'test-results/settings-mobile.png', fullPage: true });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.setViewportSize({ width: 320, height: 800 });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await signOut(page);
  await expect(page.getByRole('button', { name: 'Anmelden', exact: true })).toBeVisible();
  await page.getByLabel('Passphrase', { exact: true }).fill('browser test passphrase only');
  await page.getByLabel('Passphrase', { exact: true }).press('Enter');
  // 1.4.0: after signing out, the start page is the Preisradar.
  await expect(page.getByRole('heading', { name: 'Preisradar', level: 1, exact: true })).toBeVisible();
  expect(errors).toEqual([]);
});

test('owner replaces and removes the IGDB credentials from settings', async ({ page }) => {
  await signInToFixture(page);
  await navTo(page, 'Allgemein');
  await navTo(page, 'Spieleindex');
  const igdb = page.getByRole('region', { name: 'IGDB-Zugang' });
  await igdb.getByLabel('Client-ID', { exact: true }).fill('browser-fixture-client');
  await igdb.getByLabel('Client Secret', { exact: true }).fill('browser-fixture-secret');
  const update = page.waitForRequest(r => r.url().endsWith('/settings/igdb') && r.method() === 'PUT');
  await igdb.getByRole('button', { name: 'Prüfen und speichern' }).click();
  expect((await update).postDataJSON()).toEqual({
    client_id: 'browser-fixture-client',
    client_secret: 'browser-fixture-secret',
  });
  await expect(page.locator('.toast-pop').filter({ hasText: 'IGDB-Zugang gespeichert und geprüft.' })).toBeVisible();
  await expect(igdb.getByLabel('Client Secret', { exact: true })).toHaveValue('');
  await page.reload();
  await expect(igdb.getByLabel('Client-ID', { exact: true })).toHaveValue('');
  await expect(igdb.getByLabel('Client Secret', { exact: true })).toHaveValue('');
  await igdb.getByRole('button', { name: 'Zugang entfernen' }).click();
  await igdb.getByRole('button', { name: 'Entfernen bestätigen' }).click();
  await expect(igdb.getByText('Nicht eingerichtet', { exact: true })).toBeVisible();
  await expect(igdb.getByRole('button', { name: 'Zugang entfernen' })).toHaveCount(0);
});
