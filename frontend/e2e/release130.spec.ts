import { readFile } from 'node:fs/promises';
import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { mockPriceBadges, navTo, saveSettings, signInToFixture } from './helpers';
import { wishlistRows, wishlistTable } from './detail-helpers';

// 1.3.0: own tags (game page, list, filter, settings), a lower check priority, and the column "Bestpreis".

async function session(page: Page) {
  const { csrf_token: csrf } = await (await page.request.get('/api/v1/me')).json();
  return { 'X-CSRF-Token': csrf, Origin: new URL(page.url()).origin };
}
async function addManual(page: Page, title: string): Promise<string> {
  // A run that timed out leaves its games behind: take them off first.
  for (const old of await (await page.request.get('/api/v1/wishlist')).json())
    if (old.manual_title === title || old.title === title) await page.request.delete(`/api/v1/wishlist/${old.id}`, { headers: await session(page) });
  const response = await page.request.post('/api/v1/wishlist', { headers: await session(page), data: { manual_title: title, platform_id: 169 } });
  expect(response.ok()).toBeTruthy();
  return (await response.json()).item.id;
}
async function cleanUp(page: Page, ids: string[]) {
  const headers = await session(page);
  for (const id of ids) await page.request.delete(`/api/v1/wishlist/${id}`, { headers });
  for (const tag of await (await page.request.get('/api/v1/tags')).json()) await page.request.delete(`/api/v1/tags/${tag.id}`, { headers });
}
const rowOf = (page: Page, title: string) => wishlistRows(page).filter({ has: page.locator('.game-cell b').filter({ hasText: new RegExp(`^${title}$`) }) });

