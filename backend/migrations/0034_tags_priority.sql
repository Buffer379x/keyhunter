-- 1.3.0: own tags for wishes, and a lower check priority per wish.
-- priority: 0 normal, 1 niedrig (every check interval three times as long), 2 sehr niedrig (eight times).
ALTER TABLE wishlist_item ADD COLUMN priority INTEGER NOT NULL DEFAULT 0 CHECK (priority IN (0, 1, 2));

-- AUTOINCREMENT: the id of a deleted tag is never given to a new one (a stored filter choice cannot point at another tag).
-- fold: the name in lower case as the server folds it (Unicode, so "SPÄTER" and "später" are one tag).
CREATE TABLE tag (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 30 AND name = trim(name)),
    fold TEXT NOT NULL UNIQUE,
    color TEXT NOT NULL CHECK (color IN ('blue', 'teal', 'green', 'yellow', 'orange', 'pink', 'purple', 'grey')),
    created_at INTEGER NOT NULL
);

CREATE TABLE wish_tag (
    wish_id TEXT NOT NULL REFERENCES wishlist_item(id) ON DELETE CASCADE,
    tag_id INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
    PRIMARY KEY (wish_id, tag_id)
) WITHOUT ROWID;
CREATE INDEX wish_tag_tag ON wish_tag(tag_id);
