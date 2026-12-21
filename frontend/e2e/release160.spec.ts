import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { clearWishlist, offers, prepareLayout, settle } from './layout-mocks';
import { openTab } from './detail-helpers';
import { saveSettings } from './helpers';

// 1.6.0: "Endet bald" in the Preisradar, the tab "Info", recurring sales in the box "Preistendenz", the fixed fee per order
// and "Günstigste Kombination" in the cart. Synthetic prices only.

const NOW = Date.UTC(2026, 10, 20, 12, 0, 0) / 1000;
const D = 86400;
const PHONE = { width: 390, height: 844 };
const DESKTOP = { width: 1440, height: 1200 };

test.afterEach(async ({ page }) => {
  await clearWishlist(page);
});

const fits = (page: Page) => expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

/** One span per day of the stored year. */
const spans = (price: (back: number) => number) =>
  Array.from({ length: 330 }, (_, i) => 329 - i).map(back => [NOW - back * D - 3600, back === 0 ? NOW : NOW - (back - 1) * D - 3600, price(back)]);
const sale = (starts: number[], low: number, usual: number) => (back: number) => (starts.some(start => back <= start && back > start - 10) ? low : usual);
const radar = (id: string, home: (back: number) => number, world: (back: number) => number) => ({
  now: NOW,
  days: 365,
  target_country: 'DE',
  items: { [id]: { home: spans(home), world: spans(world), current: { home: home(0), world: world(0) } } },
});

