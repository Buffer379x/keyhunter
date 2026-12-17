import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { navTo, openFilters, saveSettings, signInToFixture } from '../helpers';

// 1.5.0: the Xbox Store of the target country as an offer source with its discounts, the filter "Store-Preise" and the
// Preisradar that opens games like the wishlist and shows flags. Seeded prices (no route mocks): Forza Horizon 5 at
// 17,49 € instead of 69,99 €, Lichtungsfall 29,99 € instead of 99,99 €, Teststadt Chroniken 29,99 € without a discount.
// The file name puts it first: fixture-prices.spec.ts switches the target country, which drops the store prices of the
// old market for good (the fixture runs no shop workers that would read the store again).

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
});

const main = (page: Page) => page.getByRole('main');
const row = (page: Page, name: string) => main(page).locator('table.wl tbody tr', { has: page.getByText(name, { exact: true }) });

test('1.5.0: the wishlist shows the store price with the struck regular price and the green %', async ({ page }) => {
  const forza = row(page, 'Forza Horizon 5');
  await expect(forza.getByRole('img', { name: /^Xbox Store: −75 % bis \d\d\.\d\d\., regulär 69,99\s€$/ })).toBeVisible();
  await expect(forza.locator('td.c-de')).toContainText('17,49 €');
  await expect(forza.locator('td.c-de .price.struck')).toHaveText('69,99 €');
  await expect(forza.locator('td.c-de')).toContainText('Xbox Store');
  // A regular store price has no % and nothing struck.
  const teststadt = row(page, 'Teststadt Chroniken');
  await expect(teststadt.locator('.wish-sale')).toHaveCount(0);
  await expect(teststadt.locator('td.c-de .price.struck')).toHaveCount(0);

  // "Store-Preise": only games with a current store price; the first price column is the store with its discount.
  const panel = await openFilters(page);
  await panel.getByRole('radio', { name: 'Store-Preise' }).check();
  await panel.getByRole('button', { name: 'Filter schließen' }).click();
  await expect(main(page).locator('table.wl tbody tr')).toHaveCount(3);
  await expect(main(page).locator('table.wl thead')).toContainText('Xbox Store DE');
  await expect(teststadt.locator('td.c-de')).toContainText('kein Rabatt');
  await expect(row(page, 'Lichtungsfall').locator('td.c-de')).toContainText(/99,99\s€.*−70 % bis/);
  // Preis VPN and Bestpreis stay the comparison of every shop.
  await expect(forza.locator('td.c-world')).toContainText('12,99 €');
  await expect(forza.locator('td.c-best')).toContainText('12,99 €');
  expect((await new AxeBuilder({ page }).include('main').analyze()).violations).toEqual([]);
});

test('1.5.0: the game page and the offers name the Xbox Store as best price in DE', async ({ page }) => {
  await row(page, 'Forza Horizon 5')
    .getByRole('button', { name: /Details zu Forza Horizon 5/ })
    .click();
  await expect(page.getByRole('heading', { name: /^Forza Horizon 5/, level: 1 }).getByRole('img', { name: /^Xbox Store: −75 %/ })).toBeVisible();
  const compare = page.getByRole('group', { name: 'Preisvergleich' });
  await expect(compare).toContainText('Bester Preis · DE');
  await expect(compare).toContainText('17,49 €');
  await expect(compare.locator('.big-was')).toContainText('69,99 €');
  await expect(compare).toContainText(/Rabatt −75 % bis/);
  await expect(compare).toContainText('Xbox Store · Deutschland · offizieller Store');
  await expect(page.getByRole('link', { name: /^Im Xbox Store öffnen/ })).toHaveAttribute('href', 'https://www.xbox.com/games/store/-/9NKX70BBCDRN');
  // The cheapest key with VPN stays the comparison.
  await expect(compare).toContainText('Günstigste Region · VPN');

  await page.getByRole('tab', { name: /^Angebote/ }).click();
  const store = page.getByRole('table', { name: 'Angebote nach Preis' }).locator('tbody tr', { hasText: 'Xbox Store' });
  await expect(store).toContainText('Microsoft · offizieller Store');
  await expect(store).toContainText('in DE kaufbar');
  await expect(store).toContainText(/−75 % bis/);
  await expect(store.locator('.price.struck')).toHaveText('69,99 €');
  await expect(store).toHaveClass(/best/);
  await expect(store.getByRole('link', { name: /^Zum Store/ })).toHaveAttribute('rel', 'noopener noreferrer');
  expect((await new AxeBuilder({ page }).include('main').analyze()).violations).toEqual([]);
});

