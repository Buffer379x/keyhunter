-- 1.7.0: "Einzelkauf prüfen": what an edition consists of (Microsoft catalog) and what its parts cost one by one.
-- A part is an item of its own, hidden like an edition preview (state 'preview'), so searches, prices and shop budgets
-- work as for every game. `game.part` holds its data in the shape of a catalog game (igdb_id 0) and marks it as a part.
ALTER TABLE game ADD COLUMN part TEXT CHECK(part IS NULL OR json_valid(part));
-- The last check of a wish: where it stands, the store product it was read from and the parts as a tree.
CREATE TABLE part_check (
    wish_id TEXT PRIMARY KEY REFERENCES wishlist_item(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK(status IN ('reading', 'ready', 'single', 'unclear', 'not_found', 'unavailable')),
    -- Store id of the edition; `chosen` when the owner named it with a link.
    product_id TEXT,
    chosen INTEGER NOT NULL DEFAULT 0 CHECK(chosen IN (0, 1)),
    title TEXT,
    tree TEXT CHECK(tree IS NULL OR json_valid(tree)),
    checked_at INTEGER,
    lease_until INTEGER NOT NULL DEFAULT 0
);
-- The hidden item behind each part of a check. Two editions with the same add-on share its item.
CREATE TABLE part_item (
    wish_id TEXT NOT NULL REFERENCES part_check(wish_id) ON DELETE CASCADE,
    product_id TEXT NOT NULL,
    item_id TEXT NOT NULL REFERENCES wishlist_item(id) ON DELETE CASCADE,
    PRIMARY KEY(wish_id, product_id)
);
CREATE INDEX part_item_item ON part_item(item_id);
-- Contents the owner has already or does not need; kept when the check runs again.
CREATE TABLE part_skip (
    wish_id TEXT NOT NULL REFERENCES part_check(wish_id) ON DELETE CASCADE,
    product_id TEXT NOT NULL,
    PRIMARY KEY(wish_id, product_id)
);
