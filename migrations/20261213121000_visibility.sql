-- Builds that were hidden from lists already had shareable links.
ALTER TABLE build ADD COLUMN visibility TEXT NOT NULL DEFAULT 'public'
    CHECK (visibility IN ('public', 'unlisted', 'private'));
UPDATE build SET visibility = 'unlisted' WHERE public = 0;
ALTER TABLE build DROP COLUMN public;
