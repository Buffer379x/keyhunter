import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { clearWishlist, prepareLayout } from './layout-mocks';
import { navItem, navTo } from './helpers';

// 1.6.1: the page "Prüfen" with every open mapping, and the warning for a shop whose prices can no longer be read.

const NOW = Date.UTC(2026, 10, 20, 12, 0, 0) / 1000;
const PHONE = { width: 390, height: 844 };
const DESKTOP = { width: 1440, height: 900 };

test.afterEach(async ({ page }) => {
  await clearWishlist(page);
});

const fits = (page: Page) => expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

const item = (id: number, wish: string, game: string, name: string, extra: Record<string, unknown> = {}) => ({
  id,
  wish_id: wish,
  game,
  cover_url: null,
  platform_id: 169,
  source: 'eneba',
  name: 'Eneba',
  url: `https://www.eneba.com/de/product-${id}`,
  review: 'pending',
  can_confirm: false,
  mismatch: ['title'],
  manual_allowed: true,
  renamed: null,
  assigned_elsewhere: [],
  product: { name, region: 'Global', activation: 'confirmed', availability: 'in_stock' },
  cents: 2490,
  ...extra,
});

/** The open mappings, answered from memory: a decision takes the mapping off the list like the server does. */
async function mockReviews(page: Page, wish: string) {
  let items = [
    item(1, wish, 'Forza Horizon 5', 'Forza Horizon 5 Premium Edition (Xbox Series X|S / PC) XBOX LIVE Key GLOBAL'),
    item(2, 'w2', 'Halo Infinite', 'Halo Infinite (Campaign) XBOX LIVE Key EUROPE', { can_confirm: true, mismatch: [] }),
    item(3, 'w3', 'Star Wars Jedi: Survivor', 'Star Wars Jedi: Survivor Account', { mismatch: ['key_type'], manual_allowed: false, cents: null }),
    item(4, 'w4', 'Tony Hawk’s Pro Skater 3 + 4', 'Tony Hawk’s Pro Skater 3 + 4 Deluxe', {
      review: 'confirmed',
      can_confirm: true,
      mismatch: [],
      renamed: { from: 'Tony Hawk’s Pro Skater 3 + 4', to: 'Tony Hawk’s Pro Skater 3 + 4 Deluxe' },
      assigned_elsewhere: [{ wish_id: 'w5', name: 'Tony Hawk’s Pro Skater 1 + 2', platform_id: 169, state: 'wished' }],
    }),
  ];
  const decisions: unknown[] = [];
  const state = { fail: false };
  await page.route('**/api/v1/reviews', route => route.fulfill({ json: { items, waiting: 2, target_country: 'DE' } }));
  await page.route('**/api/v1/counts', async route => {
    const counts = await (await route.fetch()).json();
    await route.fulfill({ json: { ...counts, reviews: items.length } });
  });
  await page.route(/\/api\/v1\/wishlist\/[^/]+\/offers\/\d+$/, async route => {
    const id = Number(route.request().url().split('/').pop());
    if (state.fail) return route.fulfill({ status: 409, json: { error: 'Das Produkt hat sich geändert.', code: 'conflict' } });
    decisions.push({ id, ...route.request().postDataJSON() });
    items = items.filter(entry => entry.id !== id);
    await route.fulfill({ status: 204 });
  });
  return { decisions, state };
}