test('1.3.0: tags are given on the game page, shown and filtered in the list, and managed in the settings', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
  const first = await addManual(page, 'Tagtest Eins');
  const second = await addManual(page, 'Tagtest Zwei');
  try {
    // 1.3.1: "Tags" among the actions opens a box with every tag to tick and a field for a new one; the head shows them.
    await page.goto(`/?item=${first}`);
    const headTags = page.locator('.game-meta .row .tag');
    await page.getByRole('button', { name: 'Tags', exact: true }).click();
    const field = page.getByRole('textbox', { name: 'Neuer Tag', exact: true });
    await expect(field).toBeFocused();
    await field.fill('Koop');
    await field.press('Enter');
    await expect(headTags).toHaveText(['Koop']);
    await field.fill('Später');
    await field.press('Enter');
    await expect(headTags).toHaveText(['Koop', 'Später']);
    await expect(page.getByRole('checkbox', { name: 'Später', exact: true })).toBeChecked();
    await field.press('Escape');
    await expect(page.getByRole('button', { name: 'Tags, 2 vergeben', exact: true })).toBeFocused();

    // The second game: the same name in another case is the same tag; a tick takes a tag off and gives it again.
    await page.goto(`/?item=${second}`);
    await page.getByRole('button', { name: 'Tags', exact: true }).click();
    await expect(page.getByRole('checkbox', { name: 'Koop', exact: true })).not.toBeChecked();
    await field.fill('koop');
    await field.press('Enter');
    await expect(headTags).toHaveText(['Koop']);
    await page.getByRole('checkbox', { name: 'Koop', exact: true }).uncheck();
    await expect(headTags).toHaveCount(0);
    await page.getByRole('checkbox', { name: 'Koop', exact: true }).check();
    await expect(headTags).toHaveText(['Koop']);

    // The list shows them under each game; the filter keeps the games with all chosen tags.
    await page.goto('/?view=wishlist');
    await expect(rowOf(page, 'Tagtest Eins').locator('.wl-tags .tag')).toHaveText(['Koop', 'Später']);
    await expect(rowOf(page, 'Tagtest Zwei').locator('.wl-tags .tag')).toHaveText(['Koop']);
    await page.getByRole('button', { name: 'Nach Tags filtern', exact: true }).click();
    await page.getByRole('menuitemcheckbox', { name: /Koop/ }).click();
    await expect(wishlistRows(page)).toHaveCount(2);
    await page.getByRole('menuitemcheckbox', { name: /Später/ }).click();
    await expect(wishlistRows(page)).toHaveCount(1);
    await expect(rowOf(page, 'Tagtest Eins')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('button', { name: 'Nach Tags filtern, 2 gewählt', exact: true })).toBeVisible();
    // The choice survives a reload.
    await page.reload();
    await expect(wishlistRows(page)).toHaveCount(1);

    // Settings: rename, recolour; deleting takes the tag off every game and the filter lets the list go.
    await navTo(page, 'Allgemein');
    const name = page.getByRole('textbox', { name: 'Name des Tags Später', exact: true });
    await name.fill('Irgendwann');
    await name.press('Enter');
    const colours = page.getByRole('group', { name: 'Farbe des Tags Irgendwann', exact: true });
    await colours.getByRole('button', { name: 'Rosa', exact: true }).click();
    await expect(colours.getByRole('button', { name: 'Rosa', exact: true })).toHaveAttribute('aria-pressed', 'true');
    await page.getByRole('button', { name: 'Tag Irgendwann löschen', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Tag löschen?' });
    await expect(dialog).toContainText('„Irgendwann“ wird gelöscht und von 1 Spiel entfernt.');
    await dialog.getByRole('button', { name: 'Löschen', exact: true }).click();
    await expect(page.getByRole('textbox', { name: 'Name des Tags Irgendwann', exact: true })).toHaveCount(0);
    await navTo(page, 'Wunschliste');
    await expect(rowOf(page, 'Tagtest Eins').locator('.wl-tags .tag')).toHaveText(['Koop']);
    await expect(wishlistRows(page)).toHaveCount(2);

    // The export writes the tags and the priority (the import restores them, see catalog_wishlist.rs).
    await navTo(page, 'System');
    const download = page.waitForEvent('download');
    await page.getByRole('button', { name: 'Exportieren', exact: true }).click();
    const exported = JSON.parse(await readFile(await (await download).path(), 'utf8'));
    const entry = (title: string) => exported.items.find((item: { title: string }) => item.title === title);
    expect([entry('Tagtest Eins').tags, entry('Tagtest Eins').priority]).toEqual([['Koop'], 'normal']);

    // A file whose games are all on the list but carry more tags can still be imported: it adds the tags.
    const file = { ...exported, items: [{ ...entry('Tagtest Eins'), tags: ['Koop', 'Neu'] }] };
    await page
      .getByRole('region', { name: 'Sichern & Wiederherstellen', exact: true })
      .getByLabel('Datei der Wunschliste wählen', { exact: true })
      .setInputFiles({ name: 'tags.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(file)) });
    const importDialog = page.getByRole('dialog', { name: 'Wunschliste importieren', exact: true });
    await expect(importDialog).toContainText('Ein Spiel, das schon auf der Liste steht, bekommt die Tags aus der Datei dazu.');
    await importDialog.getByRole('button', { name: 'Tags ergänzen', exact: true }).click();
    await expect(importDialog).toBeHidden();
    await navTo(page, 'Wunschliste');
    await expect(rowOf(page, 'Tagtest Eins').locator('.wl-tags .tag')).toHaveText(['Koop', 'Neu']);
  } finally {
    await page.evaluate(() => localStorage.removeItem('keyhunter.wishlist.tags'));
    await cleanUp(page, [first, second]);
  }
});

test('1.3.0: a lower priority is chosen on the game page and shows in the list', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
  const id = await addManual(page, 'Prioritätstest');
  try {
    await page.goto(`/?item=${id}`);
    await page.getByRole('button', { name: 'Priorität: Normal', exact: true }).click();
    await expect(page.getByRole('menuitemradio', { name: /^Normal/ })).toHaveAttribute('aria-checked', 'true');
    await page.getByRole('menuitemradio', { name: /^Sehr niedrig/ }).click();
    await expect(page.locator('.game-meta .pill').filter({ hasText: 'Priorität sehr niedrig' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Priorität: Sehr niedrig', exact: true })).toHaveText('Sehr niedrig');
    await page.goto('/?view=wishlist');
    // 1.3.1: the red gauge after the title, no pill in the status column.
    const gauge = rowOf(page, 'Prioritätstest').locator('.game-cell .wish-priority');
    await expect(gauge).toHaveAttribute('aria-label', 'Priorität sehr niedrig');
    await expect(gauge).toHaveClass(/lowest/);
    await expect(rowOf(page, 'Prioritätstest').locator('td.c-status')).not.toContainText('Priorität');
    // Back to normal: nothing shows any more.
    await page.goto(`/?item=${id}`);
    await page.getByRole('button', { name: 'Priorität: Sehr niedrig', exact: true }).click();
    await page.getByRole('menuitemradio', { name: /^Normal/ }).click();
    await expect(page.getByRole('button', { name: 'Priorität: Normal', exact: true })).toBeVisible();
    await expect(page.locator('.game-meta .pill').filter({ hasText: 'Priorität' })).toHaveCount(0);
  } finally {
    await cleanUp(page, [id]);
  }
});

test('1.3.0: "Bestpreis" shows the cheaper of both prices, with or without VPN, sorts by it and can be hidden', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInToFixture(page);
  const vpn = await addManual(page, 'Bestpreis Argentinien');
  const home = await addManual(page, 'Bestpreis Global');
  const now = Math.floor(Date.now() / 1000);
  const badge = (cents: number, region: string, world: { cents: number; region: string; fits_target: boolean; source: string }, vpn: number | null = null) => ({
    state: 'price',
    cents,
    source: 'eneba',
    region,
    observed_at: now - 3600,
    checked_at: now - 3600,
    stale: false,
    pending: false,
    trend: [],
    world: { observed_at: now - 3600, activation: world.fits_target ? 'confirmed' : 'unknown', ...world },
    vpn_cents: vpn,
  });
  await mockPriceBadges(page, () => ({
    [vpn]: badge(2490, 'Europe', { cents: 1290, region: 'Argentina', fits_target: false, source: 'driffle' }),
    [home]: badge(1100, 'Global', { cents: 1100, region: 'Global', fits_target: true, source: 'eneba' }, 1490),
  }));
  try {
    await page.goto('/?view=wishlist');
    const head = wishlistTable(page).locator('thead th');
    await expect(head.getByRole('button')).toHaveText(['Spiel', /^Preis [A-Z]{2}$/, 'Preis VPN', 'Bestpreis', 'Ersparnis', 'Ziel', 'Status']);
    const argentina = rowOf(page, 'Bestpreis Argentinien').locator('td.c-best');
    await expect(argentina.locator('.reg')).toHaveAttribute('data-code', 'AR');
    await expect(argentina).toContainText('12,90');
    await expect(argentina.locator('.wl-sub')).toHaveText('mit VPN · Driffle');
    const global = rowOf(page, 'Bestpreis Global').locator('td.c-best');
    await expect(global.locator('.reg')).toHaveAttribute('data-code', 'GL');
    await expect(global.locator('.wl-sub')).toHaveText('ohne VPN · Eneba');
    // 1.3.1: without VPN is cheapest, so "Ersparnis" shows in red what the cheapest offer with VPN costs more.
    const surcharge = rowOf(page, 'Bestpreis Global').locator('td.c-save');
    await expect(surcharge.locator('.save.more')).toHaveText(/^Aufpreis mit VPN: \+3,90\s€$/);
    await expect(surcharge).toContainText('+35 %');
    await expect(rowOf(page, 'Bestpreis Argentinien').locator('td.c-save .save')).toHaveText('−12,00 €');
    await head.getByRole('button', { name: 'Bestpreis', exact: true }).click();
    await expect(head.filter({ hasText: 'Bestpreis' })).toHaveAttribute('aria-sort', 'ascending');
    const titles = wishlistRows(page).locator('.game-cell b');
    await expect(titles.filter({ hasText: /^Bestpreis / })).toHaveText(['Bestpreis Global', 'Bestpreis Argentinien']);

    await navTo(page, 'Allgemein');
    const columns = page.getByRole('list', { name: 'Spaltenreihenfolge der Wunschliste', exact: true });
    await columns.getByRole('switch', { name: 'Bestpreis anzeigen', exact: true }).click();
    await saveSettings(page);
    await navTo(page, 'Wunschliste');
    await expect(head.filter({ hasText: 'Bestpreis' })).toHaveCount(0);
    await navTo(page, 'Allgemein');
    await columns.getByRole('switch', { name: 'Bestpreis anzeigen', exact: true }).click();
    // The surcharge is an option of its own.
    const option = page.getByRole('switch', { name: 'Aufpreis in „Ersparnis“ anzeigen', exact: true });
    await expect(option).toBeChecked();
    await option.click();
    await saveSettings(page);
    await navTo(page, 'Wunschliste');
    await expect(surcharge.locator('.save.more')).toHaveCount(0);
    await expect(surcharge).toHaveText('–');
    await navTo(page, 'Allgemein');
    await option.click();
    await saveSettings(page);
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await page.evaluate(() => localStorage.removeItem('keyhunter.wishlist.sort'));
    await cleanUp(page, [vpn, home]);
  }
});
