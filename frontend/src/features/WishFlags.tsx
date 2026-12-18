import { Icon } from '../components';
import type { WishlistItem } from '../api';
import { itemName } from './catalog-ui';
import { reviewAction, wishFlags } from './wish-pause';
import { saleText, storeSale } from './store-sale';

const CLASS = {
  cart: 'in-cart',
  sale: 'wish-sale',
  low: 'wish-priority low',
  lowest: 'wish-priority lowest',
  paused: 'wish-paused',
  review: 'wish-review',
} as const;
const ICON = { cart: 'cart', sale: 'percent', low: 'gauge', lowest: 'gauge', paused: 'pause', review: 'alert' } as const;

/**
 * The symbols behind a wish's title (1.0.1), each in a small box like a tag (1.5.1): basket, green % of an Xbox Store discount (1.5.0), gauge of a lowered priority (1.3.1), pause, warning. The wishlist shows all three; the cart (`showCart` false)
 * leaves the basket out, since every line is in it. The warning is a button (1.1, PROD-03): it opens the game on the
 * Zuordnungen tab (`onReview`). With a coarse pointer it is 44 px to hit, drawn over the card's opener (wishlist.css).
 */
export function WishFlags({ item, showCart = false, onReview }: { item: WishlistItem; showCart?: boolean; onReview: () => void }) {
  return (
    <>
      {wishFlags(item, showCart).map(flag =>
        flag.kind === 'review' ? (
          <button
            key={flag.kind}
            type="button"
            className={`flag-box ${CLASS.review}`}
            aria-label={reviewAction(item, itemName(item))}
            title={flag.title}
            onClick={onReview}
          >
            <Icon name={ICON.review} size={12} />
          </button>
        ) : (
          <span key={flag.kind} className={`flag-box ${CLASS[flag.kind]}`} role="img" aria-label={flag.label} title={flag.title}>
            <Icon name={ICON[flag.kind]} size={12} />
          </span>
        ),
      )}
    </>
  );
}

/** The green % of a running Xbox Store discount alone (1.5.0), for the game page and the Preisradar. */
export function SaleFlag({ badge, size = 12 }: { badge: WishlistItem['price_badge']; size?: number }) {
  const sale = storeSale(badge?.store);
  if (!sale) return null;
  return (
    <span className="flag-box wish-sale" role="img" aria-label={saleText(sale)} title={saleText(sale)}>
      <Icon name="percent" size={size} />
    </span>
  );
}
