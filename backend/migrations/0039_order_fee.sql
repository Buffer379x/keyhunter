-- 1.6.0: a fixed fee per order and shop (Einstellungen → Key-Shops), in cents, on top of the percentage. NULL: none
-- entered. It belongs to the fee estimate of the shop and counts only in the cart, once per shop with a game in it.
ALTER TABLE source_settings ADD COLUMN order_fee_cents INTEGER CHECK(order_fee_cents IS NULL OR order_fee_cents BETWEEN 0 AND 10000);
