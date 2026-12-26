# Development

How to run RedstoneDB, its command-line tool, and how the code is laid out. What the site does is in the [README](../README.md).

## Running the site

Running the site needs Rust, [`just`](https://just.systems), and a C compiler: `build-essential` on Debian or Ubuntu, the Xcode command-line tools on macOS. `rust-toolchain.toml` pins Rust, so [rustup](https://rustup.rs) installs the right version on the first build. SQLite is compiled in, and TLS needs no OpenSSL. `nix develop` gives all of it, along with the tools `just check` uses.

```sh
just setup
just serve 3001
```

`just setup` writes `.env` from `.env.example` and, when there is no `database.sqlite3`, fills a new one from the test fixtures with `rsdb seed`. With no port given, `just serve` picks the first port from 3000 that nothing answers on.

A fresh checkout needs no `.env`: the development settings, such as the database's path and Discord login's public ID, are in `.cargo/config.toml`, which Cargo gives to `cargo run` and `cargo test` and never to the deployed binary. `.env` holds only what is your own, such as the Discord secret, and any setting there wins over the committed one. The recipes that reach the live site, `setup live`, `logs`, and `status`, go to `root@redstonedb.com` unless `DEPLOY_HOST` says otherwise.

`just check` also needs `dprint`, `fd`, `ripgrep`, `nixfmt`, and Tailwind CSS v4, which `nix develop` provides.

A development build signs every request in as `DEV_USER`, the admin account `debug` that `rsdb seed` makes; set `DEV_USER` in `.env` to another account's name, or empty to see the site signed out. `/dev/login` signs in as `debug` too, with the role asked for, such as `http://localhost:3001/dev/login?role=user&next=/upload`; only debug builds have that route. Discord login needs `DISCORD_CLIENT_SECRET` in `.env`, and redirects to port 3001, so serve there to sign in with it. On the live site, the first admin is made from the command line, after they have logged in once:

```sh
just rsdb users
just rsdb users --role <discord username> admin
```

`database.sqlite3` is not in git. The server and `rsdb` create it if it is missing and apply pending migrations from `migrations/` when they open it. `rsdb seed` fills a new one with every build in `tests/fixtures`, published as uploads with the details the upload page suggests, each simulated and stored whole as it goes in, as an upload is; it refuses a database that has builds. `just setup live` replaces it with a copy of the live database, backing up the local one to `backups/` first; it needs SSH access to the server. The copy leaves out live sign-ins and the Schemati sessions people gave.

| Recipe            | What it does                                            |
| ----------------- | ------------------------------------------------------- |
| `just setup`      | Write `.env`, and seed the database, if either is gone  |
| `just serve`      | Run the site, on a free port or the one given           |
| `just watch`      | Run the site, restarting when a source file changes     |
| `just rsdb ...`   | Run `rsdb` against this repo's `database.sqlite3`       |
| `just setup live` | Replace the database with a copy of the live one        |
| `just test`       | Run the test suite                                      |
| `just check`      | Lint: formatting, clippy, nixfmt, and a stale `app.css` |
| `just format`     | Format the code and docs                                |
| `just css`        | Build `static/app.css` from `styles/app.css`            |
| `just prepare`    | Refresh the offline query metadata in `.sqlx/`          |

Every pull request runs `just check` and `just test` in the flake's shell, side by side, from `.github/workflows/check.yml`, which also runs on main to keep the build cache pull requests start from. Every push to main deploys it, and nothing else does: `.github/workflows/deploy.yml` runs the suite, then `deploy/deploy.sh`, with the key and host as secrets of the repo's production environment. `just status` shows the commit that is live.

`static/app.css` is committed, so `just serve`, `just build`, and the Nix build need no Tailwind; `just watch` rebuilds it as `styles/app.css` changes. Queries compile against `.sqlx/`, as `.cargo/config.toml` sets `SQLX_OFFLINE=true`, so after changing one, run `just prepare`.

## rsdb

`rsdb` does from the command line what the site does as an admin, and a little more. Ids can be shortened to any unique prefix; `rsdb --help` lists every command.

```console
$ just rsdb inspect build.schem
build.schem: 0 errors; inputs 8 8 1; outputs 8 1
$ just rsdb search 8 bit adder -carry_cancel
0f356d03  1_bit_Ripple_Carry_Adder.schem
bb624bfe  8_bit_Ripple_Carry_Adder.schem
9879770a  8_bit_Carry_Lookahead_Adder.schem
```

The 1-bit slice matches `8 bit` because eight stacked copies of it make an 8-bit adder. The site's search box takes the same words.

```sh
just rsdb show bb62
just rsdb set bb62 --contributor Owenage_ --tag pistonless
just rsdb export bb62 --out ~/.minecraft/config/worldedit/schematics
just rsdb new-version bb62 fixed.schem --note "carry out reads through a repeater"
just rsdb refresh $(just rsdb search --ids adder vertical)
just rsdb refresh --all --prune --dry-run
just rsdb inspect bb62
```

- `refresh` brings what is worked out from builds' files up to date, or every build's with `--all`: it reads each file again, judges the build again as its category, runs its test and timing, and keeps what its building blocks must be, for themes. Nothing reruns on its own after the simulator changes. For one build with known failures, `--expect-wrong N` requires a completed test with exactly N cases wrong. It preserves the failing report. A deployment can request this with a commit trailer of the form `Reprobe-Build: <full-id> expect-wrong=N`. `--prune` also takes out blocks no part of a build's circuit uses, proving with Redpiler that the circuit is unchanged; `--dry-run` changes nothing, working builds out from their files alone and listing each field that differs from what is stored.
- `set` changes a build's details and tags, and `new-version` replaces its file with a fix, as the site's edit page does, keeping the old one, or with `--in-place` fixes the file itself; each then refreshes the build, so nothing it leaves goes stale.
- `inspect` checks a file or build by the rules for inputs and outputs, lists them in buses, and says what the site recognizes it as.

On the server, `deploy/rsdb` runs `rsdb` against the live database as the site's user.

## Internal build API

For maintenance over HTTPS, generate a key with `openssl rand -hex 32`. Set `RSDB_API_KEY` in the server's `/etc/redstonedb.env` and restart `redstonedb`. Replace or remove the setting and restart to rotate or revoke access. The routes are disabled (404) unless the key has at least 32 printable ASCII characters without spaces.

Send `Authorization: Bearer <key>` on each request. Keep the key out of URLs and logs. A missing or wrong key returns 401 even for a signed-in admin. The key grants access to all public builds, including uploads and the ability to rerun measurements. Private, unlisted, deleted and unknown builds return 404. These maintenance downloads do not use an account or change download counts.

- `GET /api/builds?q=float` returns a JSON array of summaries matching the site's search terms. Omit `q` for all public builds. Use the full `id` returned here in the following paths.
- `GET /api/builds/{id}` adds the current version, file metadata, description, authors and stored simulation report. Size is in x, y, z order. Times are in redstone ticks. A missing report is `null`.
- `GET /api/builds/{id}/schem` downloads the current stored file without applying a theme or adding roles.
- `GET /api/builds/{id}/original` downloads the current upload as `rsdb export --uploaded` would. It may be rotated to match the stored file. For older uploads without an archive it uses the stored file with the author's colours where available.
- `POST /api/builds/{id}/refresh` takes no body. It runs the current category's test and measures timing when applicable, saves the results and returns the updated detail. This can take over a minute. A 200 response means the refresh completed. Check `status` and `report` for the test outcome.

## How it works

1. **Ingest.** `ingest/` takes a Sponge `.schem` file in: it reads it (`schem/`), lays it the standard way and fits its box (`standard/`), holds its details to the rules, and stores it. Files live only in `build_version`; a later file becomes a new version only if `compare/` finds it the same build, fixed.
2. **Recognition.** `interface/` finds a build's inputs and outputs and checks each one, and `recognize/` finds each line's role: it drives the build once, reads its lines as each category's, and lets that category's test judge the reading. Roles are stored with the version; the file keeps its author's colours. `works_from.rs` finds the oldest release the build works in.
3. **Simulation.** `category/` holds each category's facts and its test. `simulate/` is the engine: it runs the build in Redpiler through a test's cases, times it, and finds how its copies stack, joined as `//rstack` joins them (`stack/`). `ingest/` runs these once a build is stored, and each result is kept with its file's hash.
4. **Search, leaderboards, and similarity.** `search.rs` parses queries like `register vertical -torchless`, `leaderboard.rs` ranks builds and finds records, and `compare/` scores how alike two builds are by the share of their redstone components that line up.

Every module but `web/` and the binaries is a layer, in the order below, each using only those above it in the list; `tests/layers.rs` holds them to it.

```text
src/
  schem/         reading, writing, and editing .schem files; the bottom layer
  interface/     a build's inputs and outputs, and the rules for them
  stack/         joining copies of a build as //rstack does
  simulate/      the engine: cases, timing, throughput, and stacking in Redpiler
  category/      the standard categories, each with its facts and its test
  standard/      laying a file the standard way, in the blocks the site keeps
  recognize/     what a build is: the roles of its lines, read from what it does
  works_from.rs  the oldest release a file's blocks work in
  compare/       how alike two files are: versions, diffs, and similar builds
  thumbnail.rs   a build drawn small, for cards and link previews
  build/         what a stored build is: its specs, credits, status, and name
  account.rs     who is signed in, and what they may do
  search.rs      finding builds by words
  leaderboard.rs ranking builds, and the records they hold
  external/      Discord, Mojang, player heads, and Schemati
  store/         every query, one module per table or group of tables
  players.rs     who the players behind names are, asking Mojang once
  ingest/        the path from a file to a stored build with its results
  web/           the site, a folder for each part with its routes, handlers, and markup
    browse/      the home page, the listing and its search, and builds like a file
    build/       one build: its page, files, versions, checks, and timing
    submit/      uploading a build, editing one, and the form's live checks
    leaderboard/ the records, and each category's board
    people/      players, accounts, and their heads
    account/     logging in and out, and the settings
    moderation/  the log, and putting back what it lists
    schemati/    a viewer's Schemati folder
    about/       the About pages
    ui/          what pages share: the frame, cards, people, dialogs, and text
  main.rs        the web server
  bin/rsdb/      the command-line tool
static/          fixi, page scripts, and the built app.css
migrations/      the schema, applied in order at startup
tests/           integration tests, with .schem fixtures
deploy/          the server's units, Caddyfile, and scripts
```

The site is axum, maud, and sqlx over SQLite. Pages are server-rendered HTML with forms, using [fixi](https://github.com/bigskysoftware/fixi) for partial swaps. The 3D viewer is [schematic-renderer](https://github.com/Schem-at/schematic-renderer).
