import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { signInToFixture } from './helpers';
import { clearWishlist } from './layout-mocks';
import { openTab, openWishlistRow } from './detail-helpers';

// 1.6.3: the game page says when its next check runs, "Jetzt prüfen" is always in view and works while a search is only
// planned, also inside the popup of a mapping whose product was not fetched yet. The fixture runs no shop workers.

test.afterEach(async ({ page }) => clearWishlist(page));

async function addForza(page: Page) {
  const { csrf_token: csrf } = await (await page.request.get('/api/v1/me')).json();
  const response = await page.request.post('/api/v1/wishlist', {
    data: { igdb_id: 1001, platform_id: 169 },
    headers: { 'X-CSRF-Token': csrf, Origin: new URL(page.url()).origin },
  });
  expect(response.ok()).toBe(true);
  await page.reload();
  await openWishlistRow(page, 'Forza Horizon 5');
  await expect(page.getByRole('heading', { name: 'Forza Horizon 5', level: 1 })).toBeVisible();
}
const line = (page: Page) => page.locator('.next-check');
const fits = (page: Page) => expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

test('1.6.3: "Jetzt prüfen" works while the search of the game is only planned', async ({ page }) => {
  await signInToFixture(page);
  await addForza(page);
  // The first search waits; until 1.6.2 that alone switched "Jetzt prüfen" off.
  await expect(line(page)).toContainText('Nächste Prüfung');
  const button = line(page).getByRole('button', { name: 'Jetzt prüfen' });
  await expect(button).toBeEnabled();
  await button.click();
  await expect(page.getByText(/Abfragen? steh(t|en) jetzt ganz vorne\./)).toBeVisible();
  await expect(line(page).getByRole('button', { name: 'Angefordert' })).toBeDisabled();
  await expect(line(page)).toContainText(/noch \d+ Abfrage/);
  await line(page)
    .getByRole('button', { name: /^Alle Termine/ })
    .click();
  const table = page.getByRole('table', { name: 'Termine der Abfragen dieses Spiels' });
  await expect(table.getByRole('row').filter({ hasText: 'Suche nach Angeboten' }).first()).toContainText('angefordert');
  await page.getByRole('button', { name: 'Weitere Aktionen' }).click();
  await expect(page.getByRole('menuitem')).toHaveText(['Von Wunschliste entfernen']);
});

test('1.6.3: the plan names pauses and blocked shops, fits a phone and is accessible', async ({ page }) => {
  await signInToFixture(page);
  const now = Math.floor(Date.now() / 1000);
  const check = (id: number, patch: Record<string, unknown>) => ({
    id,
    source: 'eneba',
    name: 'Eneba',
    kind: 'product',
    link_id: id,
    region: 'Turkey',
    at: now + 720,
    running: false,
    requested: false,
    hold: null,
    waits: null,
    checked_at: now - 7200,
    last_error: null,
    ...patch,
  });
  await page.route('**/api/v1/wishlist/*/checks', route =>
    route.fulfill({
      json: {
        now,
        checks: [
          check(1, {}),
          check(2, { source: 'driffle', name: 'Driffle', region: null, at: now + 3600, waits: 'retry', checked_at: null }),
          check(3, { kind: 'search', link_id: null, region: null, at: now + 5 * 86_400 }),
          check(4, { hold: 'shop', at: null, last_error: 'network' }),
        ],
      },
    }),
  );
  await addForza(page);
  await expect(line(page)).toContainText('in 12 Min.');
  await expect(line(page)).toContainText('zuletzt vor 2 Std.');
  await line(page).getByRole('button', { name: 'Alle Termine (4)' }).click();
  const rows = page.getByRole('table', { name: 'Termine der Abfragen dieses Spiels' }).locator('tbody tr');
  await expect(rows.nth(1)).toContainText('Driffle macht gerade Pause');
  await expect(rows.nth(1)).toContainText('noch nie');
  await expect(rows.nth(2)).toContainText('in 5 T');
  await expect(rows.nth(3)).toContainText('Shop ausgeschaltet');
  for (const viewport of [
    { width: 1440, height: 900 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(viewport);
    await fits(page);
    const { violations } = await new AxeBuilder({ page }).include('.next-check').analyze();
    expect(violations.map(v => v.id)).toEqual([]);
  }
});

test('1.6.3: a mapping without product data can be checked at once from its popup', async ({ page }) => {
  await signInToFixture(page);
  await page.route('**/api/v1/wishlist/*/offers', async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const view = await response.json();
    const link = {
      id: 77,
      source: 'driffle',
      name: 'Driffle',
      mode: null,
      url: 'https://driffle.com/forza-horizon-5-xbox-live-digital-key-p1',
      review: 'pending',
      can_confirm: false,
      eligible: false,
      queued: true,
      enabled: true,
      stale: false,
      observed_at: null,
      attempted_at: null,
      last_error: null,
      retry_at: 0,
      reasons: [],
      product: null,
      quotes: [],
      mismatch: [],
      manual_allowed: false,
      data_state: 'unknown',
      current: false,
      fits_target: false,
    };
    await route.fulfill({ response, json: { ...view, links: [link] } });
  });
  await addForza(page);
  await openTab(page, 'Zuordnungen');
  await page.getByRole('tabpanel').getByRole('button', { name: 'Prüfen', exact: true }).click();
  const popup = page.getByRole('dialog', { name: 'Zuordnung prüfen' });
  await expect(popup).toContainText('KeyHunter hat die Produktdaten bei Driffle noch nicht abgerufen.');
  await expect(popup.getByRole('button', { name: 'Zuordnung bestätigen' })).toBeDisabled();
  await popup.getByRole('button', { name: 'Jetzt prüfen' }).click();
  await expect(popup).toContainText('Angefordert.');
});
