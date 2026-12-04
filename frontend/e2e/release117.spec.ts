import { test, expect } from '@playwright/test';
import { navTo, signInToFixture } from './helpers';

// 1.1.7: a fetch that found another value than the one before shows old → new in the Abrufstatus, green when better,
// red when worse, and the filter "Geändert" lists only those.

const now = () => Math.floor(Date.now() / 1000);
const run = (id: number, detail: string, previous: string | null) => ({
  id,
  source: 'eneba',
  kind: 'product',
  wish_id: null,
  link_id: id,
  game: 'Forza Horizon 5',
  region: 'Global',
  started_at: now() - id * 60,
  duration_ms: 400,
  outcome: 'ok',
  detail,
  previous,
});

test('a changed price or availability shows old and new value with its colour', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const requests: URL[] = [];
  await page.route('**/api/v1/status/fetch/runs?*', route => {
    const url = new URL(route.request().url());
    requests.push(url);
    const runs =
      url.searchParams.get('tone') === 'changed'
        ? [run(1, '2890 ct', '3190 ct')]
        : [run(1, '2890 ct', '3190 ct'), run(2, '2999 ct', '2890 ct'), run(3, 'sold_out', '2890 ct'), run(4, '2890 ct', null)];
    return route.fulfill({ json: { runs, total: runs.length, page: 1, per_page: 25 } });
  });
  await signInToFixture(page);
  await navTo(page, 'Abrufstatus');
  const table = page.getByRole('table', { name: 'Letzte Abrufe', exact: true });
  const found = (n: number) => table.getByRole('row').nth(n).locator('td.set-run-target');
  const cheaper = found(1).getByRole('img', { name: 'Günstiger: vorher ab 31,90 €, jetzt ab 28,90 € (−3,00 €)', exact: true });
  await expect(cheaper).toBeVisible();
  await expect(cheaper.locator('.was')).toHaveText('ab 31,90 €');
  await expect(cheaper.locator('.now')).toHaveText('ab 28,90 €');
  await expect(cheaper.locator('.delta')).toHaveText('−3,00 €');
  // Old before new on one line, and the colours: green for cheaper, red for dearer or sold out.
  const [was, mark] = [await cheaper.locator('.was').boundingBox(), await cheaper.locator('.now').boundingBox()];
  expect(was!.x + was!.width).toBeLessThan(mark!.x);
  expect(Math.abs(was!.y - mark!.y)).toBeLessThan(4);
  const colour = (selector: string) => page.evaluate(s => getComputedStyle(document.querySelector(s)!).color, selector);
  const ok = await colour('.run-change.better .now');
  const bad = await colour('.run-change.worse .now');
  expect(ok).not.toBe(bad);
  await expect(found(2).getByRole('img', { name: 'Teurer: vorher ab 28,90 €, jetzt ab 29,99 € (+1,09 €)', exact: true })).toHaveClass(/worse/);
  await expect(found(3).getByRole('img', { name: 'Ausverkauft: vorher ab 28,90 €, jetzt ausverkauft', exact: true })).toHaveClass(/worse/);
  // Unchanged stays as before: just the value.
  await expect(found(4)).toHaveText('ab 28,90 €');
  await expect(found(4).locator('.run-change')).toHaveCount(0);
  // Only the changed ones.
  await page.getByRole('radiogroup', { name: 'Abrufe nach Stufe filtern', exact: true }).getByRole('radio', { name: 'Geändert', exact: true }).click();
  await expect.poll(() => requests.at(-1)?.searchParams.get('tone')).toBe('changed');
  await expect(table.getByRole('row')).toHaveCount(2);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
