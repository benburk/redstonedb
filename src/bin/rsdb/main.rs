//! Command-line access to the schematic database named by `DATABASE_URL`.

mod accounts;
mod builds;
mod categories;
mod inspect;
mod record;
mod refresh;
mod schemati;
mod seed;
mod versions;

use std::{path::PathBuf, str::FromStr as _};

use anyhow::{Context, Result, bail, ensure};
use app::{
    build::{Build, tag},
    db::connect_to_database,
    ingest::similar,
    store,
};
use clap::{Parser, Subcommand};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

use accounts::{list_users, set_role};
use builds::{
    Set, export, export_uploaded, guide_images, remove, search_command, set,
    show,
};
use categories::{define_tag, print_categories, print_tags};
use inspect::{Inspect, inspect_command};
use record::{Record, record_command};
use refresh::refresh;
use seed::{publish, seed};
use versions::{Standardizing, merge, new_version};

/// A database of Minecraft redstone schematics.
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show every field of a schematic
    Show { id: String },
    /// List schematics matching every term, such as
    /// `register vertical alpha -torchless`, or the start of an id, such as
    /// `72e896eb`; with no terms, every schematic
    Search {
        #[arg(allow_hyphen_values = true)]
        terms: Vec<String>,
        /// Only each build's id, one a line, to pass to `refresh`; give it
        /// before the terms, which may start with a hyphen
        #[arg(long)]
        ids: bool,
    },
    /// Write a schematic to a directory under its generated filename: as
    /// the site keeps it, or with `--uploaded` the file its uploader sent,
    /// kept as an archive
    Export {
        id: String,
        #[arg(long, default_value = ".")]
        out: PathBuf,
        /// Copies of a stackable build to join into one: a count, or one per
        /// direction such as `west=7,north=3`
        #[arg(long)]
        copies: Option<String>,
        /// Put glass at two opposite corners of the box `//rstack` stacks,
        /// to select it in game by; with no copies
        #[arg(long)]
        markers: bool,
        /// The file its uploader sent rather than the one the site keeps,
        /// turned to lie as that one does; with no copies or markers
        #[arg(long)]
        uploaded: bool,
        /// With `--uploaded`, the version whose file to write; the current
        /// one when not given
        #[arg(long, requires = "uploaded")]
        version: Option<i64>,
    },
    /// Change fields and tags of a schematic, omitted ones kept, then
    /// refresh it, as `refresh` does
    Set(Box<Set>),
    /// Replace a stored build's file with a new version that fixes it, as
    /// the site's New version page does, warning when it keeps less than
    /// 90% of its blocks and changes more than 10, its inputs and outputs
    /// free to move; then refresh it, as `refresh` does
    NewVersion {
        id: String,
        file: PathBuf,
        /// What it fixes
        #[arg(long)]
        note: Option<String>,
        /// Put the file in place of the current one as a fix to the file,
        /// such as recolouring its blocks: no version added and nothing
        /// compared
        #[arg(long)]
        in_place: bool,
        #[command(flatten)]
        standardizing: Standardizing,
    },
    /// Merge a build into another, as the site's Merge into another build
    /// does: its current file becomes that build's next version, if it may
    /// be one, and it is deleted; then refresh that build, as `refresh`
    /// does
    Merge {
        id: String,
        into: String,
        /// What it fixes; by default, which build it was merged from
        #[arg(long)]
        note: Option<String>,
    },
    /// Delete a schematic
    Remove { id: String },
    /// Bring what is worked out from builds' files up to date, as after a
    /// change to the simulator or the rules: those `ids` name, such as
    /// `rsdb search --ids` lists, or with `--all` every build, each read
    /// again, judged again as its category, its test and timing run again,
    /// and what its building blocks must be kept, for themes. Nothing
    /// reruns on its own
    Refresh {
        /// Builds' ids, or the starts of them
        ids: Vec<String>,
        /// Every build
        #[arg(long, conflicts_with = "ids")]
        all: bool,
        /// Also take out the blocks no part of a build's circuit uses, found
        /// by the rules of redstone, as a new version, only where its test
        /// passes and its timing comes out the same
        #[arg(long)]
        prune: bool,
        /// Also find its lines' roles again, probing it as its category, as
        /// an upload is, for a build whose stored roles a change to probing
        /// would read otherwise
        #[arg(long)]
        probe: bool,
        /// For one build with known failures, require exactly this many
        /// wrong cases. The stored test result is unchanged by this check.
        #[arg(long, conflicts_with_all = ["all", "dry_run", "prune"])]
        expect_wrong: Option<u64>,
        /// Change nothing: work each build out from its file alone and list
        /// where that differs from what is stored, and with `--prune` what
        /// would be taken out; with `--all`, the builds of each category
        /// whose every measured detail is worked out so
        #[arg(long)]
        dry_run: bool,
    },
    /// Check a .schem file, or a stored build by id, or with neither every
    /// build on the list, by function: levers, buttons, and comparators with
    /// air behind in, repeaters and comparators facing air out, what the
    /// site would fix and what only the author can; for one, its inputs and
    /// outputs in buses and what the site recognizes it as with them. Reads
    /// the database only
    Inspect(Inspect),
    /// Record what recognition makes of every fixture or stored build, one
    /// line of JSON each, to compare before and after a change to
    /// recognizing, testing, or laying builds the standard way. Reads the
    /// database only
    Record(Record),
    /// List your Schemati folder, newest first, or fetch one file from it,
    /// such as `temp`, printing where it went; with the session
    /// `SCHEMATI_SESSION` holds, the value of Schemati's sessionId cookie
    Schemati {
        /// A file to fetch, such as `temp` or `temp.schem`
        name: Option<String>,
        /// The directory to fetch it into
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// List known tags by kind, or with `--define` create a new one, named
    /// in full words
    Tags {
        /// A new tag's name, in full words
        #[arg(long)]
        define: Option<String>,
        /// The new tag's kind
        #[arg(long, requires = "define")]
        kind: Option<tag::Kind>,
        /// Abbreviation that filenames write instead of the new tag's name
        #[arg(long, requires = "define")]
        token: Option<String>,
    },
    /// List the standard categories, with their measures, designs, flags,
    /// and aliases, as the code lists them; a category is added there
    Categories,
    /// List accounts with their roles, or with `--role` set one's: user,
    /// mod, or admin
    Users {
        /// An account's Discord username and its new role
        #[arg(long, num_args = 2, value_names = ["USERNAME", "ROLE"])]
        role: Option<Vec<String>>,
    },
    /// Fill a new database for development: the admin account `debug`, as
    /// `/dev/login` makes, and every `.schem` file in `dir` published as its
    /// upload with the details its preview suggests, simulated and stored
    /// whole as it goes in
    Seed {
        #[arg(default_value = "tests/fixtures")]
        dir: PathBuf,
    },
    /// Publish a .schem file as the account with this Discord username
    /// uploading it, every detail as its preview suggests, as an upload is
    /// simulated and stored; `set` then changes what it got wrong, such as
    /// its authors
    Publish {
        file: PathBuf,
        /// The uploader's Discord username
        #[arg(long)]
        user: String,
    },
    /// Draw the How builds are recognized page's example builds into `dir`, one
    /// WebP each, named for the example
    GuideImages { dir: PathBuf },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Builds are recognized and evaluated within the time the site gives
    // them, so what this finds is what the site would.
    app::simulate::budget::enforce();
    if let Command::Schemati { name, out } = &cli.command {
        // Schemati only, so no database is opened.
        return match name {
            Some(name) => schemati::fetch(name, out).await,
            None => schemati::list().await,
        };
    }
    if let Command::Inspect(_) | Command::Record(_) = cli.command {
        // Measuring only, so nothing is written, not even a checkpoint.
        let db = connect_read_only().await?;
        let result = run(&db, cli.command).await;
        db.close().await;
        return result;
    }
    // A command that only reads changes no build, so leaves comparing to
    // the site and the commands that do.
    let reads = matches!(
        cli.command,
        Command::Show { .. }
            | Command::Search { .. }
            | Command::Export { .. }
            | Command::Categories
    );
    let db = connect_to_database().await;
    let result = run(&db, cli.command).await;
    // Builds whose file or category the command changed are compared again.
    if !reads {
        similar::refresh(&db).await?;
    }
    app::db::checkpoint(&db).await?;
    db.close().await;
    result
}

