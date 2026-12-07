import { expect, test } from '@playwright/test';
import { navTo, signInToFixture } from './helpers';

const markup =
  '<script type="application/ld+json">{"@type":"Product","name":"Fixture Game Xbox Series X Key Global","sku":"fixture",' +
  '"offers":{"@type":"Offer","price":"10.00","priceCurrency":"EUR","availability":"https://schema.org/InStock"}}</script>';

test('adds, verifies, edits and removes a shop at 390 px', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signInToFixture(page);
  await navTo(page, 'Key-Shops');
  const url = 'https://settings-fixture.example/games/sample';
  await page.route('**/api/v1/shops/custom/test', route =>
    route.fulfill({
      status: 403,
      json: { code: 'access_denied', error: 'Der Shop sperrt automatische Abrufe (HTTP 403).' },
    }),
  );
  await page.getByRole('button', { name: 'Shop hinzufügen' }).click();
  const dialog = page.getByRole('dialog', { name: 'Shop hinzufügen' });
  await dialog.getByLabel('Name', { exact: true }).fill('Eigener Test-Shop');
  await dialog.getByLabel('Beispiel-Produktlink').fill(url);
  await expect(dialog.getByLabel('Produktlinks erkennen an')).toHaveValue('/games/*');
  await expect(dialog.getByRole('button', { name: 'Speichern' })).toBeDisabled();
  await dialog.getByRole('button', { name: 'Testen' }).click();
  await expect(dialog.getByRole('alert')).toContainText('HTTP 403');
  const browserIdentity = dialog.getByLabel('Browser-Kennung verwenden');
  await expect(browserIdentity).not.toBeChecked();
  await browserIdentity.check();
  const nextTest = page.waitForRequest('**/api/v1/shops/custom/test');
  await dialog.getByRole('button', { name: 'Testen' }).click();
  expect((await nextTest).postDataJSON().config.browser_user_agent).toBe(true);
  await dialog.getByRole('button', { name: 'Abrufart „Über deinen Browser“ wählen' }).click();
  await expect(browserIdentity).toHaveCount(0);
  await expect(dialog.getByLabel('Abrufart')).toHaveValue('browser');
  await page.unroute('**/api/v1/shops/custom/test');
  await dialog.getByLabel('Gespeicherte Seite hochladen').setInputFiles({ name: 'sample.html', mimeType: 'text/html', buffer: Buffer.from(markup) });
  await dialog.getByRole('button', { name: 'Testen' }).click();
  await expect(dialog.getByRole('heading', { name: 'Erkannt' })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await dialog.getByRole('button', { name: 'Speichern' }).click();
  await expect(page.getByRole('tab', { name: 'Eigener Test-Shop', exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: 'KeyHunter: Preis übernehmen' })).toHaveAttribute('href', /^javascript:/);

  await page.getByRole('button', { name: 'Bearbeiten', exact: true }).click();
  const edit = page.getByRole('dialog', { name: 'Shop bearbeiten' });
  await edit.getByLabel('Name', { exact: true }).fill('Umbenannter Test-Shop');
  await edit.getByLabel('HTML der geöffneten Produktseite einfügen').fill(markup);
  await edit.getByRole('button', { name: 'Testen' }).click();
  await edit.getByRole('button', { name: 'Speichern' }).click();
  await expect(page.getByRole('tab', { name: 'Umbenannter Test-Shop', exact: true })).toBeVisible();

  await page.getByRole('button', { name: 'Löschen', exact: true }).click();
  const confirmation = page.getByRole('dialog', { name: 'Key-Shop löschen' });
  await expect(confirmation).toContainText('0 Zuordnungen');
  await confirmation.getByRole('button', { name: 'Shop löschen' }).click();
  await expect(page.getByRole('tab', { name: 'Umbenannter Test-Shop', exact: true })).toHaveCount(0);
});

