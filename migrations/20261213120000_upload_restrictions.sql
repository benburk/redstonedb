ALTER TABLE user ADD COLUMN upload_restriction TEXT
    CHECK (length(trim(upload_restriction)) BETWEEN 1 AND 500);

CREATE TABLE upload_restriction_event (
    id INTEGER PRIMARY KEY,
    actor_id BLOB REFERENCES user (id) ON DELETE SET NULL,
    account_id BLOB REFERENCES user (id) ON DELETE SET NULL,
    -- NULL when uploads were restored.
    reason TEXT CHECK (length(trim(reason)) BETWEEN 1 AND 500),
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX upload_restriction_event_at ON upload_restriction_event (at);

-- Check at the write as well as on entry to the upload routes. A moderator
-- can restrict an account while an upload is being read or simulated.
CREATE TRIGGER restricted_upload
BEFORE INSERT ON build_version
WHEN (SELECT upload_restriction FROM user WHERE id = NEW.added_by) IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'upload restricted');
END;
