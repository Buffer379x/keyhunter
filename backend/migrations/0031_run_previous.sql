-- 1.1.7: what a product fetch replaced when the value changed (lowest price "1299 ct" or the availability), shown in the Abrufstatus.
ALTER TABLE job_run ADD COLUMN previous TEXT;
