-- 1.6.2: titles are compared in one spelling ("II" and "2", "Game of the Year" and "GOTY", signs and accents), and the
-- search of the Xbox Store finds titles with signs. Search the shops again for every wish; the searches run in their turn,
-- within the daily budget, and running jobs are left alone. The index of the shops is brought up to date at the start
-- (shops::upgrade_candidates).
UPDATE shop_job SET due=MIN(due,unixepoch()) WHERE lease_until<=unixepoch() AND wish_id IS NOT NULL;
