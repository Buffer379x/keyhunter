import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { signInToFixture } from './helpers';
import { clearWishlist } from './layout-mocks';
import { openWishlistRow } from './detail-helpers';

// 1.7.0 "Einzelkauf": on request the game page lists what an edition consists of, with a price for every part. The fixture
// has synthetic contents and runs no shop workers, so the prices of the second test come from a route.

test.beforeEach(async ({ page }) => signInToFixture(page));
test.afterEach(async ({ page }) => clearWishlist(page));

async function send(page: Page, method: 'POST' | 'PUT', path: string, data: unknown) {
  const { csrf_token: csrf } = await (await page.request.get('/api/v1/me')).json();
  const response = await page.request.fetch(`/api/v1${path}`, {
    method,
    data,
    headers: { 'X-CSRF-Token': csrf, Origin: new URL(page.url()).origin },
  });
  expect(response.ok(), await response.text()).toBe(true);
}
async function open(page: Page, igdb_id: number, name: string) {
  await send(page, 'POST', '/wishlist', { igdb_id, platform_id: 169 });
  const settings = await (await page.request.get('/api/v1/settings')).json();
  await send(page, 'PUT', '/settings', { ...settings, target_country: 'DE' });
  await page.reload();
  await openWishlistRow(page, name);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}
const PREMIUM = 'Forza Horizon 5: Premium Edition';
const panel = (page: Page) => page.getByRole('region', { name: 'Einzelkauf' });
const row = (page: Page, text: string | RegExp) => panel(page).locator('tbody tr').filter({ hasText: text });
const fits = (page: Page) => expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

test('1.7.0: an edition is read on request and the unimportant contents stay marked', async ({ page }) => {
  await open(page, 1002, PREMIUM);
  await panel(page).getByRole('button', { name: 'Einzelkauf prüfen' }).click();
  const table = panel(page).getByRole('table', { name: 'Einzelkauf' });
  await expect(table).toBeVisible();
  await expect(table.locator('tbody .t')).toHaveText(['Grundspiel', 'Expansions', 'Rally', 'Wheel Park', 'Racing Suit']);
  // The shops are asked now; nothing is called unavailable before they answered.
  await expect(panel(page)).toContainText(/noch \d+ Abfragen/);
  await expect(panel(page)).not.toContainText('nicht einzeln erhältlich');

  const pack = panel(page).getByRole('checkbox', { name: 'Expansions: brauche ich' });
  const rally = panel(page).getByRole('checkbox', { name: 'Rally: brauche ich' });
  await rally.uncheck();
  await expect(pack).toHaveJSProperty('indeterminate', true);
  const saved = page.waitForResponse(r => r.url().endsWith('/parts/skipped') && r.request().method() === 'PUT');
  await panel(page).getByRole('checkbox', { name: 'Racing Suit: brauche ich' }).uncheck();
  expect((await saved).ok()).toBe(true);
  await expect
    .poll(async () => {
      await page.reload();
      await expect(rally).toBeVisible();
      return [await rally.isChecked(), await panel(page).getByRole('checkbox', { name: 'Racing Suit: brauche ich' }).isChecked()];
    })
    .toEqual([false, false]);

  // Another store page than the one found.
  await panel(page).getByRole('button', { name: 'Falsche Edition? Link eingeben' }).click();
  const link = panel(page).getByRole('textbox', { name: 'Link zur Edition im Xbox Store' });
  await link.fill('https://shop.example/x');
  await panel(page).getByRole('button', { name: 'Prüfen', exact: true }).click();
  await expect(page.getByText('Gib den Link zur Seite der Edition im Xbox Store ein.')).toBeVisible();
  await link.fill('https://www.xbox.com/de-DE/games/store/expansions/FIXTUREPASS0');
  await panel(page).getByRole('button', { name: 'Prüfen', exact: true }).click();
  await expect(table.locator('tbody .t')).toHaveText(['Rally', 'Wheel Park']);
  await expect(link).toHaveCount(0);
});

test('1.7.0: only editions offer the comparison', async ({ page }) => {
  await open(page, 1001, 'Forza Horizon 5');
  await expect(page.getByRole('region', { name: 'Preisvergleich' })).toBeVisible();
  await expect(panel(page)).toHaveCount(0);
});

