import test from 'node:test';
import assert from 'node:assert/strict';
import { activationText, confirmable, reviewReasons, reviewSummary } from '../src/features/review-model.ts';
import type { ReviewItem } from '../src/features/review-model.ts';

const item = (patch: Partial<ReviewItem> = {}): ReviewItem => ({
  id: 1,
  wish_id: 'w1',
  game: 'Forza Horizon 5',
  cover_url: null,
  platform_id: 169,
  source: 'eneba',
  name: 'Eneba',
  url: 'https://www.eneba.com/x',
  review: 'pending',
  can_confirm: false,
  mismatch: ['title'],
  manual_allowed: true,
  renamed: null,
  assigned_elsewhere: [],
  product: { name: 'Forza Horizon 5 Premium Edition XBOX LIVE Key GLOBAL', region: 'Global', activation: 'confirmed', availability: 'in_stock' },
  cents: 2490,
  ...patch,
});
const product = item().product;
const other = { wish_id: 'w2', name: 'Halo', platform_id: 169, state: 'wished' };
const labels = (patch: Partial<ReviewItem>) => reviewReasons(item(patch)).map(reason => reason.label);

test('the pills say why a mapping waits', () => {
  assert.deepEqual(labels({}), ['Andere Edition?']);
  assert.deepEqual(labels({ product: { ...product, name: 'Forza Motorsport Key' } }), ['Titel weicht ab']);
  assert.deepEqual(labels({ game: "Tony Hawk's Pro Skater 3 + 4", product: { ...product, name: "TONY HAWK'S PRO SKATER 3 + 4 Deluxe" } }), ['Andere Edition?']);
  assert.deepEqual(labels({ mismatch: ['title', 'platform_unknown'] }), ['Andere Edition?', 'Shop nennt keine Plattform']);
  assert.deepEqual(labels({ mismatch: ['platform', 'key_type'], manual_allowed: false }), ['Kein Xbox-Key', 'Andere Plattform']);
  assert.deepEqual(labels({ mismatch: ['year'] }), ['Gleichnamiges Spiel?']);
  assert.deepEqual(labels({ mismatch: [], can_confirm: true }), ['Noch nicht bestätigt']);
  assert.deepEqual(labels({ mismatch: ['title'], review: 'confirmed', renamed: { from: 'Old', to: 'New' } }), ['Name beim Shop geändert']);
  assert.deepEqual(labels({ mismatch: [], review: 'confirmed', assigned_elsewhere: [other] }), ['Doppelt zugeordnet']);
  assert.match(reviewReasons(item())[0].detail, /„Forza Horizon 5“/);
});

test('confirming is offered only where it settles something', () => {
  assert.equal(confirmable(item()), true);
  assert.equal(confirmable(item({ manual_allowed: false })), false);
  assert.equal(confirmable(item({ review: 'confirmed', assigned_elsewhere: [other] })), false);
  assert.equal(confirmable(item({ review: 'confirmed', renamed: { from: 'Old', to: 'New' } })), true);
});

test('activation and summary in words', () => {
  assert.equal(activationText('confirmed', 'DE'), 'in DE aktivierbar');
  assert.equal(activationText('blocked', 'DE'), 'in DE nicht aktivierbar');
  assert.equal(activationText('unknown', 'DE'), 'Aktivierung in DE ungeklärt');
  assert.equal(activationText('unknown', ''), 'Aktivierung ungeklärt');
  assert.equal(reviewSummary([item()]), '1 Zuordnung braucht deine Entscheidung');
  assert.equal(reviewSummary([item(), item({ id: 2 })]), '2 Zuordnungen in 1 Spiel brauchen deine Entscheidung');
  assert.equal(reviewSummary([item(), item({ id: 2, wish_id: 'w2' })]), '2 Zuordnungen in 2 Spielen brauchen deine Entscheidung');
});
