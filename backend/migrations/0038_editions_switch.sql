-- 1.5.2: Einstellungen → Spieleindex switches the comparison of editions. Off: no edition previews are prepared or
-- fetched and the game page has no tab "Editionen"; stored previews and prices stay. On by default, as before.
ALTER TABLE app_settings ADD COLUMN editions_enabled INTEGER NOT NULL DEFAULT 1 CHECK(editions_enabled IN (0, 1));
