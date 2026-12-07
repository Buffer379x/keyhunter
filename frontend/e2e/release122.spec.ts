import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { navItem, navTo, signInToFixture } from './helpers';

/** A write to the API as the page would send it (origin and CSRF token). */
async function write(page: Page, method: 'POST' | 'DELETE', path: string, data?: object) {
  const { csrf_token: csrf } = await (await page.request.get('/api/v1/me')).json();
  return page.request.fetch(path, { method, data, headers: { 'X-CSRF-Token': csrf, Origin: new URL(page.url()).origin } });
}

// The suite shares one database: remove every wishlist and library entry a test leaves behind.
test.afterEach(async ({ page }) => {
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  for (const path of ['/api/v1/wishlist', '/api/v1/library']) {
    for (const item of await (await page.request.get(path)).json()) await write(page, 'DELETE', `/api/v1/wishlist/${item.id}`);
  }
});

test('1.2.2: a cart line moves its game into the library after a confirmation and leaves the cart', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
  const ids: string[] = [];
  for (const igdb_id of [1001, 1002]) {
    const id = (await (await write(page, 'POST', '/api/v1/wishlist', { igdb_id, platform_id: 169 })).json()).item.id;
    expect((await write(page, 'POST', '/api/v1/cart', { wish_id: id })).status()).toBe(201);
    ids.push(id);
  }
  await page.goto('/');
  await navTo(page, 'Warenkorb');
  const table = page.getByRole('table', { name: 'Spiele im Warenkorb', exact: true });
  await expect(table.locator('tbody tr')).toHaveCount(2);
  // Counts relative to the start, so an entry another test left behind does not matter.
  const counts = async () => (await (await page.request.get('/api/v1/counts')).json()) as { wishlist: number; cart: number; library: number };
  const start = await counts();

  // The library button comes first: left of removing the entry on a wide table and a phone, above it in a narrow table.
  const premium = table.locator('tbody tr').filter({ hasText: 'Premium' });
  const buttons = premium.locator('td.c-remove').getByRole('button');
  await expect(buttons).toHaveCount(2);
  await expect(buttons.first()).toHaveAccessibleName('Forza Horizon 5: Premium Edition als gekauft in die Bibliothek verschieben');
  await expect(buttons.last()).toHaveAccessibleName('Forza Horizon 5: Premium Edition aus dem Warenkorb nehmen');

  // It asks first; "Abbrechen" changes nothing.
  await buttons.first().click();
  const dialog = page.getByRole('dialog', { name: 'Als gekauft markieren?' });
  await expect(dialog).toContainText('„Forza Horizon 5: Premium Edition“ kommt in die Bibliothek.');
  await expect(dialog).toContainText('der Eintrag im Warenkorb wird entfernt');
  await dialog.getByRole('button', { name: 'Abbrechen', exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(table.locator('tbody tr')).toHaveCount(2);

  // Confirmed: into the library, out of the cart and the wishlist.
  await buttons.first().click();
  await dialog.getByRole('button', { name: 'In die Bibliothek verschieben', exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText('Forza Horizon 5: Premium Edition wurde in die Bibliothek verschoben.')).toBeVisible();
  await expect(table.locator('tbody tr')).toHaveCount(1);
  await expect(table.locator('tbody tr').filter({ hasText: 'Premium' })).toHaveCount(0);
  await expect(navItem(page, 'Warenkorb')).toContainText(String(start.cart - 1));
  await expect(navItem(page, 'Bibliothek')).toContainText(String(start.library + 1));
  await expect(navItem(page, 'Wunschliste')).toContainText(String(start.wishlist - 1));
  const library = await (await page.request.get('/api/v1/library')).json();
  expect(library.map((item: { id: string }) => item.id)).toContain(ids[1]);
  const cart = (await (await page.request.get('/api/v1/cart')).json()) as { id: string }[];
  expect(cart.map(entry => entry.id)).toEqual([ids[0]]);
});

test('1.2.2: the cart line keeps both buttons in one row on a phone', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signInToFixture(page);
  const id = (await (await write(page, 'POST', '/api/v1/wishlist', { igdb_id: 1001, platform_id: 169 })).json()).item.id;
  expect((await write(page, 'POST', '/api/v1/cart', { wish_id: id })).status()).toBe(201);
  await page.goto('/?view=cart');
  const cell = page.getByRole('table', { name: 'Spiele im Warenkorb', exact: true }).locator('tbody tr td.c-remove');
  await expect(cell.getByRole('button')).toHaveCount(2);
  const [library, remove] = await cell.getByRole('button').all();
  const a = await library.boundingBox();
  const b = await remove.boundingBox();
  expect(a && b && Math.abs(a.y - b.y) < 2 && a.x + a.width <= b.x).toBe(true);
  // Nothing sticks out of the screen.
  expect(b && b.x + b.width <= 390).toBe(true);
});

test('1.2.2: the question closes when its line left the cart meanwhile, and nothing is bought', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.install();
  await signInToFixture(page);
  const id = (await (await write(page, 'POST', '/api/v1/wishlist', { igdb_id: 1001, platform_id: 169 })).json()).item.id;
  expect((await write(page, 'POST', '/api/v1/cart', { wish_id: id })).status()).toBe(201);
  await page.goto('/?view=cart');
  const table = page.getByRole('table', { name: 'Spiele im Warenkorb', exact: true });
  await table.getByRole('button', { name: /als gekauft in die Bibliothek verschieben$/ }).click();
  const dialog = page.getByRole('dialog', { name: 'Als gekauft markieren?' });
  await expect(dialog).toBeVisible();
  // Another tab takes the line out; the next read of the cart (every 60 s) closes the question.
  expect((await write(page, 'DELETE', `/api/v1/cart/${id}`)).status()).toBe(204);
  await page.clock.runFor(61_000);
  await expect(dialog).toBeHidden();
  await expect(page.getByRole('heading', { name: 'Der Warenkorb ist leer' })).toBeVisible();
  const library = (await (await page.request.get('/api/v1/library')).json()) as { id: string }[];
  expect(library.map(item => item.id)).not.toContain(id);
});