test('accepts a product from a second origin, chooses a wish and supports paste and file upload', async ({ page }) => {
  await signInToFixture(page);
  const origin = new URL(page.url()).origin;
  const session = (await (await page.request.get('/api/v1/me')).json()) as { csrf_token: string };
  const headers = { origin, 'X-CSRF-Token': session.csrf_token };
  const url = 'https://capture-fixture.example/games/sample';
  const config = {
    name: 'Übernahme Test-Shop',
    example_url: url,
    mode: 'browser',
    link_pattern: '/games/*',
    discovery: 'none',
    purchase_country: 'DE',
    rules: {},
  };
  const tested = await page.request.post('/api/v1/shops/custom/test', { headers, data: { config, url, html: markup } });
  expect(tested.ok()).toBeTruthy();
  const proof = (await tested.json()) as { test_token: string };
  const created = await page.request.post('/api/v1/shops/custom', { headers, data: { ...config, test_token: proof.test_token } });
  expect(created.status()).toBe(201);
  const { id } = (await created.json()) as { id: string };
  const added = await page.request.post('/api/v1/wishlist', { headers, data: { manual_title: 'Fixture Game', platform_id: 169 } });
  expect(added.status()).toBe(201);
  const { item } = (await added.json()) as { item: { id: string } };

  try {
    await page.route(url, route => route.fulfill({ contentType: 'text/html', body: '<!doctype html><title>Synthetischer Shop</title>' + markup }));
    await page.goto(url);
    // Each capture window gets its own name: a window that is still closing keeps its name for a moment, and
    // window.open with that name then reuses it instead of opening a popup (a 30 s hang of this test up to 1.2.1).
    let captures = 0;
    const openCapture = async () => {
      const popupPromise = page.waitForEvent('popup');
      captures += 1;
      await page.evaluate(
        ([origin, name]) => {
          const popup = window.open(origin + '/?view=capture', name, 'width=560,height=720');
          window.addEventListener('message', event => {
            if (event.origin === origin && event.source === popup && event.data?.type === 'keyhunter-ready') {
              popup?.postMessage({ type: 'keyhunter-capture', url: location.href, html: document.documentElement.outerHTML }, origin);
            }
          });
        },
        [origin, `keyhunter-capture-${captures}`] as const,
      );
      return popupPromise;
    };
    const popup = await openCapture();
    const preview = popup.locator('[aria-label="Produktvorschau"]');
    await expect(preview).toContainText('10,00');
    await popup.getByLabel('Spiel aus der Wunschliste').selectOption(item.id);
    await popup.getByRole('button', { name: 'Zuordnen und speichern' }).click();
    await expect(preview).toContainText('Gespeichert für Fixture Game');

    await popup.getByLabel('JSON oder HTML einfügen').fill(JSON.stringify({ url, html: markup.replace('10.00', '9.00') }));
    await popup.getByRole('button', { name: 'Produktseite übernehmen' }).click();
    await expect(preview).toContainText('9,00');
    await popup.getByLabel('Produkt-URL').fill(url);
    await popup.getByLabel('Oder HTML-Datei auswählen').setInputFiles({
      name: 'sample.html',
      mimeType: 'text/html',
      buffer: Buffer.from(markup.replace('10.00', '8.00')),
    });
    await popup.getByRole('button', { name: 'Produktseite übernehmen' }).click();
    await expect(preview).toContainText('8,00');

    await popup.close();
    const confirmation = await openCapture();
    const confirmPreview = confirmation.locator('[aria-label="Produktvorschau"]');
    await expect(confirmPreview).toContainText('10,00');
    const offersPath = '/api/v1/wishlist/' + item.id + '/offers';
    const before = await (await confirmation.request.get(offersPath)).json();
    expect(before.links[0].quotes[0].base_cents).toBe(800);
    await confirmation.getByRole('button', { name: 'Preis speichern', exact: true }).click();
    await expect(confirmPreview).toContainText('Gespeichert für Fixture Game');
    const after = await (await confirmation.request.get(offersPath)).json();
    expect(after.links[0].quotes[0].base_cents).toBe(1000);
  } finally {
    const removed = await page.request.delete(origin + '/api/v1/shops/custom/' + id, { headers });
    const removedWish = await page.request.delete(origin + '/api/v1/wishlist/' + item.id, { headers });
    expect(removed.status()).toBe(204);
    expect(removedWish.status()).toBe(204);
  }
});
