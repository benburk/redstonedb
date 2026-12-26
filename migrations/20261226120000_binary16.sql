-- Move only the tested public schematics. The deployment's Reprobe-Build
-- runs recognition and measurement to establish each build’s status.
UPDATE build SET
    category = 'floating_point_adder', name = NULL, width = 16,
    encoding = 'bin', conventional = 1, compared_as = NULL,
    latency = NULL, synchronized = NULL, throughput = NULL,
    unverified = 'Awaiting binary16 adder verification'
WHERE id = '7d873aa17eac6cb846b96e6cbaaa0cf6' AND category = 'other'
    AND visibility = 'public' AND deleted_at IS NULL AND bedrock = 0
    AND unverified IS NULL
    AND EXISTS (
        SELECT 1 FROM current_file
        WHERE build_id = build.id AND version = 5
          AND sha256 = '3adc7493e414e83af1aa08e9c4ec854a0ed4514202681494a86f3056e8010126'
    );

UPDATE build SET
    category = 'floating_point_multiplier', name = NULL, width = 16,
    encoding = 'bin', conventional = 1, compared_as = NULL,
    latency = NULL, synchronized = NULL, throughput = NULL,
    unverified = 'Awaiting binary16 multiplier verification'
WHERE id = 'ee855da4183bed96791f5fe4ff032870' AND category = 'other'
    AND visibility = 'public' AND deleted_at IS NULL AND bedrock = 0
    AND unverified IS NULL
    AND EXISTS (
        SELECT 1 FROM current_file
        WHERE build_id = build.id AND version = 1
          AND sha256 = '2fbbb358ddb4f97cd5eb2dca205a90439281abdcc5f5655ff766785f3ec525c2'
    );