async function openWith(page: Page, mode: 'Button' | 'Titel' | 'Cover') {
  await navTo(page, 'Allgemein');
  await page.getByRole('radiogroup', { name: 'Detailseite öffnen über', exact: true }).getByRole('radio', { name: mode, exact: true }).click();
  await saveSettings(page);
  await page.goto('/');
  await expect(main(page).getByRole('heading', { name: 'Preisradar', level: 1 })).toBeVisible();
}

test('1.5.0: the Preisradar opens a game as the setting says and shows the flags of its prices', async ({ page }) => {
  await page.goto('/');
  const tile = main(page).locator('.rd-tile').first();
  const range = page.getByRole('region', { name: /^Preislage/ });
  // Flags instead of region names: the store in Deutschland, the key with VPN in Indien.
  await expect(tile.getByRole('img', { name: 'Deutschland' })).toBeVisible();
  await expect(tile.getByRole('img', { name: 'Indien' })).toBeVisible();
  await expect(range.locator('.rd-row-value .reg').first()).toBeVisible();
  await expect(tile.getByRole('img', { name: /^Xbox Store: −75 %/ })).toBeVisible();

  // Button (the default): only the details buttons open the game, title and cover are plain.
  await expect(tile.getByRole('button', { name: 'Details zu Forza Horizon 5' })).toBeVisible();
  await expect(range.getByRole('button', { name: 'Details zu Forza Horizon 5' })).toBeVisible();
  await expect(range.getByRole('button', { name: 'Forza Horizon 5', exact: true })).toHaveCount(0);

  try {
    await openWith(page, 'Cover');
    await expect(tile.locator('button.cover-open')).toHaveAccessibleName('Details zu Forza Horizon 5');
    await expect(tile.locator('button.title-open')).toHaveCount(0);
    await expect(main(page).locator('.rd-open')).toHaveCount(0);
    await tile.locator('button.cover-open').click();
    await expect(page.getByRole('heading', { name: /^Forza Horizon 5/, level: 1 })).toBeVisible();

    await openWith(page, 'Titel');
    await expect(range.getByRole('button', { name: 'Forza Horizon 5', exact: true })).toBeVisible();
    await expect(main(page).locator('button.cover-open')).toHaveCount(0);
    await range.getByRole('button', { name: 'Forza Horizon 5', exact: true }).click();
    await expect(page.getByRole('heading', { name: /^Forza Horizon 5/, level: 1 })).toBeVisible();
  } finally {
    await openWith(page, 'Button');
  }
  expect((await new AxeBuilder({ page }).include('main').analyze()).violations).toEqual([]);
});

test('1.5.0: the Xbox Store has its own interval without fees and shows in the fetch status', async ({ page }) => {
  const sidebar = page.getByRole('complementary', { name: 'Seitenleiste' });
  await expect(sidebar.locator('.fetch-mini')).toContainText('Xbox Store');
  await navTo(page, 'Key-Shops');
  await page.getByRole('tablist', { name: 'Key-Shops', exact: true }).getByRole('tab', { name: 'Xbox Store', exact: true }).click();
  const panel = page.locator('[id^="shops-panel-"]:not([hidden])');
  const interval = panel.getByLabel('Store-Preise abfragen alle');
  await expect(interval).toBeVisible();
  await expect(panel).toContainText('Keine Gebühren');
  await expect(panel.getByText('Geschätzte Gebühren')).toHaveCount(0);
  await navTo(page, 'Abrufstatus');
  await expect(page.getByRole('main')).toContainText('Xbox Store');
});
