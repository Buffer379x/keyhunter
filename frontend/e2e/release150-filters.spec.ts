import { expect, test } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { openFilters, signInToFixture } from './helpers';
import { wishlistRows } from './detail-helpers';

// 1.5.0: one current store price, one stale price, and one wish without a price.
const store = { cents: 899, list_cents: 1499, until: null, observed_at: 1, stale: false };
const games = ['Alpha', 'Bravo', 'Charlie'].map((title, i) => ({
  id: String(i + 1).repeat(32),
  game_id: String(i + 1),
  platform_id: i === 0 ? 49 : 169,
  created_at: i + 1,
  game: null,
  manual_title: title,
  verification: 'manual_unverified',
  priority: ['low', 'lowest', 'normal'][i],
  tags: i === 1 ? [] : [{ id: 1, name: 'Koop', color: 'blue' }],
  price_badge: {
    state: i === 2 ? 'unknown' : 'price',
    cents: i === 2 ? null : 1200,
    source: i === 0 ? 'eneba' : 'driffle',
    observed_at: 1,
    checked_at: 1,
    stale: false,
    pending: false,
    store: i === 2 ? null : { ...store, stale: i === 1 },
  },
}));

test.beforeEach(async ({ page }) => {
  await page.route('**/api/v1/wishlist', route => route.fulfill({ json: games }));
  await signInToFixture(page);
  await expect(wishlistRows(page)).toHaveCount(3);
});

test('the filter dialog traps focus, passes axe and returns focus on all dismissal paths', async ({ page }) => {
  const trigger = page.getByRole('button', { name: 'Filter', exact: true });
  const dialog = await openFilters(page);
  await expect(dialog).toHaveAccessibleName('Filter');
  await expect(dialog).toHaveCSS('width', '400px');
  const close = dialog.getByRole('button', { name: 'Filter schließen' });
  await expect(close).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(dialog.getByRole('button', { name: '3 Spiele anzeigen' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(close).toBeFocused();
  await expect(dialog.getByRole('heading', { name: 'Sortieren' })).toBeHidden();
  const result = await new AxeBuilder({ page }).include('dialog[open]').analyze();
  expect(result.violations.map(v => [v.id, v.nodes.map(n => n.target)])).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(trigger).toBeFocused();
  await openFilters(page);
  await page.mouse.click(10, 100);
  await expect(trigger).toBeFocused();
  await openFilters(page);
  await close.click();
  await expect(trigger).toBeFocused();
});

test('live counts, multiple priorities, store and shop filters, the badge and reset', async ({ page }) => {
  const dialog = await openFilters(page);
  const check = (name: string) => dialog.getByRole('checkbox', { name, exact: true }).check();
  await check('Niedrig');
  await check('Sehr niedrig');
  await expect(dialog.getByRole('button', { name: '2 Spiele anzeigen' })).toBeVisible();
  await dialog.getByRole('radio', { name: 'Store-Preise' }).check();
  await expect(dialog.getByText('Wunschliste · 3 aktiv')).toBeVisible();
  await expect(page.locator('table.wl tbody tr')).toHaveText([/Alpha/]);
  await dialog.getByRole('button', { name: '1 Spiel anzeigen' }).click();
  await expect(page.getByRole('button', { name: 'Filter, 3 aktiv' })).toBeFocused();
  // 1.5.1: only the badge of the button tells the set filters, nothing stands next to it.
  await expect(page.getByRole('button', { name: /entfernen$|Alle zurücksetzen/ })).toHaveCount(0);
  await openFilters(page);
  await dialog.getByRole('radio', { name: 'Alle', exact: true }).check();
  await dialog.getByRole('button', { name: '2 Spiele anzeigen' }).click();
  await expect(wishlistRows(page)).toHaveCount(2);
  await page.reload();
  await expect(wishlistRows(page)).toHaveCount(2);
  await openFilters(page);
  await check('Driffle');
  await expect(dialog.getByRole('button', { name: '1 Spiel anzeigen' })).toBeVisible();
  await check('Eneba');
  await expect(dialog.getByRole('button', { name: '2 Spiele anzeigen' })).toBeVisible();
  await check('Koop');
  await expect(dialog.getByRole('button', { name: '1 Spiel anzeigen' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Zurücksetzen', exact: true }).click();
  await dialog.getByRole('button', { name: '3 Spiele anzeigen' }).click();
  await expect(page.getByRole('button', { name: 'Filter', exact: true })).toBeFocused();
});

test('phone cards use the full-width panel for column and direction', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator('table.wl thead')).toBeHidden();
  const dialog = await openFilters(page);
  await expect(dialog).toHaveCSS('width', '390px');
  await dialog.getByRole('radiogroup', { name: 'Sortieren' }).getByRole('radio', { name: 'Spiel', exact: true }).check();
  await expect(dialog.getByRole('radio', { name: 'Aufsteigend' })).toBeChecked();
  await dialog.getByRole('radio', { name: 'Absteigend' }).check();
  await dialog.getByRole('button', { name: '3 Spiele anzeigen' }).click();
  await expect(wishlistRows(page)).toHaveText([/Charlie/, /Bravo/, /Alpha/]);
});

test('old radar and library selections become multi-selects and display choices stay independent', async ({ page }) => {
  await page.evaluate(() => {
    localStorage.setItem('keyhunter.radar.priority', 'low');
    localStorage.setItem('keyhunter.library.system', '49');
  });
  await page.goto('/');
  const radar = await openFilters(page);
  await expect(radar.getByRole('checkbox', { name: 'Niedrig', exact: true })).toBeChecked();
  await radar.getByRole('checkbox', { name: 'Normal' }).check();
  await radar.getByRole('button', { name: '2 Spiele anzeigen' }).click();
  await openFilters(page);
  await radar.getByRole('button', { name: 'Zurücksetzen', exact: true }).click();
  await radar.getByRole('button', { name: 'Filter schließen' }).click();
  await expect(page.getByRole('button', { name: 'Filter', exact: true })).toBeVisible();

  await page.route('**/api/v1/library', route => route.fulfill({ json: games.map(item => ({ ...item, acquired_at: item.created_at })) }));
  await page.goto('/?view=library');
  const library = await openFilters(page);
  await expect(library).toHaveAccessibleName('Filter & Sortierung');
  await expect(library.getByRole('checkbox', { name: 'Xbox One' })).toBeChecked();
  await library.getByRole('checkbox', { name: 'Xbox Series X|S' }).check();
  await library.getByRole('radio', { name: 'Liste' }).check();
  await library.getByRole('radio', { name: 'Zuletzt gekauft' }).check();
  await library.getByRole('button', { name: '3 Spiele anzeigen' }).click();
  await expect(page.getByRole('button', { name: 'Filter, 2 aktiv' })).toBeVisible();
  await openFilters(page);
  await library.getByRole('button', { name: 'Zurücksetzen', exact: true }).click();
  await library.getByRole('button', { name: 'Filter schließen' }).click();
  await expect(page.locator('.lib.rows .lib-info b')).toHaveText(['Charlie', 'Bravo', 'Alpha']);
});