test('1.7.0: the cheapest way is marked and follows the boxes, on a phone too', async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const offer = (cents: number | null, source: string, name: string, region: string) =>
    cents === null ? null : { cents, source, name, region, url: `https://shop.example/${cents}`, observed_at: now - 600, home: true };
  const offers = (key: number | null, store: number | null, world = Math.min(key ?? Infinity, store ?? Infinity)) => ({
    key: offer(key, 'eneba', 'Eneba', 'Europe'),
    store: offer(store, 'xbox', 'Xbox Store', 'DE'),
    world: Number.isFinite(world) ? (world === store ? offer(store, 'xbox', 'Xbox Store', 'DE') : offer(world, 'eneba', 'Eneba', 'United States')) : null,
    unsure: 0,
  });
  const part = (id: string, parent: string | null, title: string, prices: ReturnType<typeof offers>, more = {}) => ({
    id,
    parent,
    title,
    name: title,
    text: null,
    game: false,
    hint: null,
    sold: true,
    offers: prices,
    ...more,
  });
  const view = {
    status: 'ready',
    checked_at: now - 900,
    product: { url: 'https://www.xbox.com/games/store/-/TESTEDITION0', title: 'Star Saga Legendary Edition', chosen: false },
    pending: 0,
    resumes_at: null,
    edition: offers(5667, null),
    parts: [
      part('TESTGAME0000', null, 'Star Saga', offers(1028, 1399), { game: true }),
      part('TESTPASS0001', null, 'Season Pass', offers(459, 1249, 458)),
      part('TESTTRUNK000', 'TESTPASS0001', 'Trunk – The Warrior of Hope', offers(2006, 1999)),
      part('TESTFISH0000', 'TESTPASS0001', 'Grilled Fish', offers(null, null), { sold: false }),
      part('TESTPASS0002', null, 'Season Pass 2', offers(3983, 3999)),
      part('TESTGOKU0000', 'TESTPASS0002', 'Next Journey', offers(1458, 1399)),
      part('TESTARENA000', 'TESTPASS0002', 'Arena', offers(null, 1399)),
      part('TESTSOUP0000', 'TESTPASS0002', 'Sea Soup', offers(null, null), { sold: false }),
      part('TESTSTEAK000', null, 'Aged Wild Steak', offers(null, null), {
        sold: false,
        hint: 'multiplayer',
        text: 'Ein besonders langer Text über einen Gegenstand, der im Mehrspieler-Modus die Werte aller Figuren für kurze Zeit steigert.',
      }),
    ],
    skipped: [] as string[],
    target_country: 'DE',
  };
  await page.route('**/api/v1/wishlist/*/parts', route => route.fulfill({ json: view }));
  await page.route('**/api/v1/wishlist/*/parts/skipped', route => route.fulfill({ status: 204 }));
  await open(page, 1002, PREMIUM);
  const sums = panel(page).locator('tfoot tr');
  await expect(panel(page)).toContainText('1 Inhalt fehlt');
  await expect(row(page, 'Aged Wild Steak')).toContainText('vermutlich Mehrspieler-Inhalt');
  await expect(row(page, 'Aged Wild Steak')).toContainText('nicht einzeln erhältlich');
  await expect(row(page, 'Grilled Fish')).toContainText('nur im Season Pass');
  // Cheaper region beside the target country.
  await expect(
    row(page, /^Season Pass2/)
      .locator('td')
      .last(),
  ).toContainText('4,58 €');
  await expect(sums.nth(0).locator('td')).toContainText(['54,70 €', '66,47 €', '54,70 €', '54,69 €']);
  await expect(sums.nth(1).locator('td')).toContainText(['56,67 €', 'nicht im Verkauf', '56,67 €', '56,67 €']);
  await expect(sums.nth(2)).toContainText('Einzelkauf spart');
  await expect(sums.nth(2).locator('td').nth(2)).toHaveText('1,97 €');
  // Without the arena and the soup the second pass is not worth it, its episode alone is.
  await panel(page).getByRole('checkbox', { name: 'Sea Soup: brauche ich' }).uncheck();
  await panel(page).getByRole('checkbox', { name: 'Arena: brauche ich' }).uncheck();
  await expect(sums.nth(0).locator('td').nth(2)).toContainText('28,86 €');
  await expect(row(page, 'Next Journey').locator('td.home')).toContainText('13,99 €');
  await expect(row(page, /^Season Pass 2/).locator('td.home')).toHaveCount(0);
  await panel(page).getByRole('checkbox', { name: 'Aged Wild Steak: unwichtig' }).check();
  await expect(panel(page)).toContainText('1 Inhalt nur als Edition, unwichtig');
  for (const viewport of [
    { width: 1440, height: 900 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(viewport);
    await sums.nth(0).scrollIntoViewIfNeeded();
    await fits(page);
    await expect(sums.nth(0).locator('td').nth(0)).toBeVisible({ visible: viewport.width > 720 });
    await expect(sums.nth(0).locator('td').nth(3)).toBeInViewport({ ratio: 0.9 });
    expect((await new AxeBuilder({ page }).include('.parts').analyze()).violations).toEqual([]);
  }
});
