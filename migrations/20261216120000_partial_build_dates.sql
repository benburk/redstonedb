-- Keep exactly the precision the builder knows, including existing full dates.
ALTER TABLE build ADD COLUMN build_date TEXT CHECK (
    build_date GLOB '[0-9][0-9][0-9][0-9]'
    OR build_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]'
    OR build_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
);
UPDATE build SET build_date = built_on WHERE built_on IS NOT NULL;
ALTER TABLE build DROP COLUMN built_on;
ALTER TABLE build RENAME COLUMN build_date TO built_on;
