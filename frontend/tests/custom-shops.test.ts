import assert from 'node:assert/strict';
import test from 'node:test';
import { captureBookmarklet, productLinkPattern, readCaptureMessage } from '../src/features/custom-shops.ts';
import { shopNameMap, shopTitle } from '../src/features/shop-names.ts';

test('proposes the pattern from the path of a secure example link', () => {
  assert.equal(productLinkPattern('https://keys.example/product/a-game?ref=mail#top'), '/product/*');
  assert.equal(productLinkPattern('https://keys.example/category/123/a-game/'), '/category/123/*/');
  assert.equal(productLinkPattern('https://keys.example/a-game'), '/*');
  assert.equal(productLinkPattern('https://keys.example/'), '');
  assert.equal(productLinkPattern('http://keys.example/a-game'), '');
});

test('generates a bookmarklet limited to the KeyHunter origin', () => {
  const bookmarklet = captureBookmarklet('https://keyhunter.example:8443');
  assert.match(bookmarklet, /^javascript:/);
  assert.match(bookmarklet, /https:\/\/keyhunter\.example:8443/);
  assert.match(bookmarklet, /keyhunter-ready/);
  assert.match(bookmarklet, /keyhunter-capture/);
  assert.match(bookmarklet, /clipboard\.writeText/);
  assert.doesNotMatch(bookmarklet, /cookie|csrf|localStorage|sessionStorage/i);
});

test('accepts a capture message only with an HTTPS origin matching the product URL', () => {
  const data = { type: 'keyhunter-capture', url: 'https://keys.example/product/game', html: '<title>Spiel</title>' };
  assert.deepEqual(readCaptureMessage('https://keys.example', data), { url: data.url, html: data.html });
  assert.equal(readCaptureMessage('https://other.example', data), null);
  assert.equal(readCaptureMessage('http://keys.example', { ...data, url: 'http://keys.example/product/game' }), null);
  assert.equal(readCaptureMessage('https://keys.example', { ...data, type: 'other' }), null);
});

test('prefers shop names from the API and preserves labels for older responses', () => {
  const names = shopNameMap([
    { id: 'eneba', name: 'Eneba Test' },
    { id: 'custom-keys', name: 'Mein Key-Shop' },
  ]);
  assert.equal(shopTitle('custom-keys', undefined, names), 'Mein Key-Shop');
  assert.equal(shopTitle('custom-keys', 'Neuer Name', names), 'Neuer Name');
  assert.equal(shopTitle('eneba', undefined, names), 'Eneba Test');
  assert.equal(shopTitle('driffle'), 'Driffle');
  assert.equal(shopTitle('custom-missing'), 'custom-missing');
  assert.equal(shopTitle('constructor'), 'constructor');
});
