CREATE TABLE build_report (
    id INTEGER PRIMARY KEY,
    build_id TEXT NOT NULL REFERENCES build (id) ON DELETE CASCADE,
    reporter BLOB REFERENCES user (id) ON DELETE SET NULL,
    reason TEXT NOT NULL CHECK (reason IN (
        'generated', 'credit', 'content', 'metadata', 'evaluation', 'duplicate', 'other'
    )),
    details TEXT NOT NULL CHECK (length(trim(details)) BETWEEN 1 AND 2000),
    evidence TEXT CHECK (length(evidence) BETWEEN 1 AND 2048),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'dismissed')),
    reviewed_by BLOB REFERENCES user (id) ON DELETE SET NULL,
    reviewed_at TEXT
) STRICT;

CREATE UNIQUE INDEX build_report_open_per_reporter
    ON build_report (build_id, reporter) WHERE status = 'open';
CREATE INDEX build_report_build ON build_report (build_id);
CREATE INDEX build_report_reporter_created ON build_report (reporter, created_at);
CREATE INDEX build_report_queue ON build_report (status, created_at DESC, id DESC);
