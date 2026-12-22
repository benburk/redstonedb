-- Accounts take only so many different builds in a day and a month; see
-- src/store/quota.rs. Downloads are in `download` already. This is the
-- builds each account has seen in 3D within the month, each since it first
-- did.
CREATE TABLE build_view (
    user_id BLOB NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    build_id TEXT NOT NULL REFERENCES build (id) ON DELETE CASCADE,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (user_id, build_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX build_view_by_build ON build_view (build_id);

-- Whether an admin gives the account a mod's limits.
ALTER TABLE user ADD COLUMN higher_limits INTEGER NOT NULL DEFAULT 0
    CHECK (higher_limits IN (0, 1));

-- Admins are told of an account nearing its limits, its `actor_id`, which
-- is a new kind of notice.
CREATE TABLE moderation_notice_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    recipient_id BLOB REFERENCES user (id) ON DELETE CASCADE,
    actor_id BLOB REFERENCES user (id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'visibility', 'delete', 'restore', 'release', 'restrict_uploads',
        'restore_uploads', 'many_builds'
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
INSERT INTO moderation_notice_new
    (id, recipient_id, actor_id, kind, build_id, build_title, visibility,
     reason, edit_id, deletion_id, at, unread)
SELECT id, recipient_id, actor_id, kind, build_id, build_title, visibility,
       reason, edit_id, deletion_id, at, unread
FROM moderation_notice;
DROP TABLE moderation_notice;
ALTER TABLE moderation_notice_new RENAME TO moderation_notice;
CREATE INDEX moderation_notice_inbox ON moderation_notice (recipient_id, id DESC);
CREATE INDEX moderation_notice_unread ON moderation_notice (recipient_id) WHERE unread;
CREATE INDEX moderation_notice_many_builds ON moderation_notice (actor_id, at)
    WHERE kind = 'many_builds';
