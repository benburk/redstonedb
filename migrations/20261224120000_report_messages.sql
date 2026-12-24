-- What staff said on resolving or dismissing a report; NULL for nothing.
ALTER TABLE build_report ADD COLUMN message TEXT
    CHECK (length(trim(message)) BETWEEN 1 AND 500);
