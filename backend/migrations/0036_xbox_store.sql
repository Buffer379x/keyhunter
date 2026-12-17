-- 1.5.0: the Xbox Store of the target country as an offer source (official Microsoft catalog). Like a key shop it has
-- its own interval (8 hours) and daily budget. The store has no fees: its fee estimate is on at 0 %, so the price counts
-- unchanged in the view "Mit Gebühren" too (the settings keep it that way). It has no index (no discovery job): every wish searches
-- the store's catalog itself, so the searches of the existing wishes are queued here, paced like an import.
INSERT INTO source_settings(id, kind, enabled, fee_estimation_enabled, fee_basis_points, configured, poll_interval_seconds)
    VALUES ('xbox', 'shop', 1, 1, 0, 1, 28800);
INSERT INTO shop_state(source) VALUES ('xbox');
INSERT OR IGNORE INTO shop_job(source, wish_id, due, initial)
    SELECT 'xbox', id, 0, 0 FROM wishlist_item WHERE state != 'owned';
