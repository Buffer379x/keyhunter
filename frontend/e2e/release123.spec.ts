import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { openFilters, mockPriceBadges, signInToFixture } from './helpers';
import { backToList, removeCurrent, wishlistRows, wishlistTable } from './detail-helpers';

async function addForza(page: Page) {
  await page.getByRole('searchbox', { name: 'Nach Spielen suchen', exact: true }).fill('forza');
  await page.getByRole('region', { name: 'Suchergebnisse' }).getByRole('button', { name: 'Forza Horizon 5 (Xbox Series X|S) vormerken', exact: true }).click();
  await expect(page).toHaveURL(/[?&]item=/);
}

const badge = (region: string, world: { cents: number; region: string; fits_target?: boolean }) => {
  const now = Math.floor(Date.now() / 1000);
  return {
    state: 'price',
    cents: 2490,
    source: 'eneba',
    region,
    observed_at: now - 3600,
    checked_at: now - 3600,
    stale: false,
    pending: false,
    trend: [],
    world: { source: 'driffle', observed_at: now - 3600, fits_target: false, activation: 'unknown', ...world },
  };
};

test('1.2.3: Preis DE carries the flag of its region (Europe, Global), Preis VPN names the price that needs a VPN', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
  await addForza(page);
  const id = new URL(page.url()).searchParams.get('item')!;
  let current = badge('Europe', { cents: 1290, region: 'Argentina' });
  await mockPriceBadges(page, () => ({ [id]: current }));
  await backToList(page);
  const table = wishlistTable(page);
  await expect(table.locator('thead th').nth(1)).toHaveText(/^Preis [A-Z]{2}$/);
  await expect(table.locator('thead th').nth(2)).toHaveText('Preis VPN');
  const row = wishlistRows(page).first();
  // The key without VPN is a Europe key: its flag stands before the price.
  await expect(row.locator('.c-de .reg')).toHaveAttribute('data-code', 'EU');
  await expect(row.locator('.c-de')).toContainText('24,90');
  // Cheaper with a VPN: Argentina.
  await expect(row.locator('.c-world .reg')).toHaveAttribute('data-code', 'AR');
  await expect(row.locator('.c-world')).toContainText('12,90');
  await expect(row.locator('.c-world .world-cell')).toHaveAttribute('title', /^Günstigste Region weltweit \(mit VPN\): Argentinien\./);
  await openFilters(page);
  await expect(page.getByRole('radiogroup', { name: 'Anzeigen', exact: true }).getByRole('radio', { name: /^Mit VPN günstiger/ })).toBeVisible();
  await page.keyboard.press('Escape');

  // A Global key without VPN is the cheapest: the globe before Preis DE, and Preis VPN shows it on green ground.
  current = badge('Global', { cents: 990, region: 'Global', fits_target: true });
  current.cents = 990;
  await page.reload();
  await expect(row.locator('.c-de .reg')).toHaveAttribute('data-code', 'GL');
  await expect(row.locator('.c-world .home-best')).toHaveAttribute('title', /^Ohne VPN am günstigsten: Global\./);
  await expect(row.locator('.c-world')).toContainText('ohne VPN am günstigsten');

  // A tie: a Europe key without VPN costs as much as the Argentina key. The green box names the key without VPN.
  current = badge('Europe', { cents: 990, region: 'Argentina' });
  current.cents = 990;
  await page.reload();
  await expect(row.locator('.c-world .home-best .reg')).toHaveAttribute('data-code', 'EU');
  await expect(row.locator('.c-world .home-best')).toHaveAttribute('title', /^Ohne VPN am günstigsten: Europa\./);

  // Only a last known price without VPN: no comparison, the cheapest region shows plainly, not on green ground.
  current = { ...badge('Europe', { cents: 1290, region: 'Argentina' }), cents: 500, stale: true };
  await page.reload();
  await expect(row.locator('.c-world .home-best')).toHaveCount(0);
  await expect(row.locator('.c-world .world-cell .reg')).toHaveAttribute('data-code', 'AR');
  await expect(row.locator('.c-world')).toContainText('12,90');

  await page.unrouteAll({ behavior: 'ignoreErrors' });
  await row.getByRole('button', { name: /^Details zu / }).click();
  await removeCurrent(page);
});

test('1.2.3: the cart switches between DE and VPN', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
  const { csrf_token: csrf } = await (await page.request.get('/api/v1/me')).json();
  const headers = { 'X-CSRF-Token': csrf, Origin: new URL(page.url()).origin };
  const id = (await (await page.request.post('/api/v1/wishlist', { headers, data: { igdb_id: 1001, platform_id: 169 } })).json()).item.id;
  expect((await page.request.post('/api/v1/cart', { headers, data: { wish_id: id } })).status()).toBe(201);
  try {
    await page.goto('/?view=cart');
    const scope = page.getByRole('radiogroup', { name: /^Preisgrundlage für / });
    await expect(scope.getByRole('radio')).toHaveText([/^[A-Z]{2}$/, 'VPN']);
    await expect(scope.getByRole('radio', { name: 'VPN', exact: true })).toBeChecked();
  } finally {
    await page.request.delete(`/api/v1/wishlist/${id}`, { headers });
  }
});
