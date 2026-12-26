-- 1.6.1: the readers of Eneba and Driffle were corrected. Search Eneba again for every wish (products with a trademark
-- sign, an apostrophe or a platform in their address were left out) and fetch the Driffle products again whose price
-- could not be read. Both run in their turn, within the daily budget; running jobs are left alone.
UPDATE shop_job SET due=MIN(due,unixepoch())
WHERE lease_until<=unixepoch() AND (
    (source='eneba' AND wish_id IS NOT NULL)
    OR (source='driffle' AND link_id IN (
        SELECT id FROM offer_link WHERE review!='rejected' AND latest IS NOT NULL AND json_extract(latest,'$.availability')='unknown')));