async fn run(db: &SqlitePool, command: Command) -> Result<()> {
    match command {
        Command::Show { id } => show(db, &resolve(db, &id).await?).await,
        Command::Search { terms, ids } => search_command(db, &terms, ids).await,
        Command::Export {
            id,
            out,
            copies,
            markers,
            uploaded: true,
            version,
        } => {
            ensure!(
                copies.is_none() && !markers,
                "an uploaded file is written as it is"
            );
            export_uploaded(db, &id, &out, version).await
        }
        Command::Export {
            id,
            out,
            copies,
            markers,
            ..
        } => export(db, &id, &out, copies.as_deref(), markers).await,
        Command::Set(args) => set(db, *args).await,
        Command::NewVersion {
            id,
            file,
            note,
            in_place,
            standardizing,
        } => {
            let note = note.as_deref();
            new_version(db, &id, &file, note, in_place, &standardizing).await
        }
        Command::Merge { id, into, note } => {
            merge(db, &id, &into, note.as_deref()).await
        }
        Command::Remove { id } => remove(db, &id).await,
        Command::Refresh {
            ids,
            all,
            prune,
            probe,
            expect_wrong,
            dry_run,
        } => {
            refresh(db, &ids, all, (prune, probe), dry_run, expect_wrong).await
        }
        Command::Inspect(args) => inspect_command(db, &args).await,
        Command::Record(args) => record_command(db, &args).await,
        Command::Schemati { .. } => {
            unreachable!("main runs it before opening the database")
        }
        Command::Tags {
            define,
            kind,
            token,
        } => match (define, kind) {
            (Some(name), Some(kind)) => {
                define_tag(db, &name, kind, token.as_deref()).await
            }
            (Some(_), None) => bail!("a new tag needs its --kind"),
            (None, _) => print_tags(db).await,
        },
        Command::Categories => {
            print_categories();
            Ok(())
        }
        Command::Users { role } => match role.as_deref() {
            Some([username, role]) => set_role(db, username, role).await,
            _ => list_users(db).await,
        },
        Command::Seed { dir } => seed(db, &dir).await,
        Command::Publish { file, user } => publish(db, &file, &user).await,
        Command::GuideImages { dir } => guide_images(&dir).await,
    }
}

/// Opens `DATABASE_URL` read-only, applying no migrations, for commands
/// that only measure.
async fn connect_read_only() -> Result<SqlitePool> {
    let url = dotenvy::var("DATABASE_URL").context("DATABASE_URL not set")?;
    let options = SqliteConnectOptions::from_str(&url)?.read_only(true);
    Ok(SqlitePool::connect_with(options).await?)
}

/// Resolves a unique prefix of a schematic id to the full id.
async fn resolve(db: &SqlitePool, prefix: &str) -> Result<String> {
    match store::builds::ids_with_prefix(db, prefix).await?.as_slice() {
        [id] => Ok(id.clone()),
        [] => bail!("no schematic with id {prefix}"),
        _ => bail!("id prefix {prefix} is ambiguous"),
    }
}

async fn load(db: &SqlitePool, id: &str) -> Result<Build> {
    store::builds::get(db, id)
        .await?
        .context("schematic vanished")
}