test('every open mapping is decided on the page Prüfen', async ({ page }) => {
  await page.setViewportSize(DESKTOP);
  const wish = await prepareLayout(page);
  const { decisions, state } = await mockReviews(page, wish);
  await page.goto('/');
  await expect(navItem(page, 'Prüfen').locator('.count')).toHaveText('4');
  await navTo(page, 'Prüfen');
  await expect(page).toHaveURL(/view=review/);
  await expect(page.getByRole('heading', { name: 'Prüfen', level: 1 })).toBeVisible();
  await expect(page.getByText('4 Zuordnungen in 4 Spielen brauchen deine Entscheidung')).toBeVisible();
  await expect(page.getByText('2 weitere Zuordnungen warten noch auf die Produktdaten des Shops.')).toBeVisible();
  const rows = page.locator('.review-row');
  await expect(rows).toHaveCount(4);
  await expect(rows.nth(0)).toContainText('Andere Edition?');
  await expect(rows.nth(0)).toContainText('Global · in DE aktivierbar');
  await expect(rows.nth(1)).toContainText('Noch nicht bestätigt');
  await expect(rows.nth(3)).toContainText('Gehört auch zu „Tony Hawk’s Pro Skater 1 + 2“');
  // The product page opens beside the app.
  const link = rows.nth(0).getByRole('link', { name: /^Produktseite/ });
  await expect(link).toHaveAttribute('href', 'https://www.eneba.com/de/product-1');
  await expect(link).toHaveAttribute('target', '_blank');
  // An account is never a key: only setting it aside is offered.
  await expect(rows.nth(2).getByRole('button', { name: /^Bestätigen/ })).toHaveCount(0);

  await rows
    .nth(0)
    .getByRole('button', { name: /^Bestätigen/ })
    .click();
  await expect(rows).toHaveCount(3);
  // The next mapping has the focus and the mark, not one of its buttons.
  await expect(rows.nth(0)).toBeFocused();
  await expect(rows.nth(0)).toHaveClass(/current/);
  await rows
    .nth(0)
    .getByRole('button', { name: /^Bestätigen/ })
    .click();
  await expect(rows).toHaveCount(2);
  await rows
    .nth(0)
    .getByRole('button', { name: /^Verwerfen/ })
    .click();
  await expect(rows).toHaveCount(1);
  await expect(navItem(page, 'Prüfen').locator('.count')).toHaveText('1');
  expect(decisions).toEqual([
    { id: 1, decision: 'confirmed', manual: true },
    { id: 2, decision: 'confirmed', manual: false },
    { id: 3, decision: 'rejected' },
  ]);
  // A refused decision says why and leaves the mapping in the list.
  state.fail = true;
  await rows
    .nth(0)
    .getByRole('button', { name: /^Bestätigen/ })
    .click();
  await expect(page.getByText('Das Produkt hat sich geändert.')).toBeVisible();
  await expect(rows).toHaveCount(1);
  state.fail = false;
  await rows
    .nth(0)
    .getByRole('button', { name: /^Verwerfen/ })
    .click();
  await expect(page.getByRole('heading', { name: 'Alles geprüft' })).toBeVisible();
});

test('Zum Spiel opens the mappings of the game', async ({ page }) => {
  await page.setViewportSize(DESKTOP);
  const wish = await prepareLayout(page);
  await mockReviews(page, wish);
  await page.goto('/?view=review');
  await page.getByRole('button', { name: 'Zum Spiel Forza Horizon 5', exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`item=${wish}&tab=zuordnungen`));
  await expect(page.getByRole('tab', { name: /^Zuordnungen/ })).toHaveAttribute('aria-selected', 'true');
  await page.goBack();
  await expect(page.getByRole('heading', { name: 'Prüfen', level: 1 })).toBeVisible();
});

test('the page Prüfen fits every width and has no accessibility violation', async ({ page }) => {
  const wish = await prepareLayout(page);
  await mockReviews(page, wish);
  for (const size of [DESKTOP, { width: 1024, height: 900 }, { width: 768, height: 900 }, PHONE, { width: 320, height: 700 }]) {
    await page.setViewportSize(size);
    await page.goto('/?view=review');
    await expect(page.locator('.review-row')).toHaveCount(4);
    await fits(page);
    if (size.width <= 720) {
      const heights = await page.locator('.review-actions .btn').evaluateAll(buttons => buttons.map(button => button.getBoundingClientRect().height));
      expect(Math.min(...heights)).toBeGreaterThanOrEqual(44);
    }
  }
  for (const size of [DESKTOP, PHONE]) {
    await page.setViewportSize(size);
    const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
    expect(violations.flatMap(violation => violation.nodes.map(node => `${violation.id}: ${node.html} ${node.failureSummary}`))).toEqual([]);
  }
});

test('a shop without readable prices is named in the fetch status', async ({ page }) => {
  await prepareLayout(page);
  let unreadable: object | null = { affected: 34, products: 36, since: NOW - 7200 };
  await page.route('**/api/v1/status/fetch', async route => {
    const status = await (await route.fetch()).json();
    await route.fulfill({
      json: {
        ...status,
        shops: status.shops.map((shop: { source: string }) =>
          shop.source === 'eneba' ? { ...shop, enabled: true, paused_until: null, worker_seen_at: null, last_error: 'invalid_response', unreadable } : shop,
        ),
      },
    });
  });
  for (const size of [DESKTOP, PHONE]) {
    await page.setViewportSize(size);
    await page.goto('/?view=settings&section=status');
    const note = page.getByTestId('unreadable-note-eneba');
    await expect(note).toContainText('Eneba liefert Seiten, aber keine lesbaren Preise.');
    await expect(note).toContainText('Betroffen: 34 von 36 Produkten, zuletzt lesbar am');
    await expect(page.getByRole('article', { name: 'Abrufstatus Eneba' })).toContainText('Preise nicht lesbar');
    await fits(page);
  }
  await page.setViewportSize(DESKTOP);
  await expect(page.locator('.fetch-row', { hasText: 'Eneba' })).toContainText('nicht lesbar');
  unreadable = null;
  await page.goto('/?view=settings&section=status');
  await expect(page.getByRole('article', { name: 'Abrufstatus Eneba' })).toContainText('Fehler');
  await expect(page.getByTestId('unreadable-note-eneba')).toHaveCount(0);
});
