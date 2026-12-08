-- 1.3.1: the wishlist column "Ersparnis" also shows in red how much more the cheapest offer with VPN costs when the
-- target-country price is the cheapest. On by default; Einstellungen → Allgemein switches it off.
ALTER TABLE app_settings ADD COLUMN vpn_surcharge INTEGER NOT NULL DEFAULT 1 CHECK(vpn_surcharge IN (0, 1));
