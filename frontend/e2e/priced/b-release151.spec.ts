import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { openFilters, signInToFixture } from '../helpers';

// 1.5.1 on the seeded prices: the discount filter, the Xbox Store in the cart, the toolbar of the Preisradar and the reach
// of an alarm. Forza Horizon 5: store 17,49 € (instead of 69,99 €), cheapest region 12,99 € (Indien). Runs before
// fixture-prices.spec.ts, which drops the store prices; every change is taken back.

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
});

const main = (page: Page) => page.getByRole('main');
const rows = (page: Page) => main(page).locator('table.wl tbody tr');
const open = (page: Page, name: string) =>
  rows(page)
    .filter({ has: page.getByText(name, { exact: true }) })
    .getByRole('button', { name: new RegExp(`Details zu ${name}`) })
    .click();

test('1.5.1: "Nur mit Rabatt im Xbox Store" adds to "Store-Preise", and the store is a cheapest shop', async ({ page }) => {
  const panel = await openFilters(page);
  await panel.getByRole('radio', { name: 'Store-Preise' }).check();
  await expect(rows(page)).toHaveCount(3);
  await panel.getByRole('checkbox', { name: 'Nur mit Rabatt im Xbox Store' }).check();
  await expect(rows(page)).toHaveCount(2);
  await expect(panel.getByText('Wunschliste · 2 aktiv')).toBeVisible();
  // On its own it works too, and it stays after a reload.
  await panel.getByRole('radio', { name: 'Alle', exact: true }).check();
  await expect(rows(page)).toHaveCount(2);
  await page.reload();
  await expect(rows(page)).toHaveCount(2);
  await openFilters(page);
  await panel.getByRole('checkbox', { name: 'Nur mit Rabatt im Xbox Store' }).uncheck();
  await panel.getByRole('checkbox', { name: 'Xbox Store', exact: true }).check();
  await expect(rows(page)).toHaveCount(3);
  await panel.getByRole('button', { name: 'Zurücksetzen', exact: true }).click();
  await expect(rows(page)).toHaveCount(7);
});

test('1.5.1: the toolbar of the Preisradar searches its games, the filter button stands last', async ({ page }) => {
  await page.goto('/');
  const box = page.getByRole('region', { name: 'Spiele', exact: true });
  const search = box.getByRole('searchbox', { name: 'Preisradar filtern' });
  await expect(box.locator('.rd-row')).toHaveCount(3);
  await search.fill('forza');
  await expect(box.locator('.rd-row')).toHaveCount(1);
  const [field, button] = await Promise.all([box.locator('.filter-search').boundingBox(), box.getByRole('button', { name: 'Filter' }).boundingBox()]);
  expect(button!.x).toBeGreaterThan(field!.x + field!.width);
  expect(field!.width).toBeGreaterThan(800);
  // The text is still there after a visit to a game.
  await box.locator('.rd-tile').getByRole('button', { name: 'Details zu Forza Horizon 5' }).click();
  await expect(page.getByRole('heading', { name: /^Forza Horizon 5/, level: 1 })).toBeVisible();
  await page.goto('/');
  await expect(search).toHaveValue('forza');
  await search.fill('gibt es nicht');
  await expect(box).toContainText('Kein Spiel passt zu diesem Filter.');
  await search.fill('');
  expect((await new AxeBuilder({ page }).include('main').analyze()).violations).toEqual([]);
});

test('1.5.1: the cart buys in the Xbox Store with its discount and without fees', async ({ page }) => {
  await open(page, 'Forza Horizon 5');
  await page.getByRole('button', { name: 'In den Warenkorb', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Im Warenkorb', exact: true })).toBeVisible();
  try {
    await page.goto('/?view=cart');
    const line = page.getByRole('table', { name: 'Spiele im Warenkorb' }).locator('tbody tr');
    const shop = line.getByLabel('Shop für Forza Horizon 5');
    await expect(line.locator('.c-total')).toHaveText(/12,99\s€|1\d,\d\d\s€/);
    await shop.selectOption('xbox');
    await expect(line.locator('.c-key')).toContainText(/17,49\s€/);
    await expect(line.locator('.c-key .price.struck')).toHaveText(/69,99\s€/);
    await expect(line.locator('.c-key')).toContainText(/−75 % bis/);
    await expect(line.locator('.c-fee')).toHaveText('keine');
    await expect(line).toContainText('Deutschland · direkt im Store');
    await expect(line.getByRole('radiogroup')).toHaveCount(0);
    const sums = page.getByRole('list', { name: 'Nach Shops' });
    await expect(sums).toContainText('Xbox Store');
    await expect(sums).toContainText(/−52,50\s€/);
    await expect(page.locator('dd.cart-grand')).toHaveText(/17,49\s€/);
    expect((await new AxeBuilder({ page }).include('main').analyze()).violations).toEqual([]);
    // Back to a key shop: the scope switch is there again.
    await shop.selectOption('driffle');
    await expect(line.getByRole('radiogroup', { name: 'Preisgrundlage für Forza Horizon 5' })).toBeVisible();
    await expect(line.locator('.c-key')).not.toHaveText('');
  } finally {
    await page.goto('/?view=cart');
    await page.getByRole('button', { name: 'Forza Horizon 5 aus dem Warenkorb nehmen' }).click();
    await expect(page.getByText('Der Warenkorb ist leer')).toBeVisible();
  }
});

test('1.5.1: an alarm counts for DE only or with a VPN too', async ({ page }) => {
  await open(page, 'Forza Horizon 5');
  await page.getByRole('tab', { name: 'Alarm' }).click();
  const reach = page.getByRole('radiogroup', { name: 'Gilt für' });
  await expect(reach.getByRole('radio', { name: 'Nur DE' })).toBeChecked();
  await page.getByLabel('Zielpreis', { exact: true }).fill('15');
  await page.getByRole('button', { name: 'Speichern', exact: true }).click();
  const header = page.locator('.game-meta');
  try {
    await expect(header).toContainText(/2,49\s€ über Ziel/);
    await reach.getByRole('radio', { name: 'Auch mit VPN' }).click();
    await page.getByRole('button', { name: 'Speichern', exact: true }).click();
    await expect(header).toContainText('Ziel erreicht');
    await page.reload();
    await expect(reach.getByRole('radio', { name: 'Auch mit VPN' })).toBeChecked();

    await page.goto('/?view=alerts');
    const row = page.getByRole('table', { name: 'Preisalarme nach Abstand' }).locator('tbody tr');
    await expect(row).toContainText('auch mit VPN');
    await expect(row.getByRole('img', { name: 'Indien' })).toBeVisible();
    await expect(row).toContainText(/12,99\s€/);
    await expect(row).toContainText('Ziel erreicht');
    await page.goto('/?view=wishlist');
    await expect(rows(page).filter({ hasText: 'Forza Horizon 5' })).toContainText('Ziel erreicht');
  } finally {
    await page.goto('/?view=wishlist');
    await open(page, 'Forza Horizon 5');
    await page.getByRole('tab', { name: 'Alarm' }).click();
    await page.getByRole('button', { name: 'Alarm entfernen' }).click();
    await expect(page.getByText('Alarmregel entfernt.')).toBeVisible();
  }
});
