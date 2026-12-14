CREATE TABLE visibility_hold (
    build_id TEXT PRIMARY KEY NOT NULL REFERENCES build (id) ON DELETE CASCADE
) STRICT;

-- Keep the build's identity and title as they were when staff acted, even
-- if it is renamed or eventually purged. A build without an uploader
-- still has a record of the action for the moderation log.
CREATE TABLE moderation_notice (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    recipient_id BLOB REFERENCES user (id) ON DELETE CASCADE,
    actor_id BLOB REFERENCES user (id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'visibility', 'delete', 'restore', 'release', 'restrict_uploads', 'restore_uploads'
    )),
    build_id TEXT,
    build_title TEXT,
    visibility TEXT CHECK (visibility IN ('public', 'unlisted', 'private')),
    reason TEXT,
    edit_id INTEGER UNIQUE REFERENCES edit (id) ON DELETE SET NULL,
    deletion_id INTEGER UNIQUE REFERENCES deletion (id) ON DELETE SET NULL,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    unread INTEGER NOT NULL DEFAULT 1 CHECK (unread IN (0, 1))
) STRICT;

CREATE INDEX moderation_notice_inbox ON moderation_notice (recipient_id, id DESC);
CREATE INDEX moderation_notice_unread ON moderation_notice (recipient_id) WHERE unread;