test('the Preisradar marks an Xbox Store discount that ends within 48 hours', async ({ page }) => {
  const id = await prepareLayout(page);
  let ends = NOW + 31 * 3600 + 60;
  await page.route('**/api/v1/wishlist', async route => {
    const rows = await (await route.fetch()).json();
    await route.fulfill({
      json: rows.map((row: object) => ({
        ...row,
        price_badge: {
          state: 'price',
          cents: 1749,
          source: 'xbox',
          region: 'DE',
          observed_at: NOW - 3600,
          checked_at: NOW - 3600,
          stale: false,
          pending: false,
          trend: [],
          world: { cents: 1290, source: 'eneba', region: 'India', observed_at: NOW - 3600 },
          store: { cents: 1749, list_cents: 6999, until: ends, observed_at: NOW - 3600, stale: false },
        },
      })),
    });
  });
  const low = (back: number) => (back < 3 ? 1290 : 2990);
  await page.route(/\/api\/v1\/radar$/, route => route.fulfill({ json: { ...radar(id, low, low), days: 90 } }));
  for (const size of [DESKTOP, PHONE]) {
    await page.setViewportSize(size);
    await page.goto('/');
    const tile = page.getByRole('article', { name: 'Forza Horizon 5', exact: true });
    await expect(tile.getByText('Endet bald · noch 31 Std.')).toBeVisible();
    await expect(tile.getByText('Endet bald · noch 31 Std.')).toHaveAttribute('title', /^Xbox Store: 17,49\s€ statt 69,99\s€, noch 31 Std\. \(bis /);
    // The mark must not squeeze the name in the rows of the Preislage.
    const name = page.locator('.rd-row-name b', { hasText: 'Forza Horizon 5' });
    await expect(name).toBeVisible();
    expect(await name.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await fits(page);
  }
  ends = NOW + 49 * 3600;
  await page.reload();
  await expect(page.getByRole('article', { name: 'Forza Horizon 5', exact: true })).toBeVisible();
  await expect(page.getByText('Endet bald')).toHaveCount(0);
});

test('the tab "Info" shows the facts of the game and none that are unknown', async ({ page }) => {
  const id = await prepareLayout(page);
  for (const size of [DESKTOP, PHONE]) {
    await page.setViewportSize(size);
    await page.goto(`/?item=${id}`);
    await openTab(page, 'Info');
    const about = page.getByRole('region', { name: 'Über das Spiel', exact: true });
    await expect(about).toContainText('85 von 100');
    await expect(about).toContainText('42 Wertungen');
    await expect(about.getByText('Nutzer', { exact: true })).toHaveCount(0);
    await expect(about.getByRole('link', { name: 'Offizielle Seite', exact: true })).toHaveAttribute('rel', 'noopener noreferrer');
    const facts = page.getByRole('region', { name: 'Fakten', exact: true });
    await expect(facts).toContainText('Rennspiel, Synthetic genre');
    await expect(facts).toContainText('Einzelspieler, Koop');
    await expect(facts).toContainText('USK 12');
    await expect(facts.getByText('Publisher', { exact: true })).toHaveCount(0);
    await fits(page);
  }
  // The price outlook belongs to the tab "Preis" alone, the description to "Info".
  await expect(page.getByRole('region', { name: 'Preistendenz', exact: true })).toHaveCount(0);
  await openTab(page, 'Zuordnungen');
  await expect(page.getByText('Synthetischer Datensatz')).toHaveCount(0);
});

test('the tab "Info" keeps the saved description when IGDB fails, and reads again on request', async ({ page }) => {
  const id = await prepareLayout(page);
  let fail = true;
  await page.route('**/api/v1/catalog/games/*?platform=*', route =>
    fail ? route.fulfill({ status: 503, json: { error: 'Der Spielekatalog ist vorübergehend nicht erreichbar.' } }) : route.continue(),
  );
  await page.goto(`/?item=${id}&tab=info`);
  await expect(page.getByRole('alert')).toContainText('vorübergehend nicht erreichbar');
  await expect(page.getByRole('region', { name: 'Über das Spiel', exact: true })).toContainText('Synthetischer Datensatz');
  fail = false;
  await page.getByRole('button', { name: 'Erneut laden', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Fakten', exact: true })).toContainText('Rennspiel');
});

test('the box "Preistendenz" also names the recurring sales, Preis DE and Preis VPN apart', async ({ page }) => {
  const id = await prepareLayout(page);
  await page.route('**/api/v1/wishlist/*/offers', route =>
    route.request().method() === 'GET' ? route.fulfill({ json: { ...offers, best_base: 5999 } }) : route.continue(),
  );
  // 20 Nov 2026: 129 days back is mid July, 280 days mid February.
  await page.route('**/api/v1/radar?*', route => {
    expect(new URL(route.request().url()).searchParams.get('history')).toBe('year');
    return route.fulfill({ json: radar(id, sale([280, 129], 2400, 5999), () => 2100) });
  });
  for (const size of [DESKTOP, PHONE]) {
    await page.setViewportSize(size);
    await page.goto(`/?item=${id}`);
    const box = page.getByRole('region', { name: 'Preistendenz', exact: true });
    await expect(box).toContainText('Zuletzt im Februar (−60 %) und im Juli (−60 %) reduziert.');
    await expect(box).toContainText('Bisher nie deutlich reduziert.');
    await settle(page);
    await fits(page);
  }
});

test('recurring sales with VPN show without a price for the target country', async ({ page }) => {
  const id = await prepareLayout(page);
  await page.route('**/api/v1/radar?*', route => {
    const world = spans(sale([280, 129], 2400, 5999));
    return route.fulfill({
      json: { now: NOW, days: 365, target_country: 'DE', items: { [id]: { home: [], world, current: { home: null, world: 5999 } } } },
    });
  });
  await page.goto(`/?item=${id}`);
  const box = page.getByRole('region', { name: 'Preistendenz', exact: true });
  await expect(box).toContainText('Zuletzt im Februar (−60 %) und im Juli (−60 %) reduziert.');
  await expect(box).toContainText('Der Verlauf reicht noch nicht für eine Aussage.');
});

test('the cart proposes the cheapest combination and takes it only after the confirmation', async ({ page }) => {
  const id = await prepareLayout(page);
  const { csrf_token: csrf } = await (await page.request.get('/api/v1/me')).json();
  const headers = { 'X-CSRF-Token': csrf, Origin: new URL(page.url()).origin };
  await page.request.post('/api/v1/cart', { data: { wish_id: id }, headers });
  const offer = (cents: number, region = 'Global') => ({
    cents,
    estimate_cents: cents + 50,
    region,
    observed_at: NOW - 3600,
    stale: false,
    fits_target: region === 'Global',
    activation: region === 'Global' ? 'confirmed' : 'blocked',
  });
  let chosen: { wish_id: string; source: string | null; scope: string }[] = [
    { wish_id: id, source: 'eneba', scope: 'home' },
    { wish_id: 'second', source: 'driffle', scope: 'home' },
  ];
  const sent: unknown[] = [];
  let vpn = 1200;
  await page.route('**/api/v1/cart', async route => {
    if (route.request().method() === 'PUT') {
      sent.push(route.request().postDataJSON());
      chosen = chosen.map(
        entry =>
          route
            .request()
            .postDataJSON()
            .choices.find((next: { wish_id: string }) => next.wish_id === entry.wish_id) ?? entry,
      );
      return route.fulfill({ status: 204 });
    }
    const [entry] = await (await route.fetch()).json();
    const second = { ...entry, id: 'second', game: { ...entry.game, igdb_id: 1007, name: 'Halo Infinite' } };
    await route.fulfill({
      json: [
        {
          ...entry,
          ...chosen[0],
          offers: {
            eneba: { home: offer(2000), world: offer(vpn, 'India'), order_fee_cents: 99 },
            driffle: { home: offer(2100), world: null, order_fee_cents: 149 },
          },
        },
        {
          ...second,
          ...chosen[1],
          offers: { eneba: { home: offer(1540), world: null, order_fee_cents: 99 }, driffle: { home: offer(1500), world: null, order_fee_cents: 149 } },
        },
      ],
    });
  });
  for (const size of [PHONE, DESKTOP]) {
    await page.setViewportSize(size);
    await page.goto('/?view=cart');
    const totals = page.getByRole('region', { name: 'Gesamt', exact: true });
    await expect(totals.getByText('Gebühr je Bestellung')).toHaveCount(2);
    await totals.getByRole('button', { name: 'Günstigste Kombination', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Günstigste Kombination', exact: true });
    await dialog.getByRole('radio', { name: 'Nur DE', exact: true }).click();
    await expect(dialog.getByRole('listitem')).toHaveCount(1);
    await expect(dialog.getByRole('status')).toHaveText(/^Du sparst 1,09\s€\.$/);
    await expect(dialog).toContainText(/Die Bündelung bei Eneba ist 1,09\s€ günstiger/);
    await dialog.getByRole('radio', { name: 'Mit VPN', exact: true }).click();
    await expect(dialog.getByRole('listitem')).toHaveCount(2);
    await expect(dialog.getByRole('status')).toHaveText(/^Du sparst 9,09\s€\.$/);
    await expect(dialog).toContainText('1 Angebot nicht sicher in DE aktivierbar');
    await fits(page);
    if (size === PHONE) {
      await dialog.getByRole('button', { name: 'Abbrechen', exact: true }).click();
      expect(sent).toEqual([]);
    }
  }
  // The price moved while the dialog was open: nothing is taken before the new proposal was seen.
  vpn = 1300;
  await page.getByRole('button', { name: 'Übernehmen', exact: true }).click();
  await expect(page.getByRole('dialog').getByRole('alert')).toContainText('Der Vorschlag ist neu berechnet');
  await expect(page.getByRole('dialog').getByRole('status')).toHaveText(/^Du sparst 8,09\s€\.$/);
  expect(sent).toEqual([]);
  await page.getByRole('button', { name: 'Übernehmen', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect(sent).toEqual([
    {
      expected: [
        { wish_id: id, source: 'eneba', scope: 'home' },
        { wish_id: 'second', source: 'driffle', scope: 'home' },
      ],
      choices: [
        { wish_id: id, source: 'eneba', scope: 'world' },
        { wish_id: 'second', source: 'eneba', scope: 'home' },
      ],
    },
  ]);
  await page.getByRole('button', { name: 'Günstigste Kombination', exact: true }).click();
  await expect(page.getByRole('dialog').getByRole('status')).toHaveText('Deine Auswahl ist auch mit VPN schon die günstigste.');
  await expect(page.getByRole('button', { name: 'Übernehmen', exact: true })).toBeDisabled();
});

test('the fixed fee per order is saved per shop, checked, and empty for none', async ({ page }) => {
  await prepareLayout(page);
  await page.goto('/?view=settings&section=shops');
  const field = page.getByRole('textbox', { name: 'Feste Gebühr je Bestellung (€)', exact: true });
  const estimate = page.getByRole('switch', { name: /Geschätzte Gebühren berücksichtigen/ });
  const before = await estimate.isChecked();
  if (!before) await estimate.click();
  const save = async (text: string) => {
    await field.fill(text);
    const answer = page.waitForResponse(r => r.request().method() === 'PUT' && new URL(r.url()).pathname === '/api/v1/settings');
    await saveSettings(page);
    return (await (await answer).json()).sources.find((s: { id: string }) => s.id === 'eneba').order_fee_cents;
  };
  expect(await save('0,99')).toBe(99);
  await page.reload();
  await expect(field).toHaveValue('0,99');
  await field.fill('100,01');
  await field.blur();
  await expect(page.getByText('Bitte einen Betrag von 0 bis 100 € eingeben oder das Feld leer lassen.')).toBeVisible();
  if (!before) await estimate.click();
  // With the estimate off the text is not read; clear it first, then restore the switch for the other specs.
  if (!before) await estimate.click();
  expect(await save('')).toBeNull();
  if (!before) {
    await estimate.click();
    await saveSettings(page);
  }
});
