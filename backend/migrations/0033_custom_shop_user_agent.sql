ALTER TABLE custom_shop ADD COLUMN browser_user_agent INTEGER NOT NULL DEFAULT 0
    CHECK (browser_user_agent IN (0, 1));
