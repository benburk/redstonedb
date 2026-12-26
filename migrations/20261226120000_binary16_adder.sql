-- Move only the tested public schematic. The deployment's Reprobe-Build
-- runs recognition and measurement before the site lists it as verified.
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
