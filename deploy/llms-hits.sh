#!/usr/bin/env bash
# Who read /llms.txt, and whether they went on to fetch build files: a line
# for each address and user agent, from the live site's access logs, which
# hold about a week. Files counts those given; refused, those that weren't.
set -euo pipefail

host=${DEPLOY_HOST:?run it through just, which sets DEPLOY_HOST, or set it as user@host}
# shellcheck disable=SC2029
ssh "$host" 'cd /var/log/caddy && { zcat -f redstonedb-*.log.gz 2>/dev/null; cat redstonedb.log; }' |
    jq -nr '
        def path: .request.uri | split("?")[0];
        def notice: path | IN("/llms.txt", "/.well-known/llms.txt", "/about/scraping");
        def file: path | test("^/schematics/[^/]+/(download|diff/|versions/[0-9]+/download)|^/builds/download");
        reduce (inputs | select(notice or file)) as $r ({};
            ($r.request.remote_ip + "\t" + ($r.request.headers["User-Agent"][0] // "-")[0:80]) as $who
            | if ($r | notice) then
                .[$who].read += 1
                | .[$who].at = (.[$who].at // $r.ts)
              elif $r.status == 200 then
                .[$who][if .[$who].at then "after" else "before" end] += 1
              else .[$who].refused += 1 end)
        | to_entries | map(select(.value.read)) | sort_by(.value.at)
        | "\(length) read it\nfirst read\treads\tfiles before\tfiles after\trefused\taddress\tuser agent",
          (.[] | [(.value.at | floor | todate), .value.read, .value.before // 0,
                  .value.after // 0, .value.refused // 0, .key] | join("\t"))'
