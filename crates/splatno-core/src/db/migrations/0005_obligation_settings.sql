-- Obligations watchdog settings (social insurance, health insurance, income
-- tax). Exactly one row (id = 1), created on first save; until then core
-- uses the defaults of `ObligationSettings`.
--
-- Version 5. The open tags branch also adds a 0005 migration; whichever of
-- the two merges second must be renumbered before it reaches main.
--
-- Amounts are minor units (haléře), at most 10 000 000 CZK. started_on is an
-- ISO-8601 date between 1990-01-01 and 2100-12-31.
CREATE TABLE obligation_settings (
    id                   INTEGER PRIMARY KEY CHECK (id = 1),
    activity             TEXT    NOT NULL DEFAULT 'main'
                         CHECK (activity IN ('main', 'secondary')),
    health_minimum       INTEGER NOT NULL DEFAULT 1 CHECK (health_minimum IN (0, 1)),
    tax_regime           TEXT    NOT NULL DEFAULT 'standard'
                         CHECK (tax_regime IN ('standard', 'flat_tax')),
    flat_tax_band        INTEGER NOT NULL DEFAULT 1 CHECK (flat_tax_band BETWEEN 1 AND 3),
    student              INTEGER NOT NULL DEFAULT 0 CHECK (student IN (0, 1)),
    started_on           TEXT
                         CHECK (started_on IS NULL OR (
                             started_on GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
                             AND started_on BETWEEN '1990-01-01' AND '2100-12-31')),
    reduced_start        INTEGER NOT NULL DEFAULT 0 CHECK (reduced_start IN (0, 1)),
    social_advance_minor INTEGER
                         CHECK (social_advance_minor IS NULL
                                OR social_advance_minor BETWEEN 0 AND 1000000000),
    health_advance_minor INTEGER
                         CHECK (health_advance_minor IS NULL
                                OR health_advance_minor BETWEEN 0 AND 1000000000),
    last_tax_minor       INTEGER
                         CHECK (last_tax_minor IS NULL
                                OR last_tax_minor BETWEEN 0 AND 1000000000),
    updated_at           TEXT    NOT NULL,
    -- The reduced start runs from the start year, so it needs started_on.
    CHECK (reduced_start = 0 OR started_on IS NOT NULL)
) STRICT;
