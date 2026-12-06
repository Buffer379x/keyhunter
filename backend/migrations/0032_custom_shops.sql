CREATE TABLE custom_shop (
    id TEXT PRIMARY KEY REFERENCES source_settings(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL UNIQUE,
    example_url TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('server','browser')),
    link_pattern TEXT NOT NULL,
    discovery TEXT NOT NULL DEFAULT 'none' CHECK(discovery IN ('none','sitemap','search')),
    sitemap_url TEXT,
    search_url TEXT,
    purchase_country TEXT NOT NULL DEFAULT 'DE',
    rules TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(rules)),
    created_at INTEGER NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1
);
ALTER TABLE job_run ADD COLUMN via TEXT;
