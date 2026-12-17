-- 1.5.1: where a price alarm looks. 'home' (as before): offers that work in the target country, the Xbox Store included;
-- 'world': the cheapest region too, which usually needs a VPN to activate. Existing alarms keep 'home'.
ALTER TABLE alert_rule ADD COLUMN reach TEXT NOT NULL DEFAULT 'home' CHECK(reach IN ('home','world'));
-- The offer of a queued message does not work in the target country without a VPN (only with reach 'world').
ALTER TABLE alert_outbox ADD COLUMN vpn INTEGER NOT NULL DEFAULT 0 CHECK(vpn IN (0,1));
