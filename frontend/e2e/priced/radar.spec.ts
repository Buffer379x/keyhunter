import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { openFilters, navItem, navTo, signInToFixture } from '../helpers';
import { wishlistHeading } from '../detail-helpers';

// 1.4.0: the Preisradar is the start page: the wishlist tiles, the recommendations, the 90-day price range and the
// biggest changes, against the real backend with seeded prices (no route mocks).

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
});

const main = (page: Page) => page.getByRole('main');

test('1.4.0: the Preisradar is the start page with the tiles, the price range and the recommendations', async ({ page }) => {
  await page.goto('/');
  await expect(main(page).getByRole('heading', { name: 'Preisradar', level: 1 })).toBeVisible();
  // The navigation starts with it and marks it as the current page.
  await expect(page.getByRole('navigation', { name: 'Hauptnavigation' }).getByRole('button').first()).toHaveAccessibleName('Preisradar');
  await expect(navItem(page, 'Preisradar')).toHaveAttribute('aria-current', 'page');
  // The four tiles moved here from the wishlist.
  await expect(main(page).locator('.kpis .kpi')).toHaveCount(4);
  await expect(main(page).locator('.kpi', { hasText: 'Wünsche' })).toContainText('7');
  // The price range lists the games with a current price, each with an accessible description of its track.
  const range = page.getByRole('region', { name: /^Preislage/ });
  // 1.5.0: the setting "Detailseite öffnen über" (default: the button) decides what opens a game, as in the wishlist.
  await expect(range.getByRole('button', { name: 'Details zu Forza Horizon 5', exact: true })).toBeVisible();
  await expect(range.getByRole('img', { name: /^Heute .*üblich .* in 90 Tagen zwischen / }).first()).toBeVisible();
  // The navigation counts the games to buy now: the tiles of "Jetzt zuschlagen", also after switching the price basis.
  const counts = async () => [await navItem(page, 'Preisradar').locator('.count').textContent(), String(await main(page).locator('.rd-tile').count())];
  await expect.poll(async () => new Set(await counts()).size).toBe(1);
  const basis = page.getByRole('radiogroup', { name: 'Preisbasis', exact: true });
  await openFilters(page);
  await basis.getByRole('radio', { name: 'Preis DE', exact: true }).click();
  await page.keyboard.press('Escape');
  await expect.poll(async () => new Set(await counts()).size).toBe(1);
  await openFilters(page);
  await basis.getByRole('radio', { name: 'Bestpreis', exact: true }).click();
  await page.keyboard.press('Escape');
  // No table on the dashboard.
  await expect(main(page).getByRole('table')).toHaveCount(0);
  // Five recommendations, each a filter; the share bar and the legend tell the same counts.
  const share = page.getByRole('region', { name: 'Empfehlungen', exact: true });
  const legend = share.getByRole('button');
  await expect(legend).toHaveText([/^Jetzt zuschlagen/, /^Abwarten/, /^Wird teurer/, /^Stabil/, /^Zu wenig Verlauf/]);
  const groups = range.locator('.rd-group');
  const all = await groups.count();
  const first = legend.filter({ hasNot: page.locator('b', { hasText: /^0$/ }) }).first();
  await first.click();
  await expect(first).toHaveAttribute('aria-pressed', 'true');
  await expect(groups).toHaveCount(1);
  await first.click();
  await expect(first).toHaveAttribute('aria-pressed', 'false');
  await expect(groups).toHaveCount(all);
  expect((await new AxeBuilder({ page }).include('main').analyze()).violations.map(v => v.id)).toEqual([]);
});

test('1.4.0: the basis switch is remembered and a game opens with the same outlook on its page', async ({ page }) => {
  await page.goto('/');
  const basis = page.getByRole('radiogroup', { name: 'Preisbasis', exact: true });
  await openFilters(page);
  await basis.getByRole('radio', { name: 'Preis DE', exact: true }).click();
  await page.keyboard.press('Escape');
  await page.reload();
  await openFilters(page);
  await expect(basis.getByRole('radio', { name: 'Preis DE' })).toBeChecked();
  await page.keyboard.press('Escape');
  await page
    .getByRole('region', { name: /^Preislage/ })
    .getByRole('button', { name: 'Details zu Forza Horizon 5', exact: true })
    .click();
  await expect(main(page).getByRole('heading', { name: 'Forza Horizon 5', level: 1 })).toBeVisible();
  await expect(page.getByText('Preistendenz', { exact: true })).toBeVisible();
  // Browser back returns to the Preisradar the game was opened from.
  await page.goBack();
  await expect(main(page).getByRole('heading', { name: 'Preisradar', level: 1 })).toBeVisible();
  // The wishlist has no tiles any more.
  await navTo(page, 'Wunschliste');
  await expect(wishlistHeading(page)).toBeVisible();
  await expect(page.locator('.kpis')).toHaveCount(0);
});

test('1.4.0: a filtered wishlist link from before the Preisradar still opens the wishlist, also after clearing the filter', async ({ page }) => {
  await page.goto('/?filter=Forza');
  await expect(wishlistHeading(page)).toBeVisible();
  const filter = page.getByLabel('Liste filtern');
  await expect(filter).toHaveValue('Forza');
  await filter.fill('');
  await expect(page).toHaveURL(/[?&]view=wishlist/);
  await expect(wishlistHeading(page)).toBeVisible();
  // The Preisradar's own link drops the wishlist filter.
  await filter.fill('Forza');
  await navTo(page, 'Preisradar');
  await expect(page).not.toHaveURL(/filter=/);
  await expect(main(page).getByRole('heading', { name: 'Preisradar', level: 1 })).toBeVisible();
});
