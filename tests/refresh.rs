//! Bringing a stored build up to date with its file and its simulation:
//! the details its file and result decide, written over what was typed,
//! and only when they change.

mod common;

use app::{
    build::{Build, Details, Specs, tag},
    ingest::{
        details::{self, Candidate},
        prepare, results,
    },
    interface::{Encoding, Orientation},
    simulate::Report,
    store::builds,
};
use sqlx::{SqlitePool, sqlite::SqlitePoolOptions};

/// An in-memory database with migrations applied, on one connection, so
/// `total_changes()` counts every write.
async fn setup_test_db() -> SqlitePool {
    common::migrated(SqlitePoolOptions::new().max_connections(1)).await
}

/// Stores the fixture `name` as a conventional build with `details`, and
/// returns its id.
async fn store(db: &SqlitePool, name: &str, details: Details) -> String {
    common::store(db, name, details, None).await
}

/// How many rows the connection has written since it opened.
async fn changes(db: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT total_changes()")
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn refreshing_sets_what_the_file_says_then_changes_nothing() {
    let db = setup_test_db().await;
    // Typed wrong in every detail the file decides.
    let typed = Details {
        category: "adder".to_owned(),
        specs: Specs {
            width: Some(4),
            orientation: Orientation::Vertical,
            encoding: Some(Encoding::Hex),
            ..Specs::default()
        },
        ..Details::default()
    };
    let id = store(&db, "alpha-rca", typed).await;

    let report = results::refresh(&db, &id, false).await.unwrap();
    assert!(matches!(report, Some(Report::Ran(_))), "{report:?}");
    assert!(report.unwrap().passed());
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(s.specs.width, Some(8));
    assert_eq!(s.specs.orientation, Orientation::Horizontal);
    assert_eq!(s.specs.encoding, Some(Encoding::Binary));
    assert!(!s.tags.iter().any(|t| t.name == tag::FAILING));
    assert!(results::current(&db, &s).await.unwrap().is_some());

    // The result is current and the details already match, so refreshing
    // again runs nothing and writes nothing.
    let before = changes(&db).await;
    let again = results::refresh(&db, &id, false).await.unwrap();
    assert!(again.is_some_and(|report| report.passed()));
    assert_eq!(changes(&db).await, before);
}

#[tokio::test]
async fn a_build_without_a_test_keeps_no_result() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "other".to_owned(),
        name: Some("piston door".to_owned()),
        specs: Specs {
            latency: Some(64),
            ..Specs::default()
        },
        ..Details::default()
    };
    let id = store(&db, "mult-8-buttons", typed).await;
    assert!(results::refresh(&db, &id, false).await.unwrap().is_none());
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(s.specs.latency, Some(64), "its author's latency stands");
}

#[tokio::test]
#[ignore = "measures whole builds: just test-full"]
async fn an_adders_measured_details_come_from_its_file_not_its_typing() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "adder".to_owned(),
        specs: Specs {
            latency: Some(99),
            throughput: Some(99),
            design: Some("carry_lookahead".to_owned()),
            ..Specs::default()
        },
        ..Details::default()
    };
    let id = store(&db, "rca-slice-capped", typed).await;
    let report = results::refresh(&db, &id, false).await.unwrap();
    assert!(report.is_some_and(|r| r.passed() && r.timing().is_some()));
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(s.specs.design.as_deref(), Some("ripple_carry"));
    assert_ne!(s.specs.latency, Some(99));
    assert!(s.specs.throughput.is_some_and(|t| (2..99).contains(&t)));
}

/// An adder failing its test goes up as an adder all the same, unverified,
/// saying why; a name made from adder is no category for it.
#[tokio::test]
async fn an_adder_failing_its_test_goes_up_unverified() {
    let db = setup_test_db().await;
    let prepared = common::conventional("cca-8-dust-out");
    let as_adder = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let ready = details::check(&db, as_adder, Candidate::of(&prepared), false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ready.details.category, "adder");
    let why = ready.details.unverified.as_deref().unwrap_or_default();
    assert!(why.contains("cases wrong: A="), "{why}");
    let as_other = Details {
        category: "8-bit adder".to_owned(),
        ..Details::default()
    };
    let other = details::check(&db, as_other, Candidate::of(&prepared), false)
        .await
        .unwrap();
    assert!(
        other.is_err_and(|why| why.contains("Expected the category Adder"))
    );
}

/// Unverified as an adder, it is held to the adder test all the same, so
/// its page shows what keeps it from being one, though nothing else is set
/// from it, and it neither ranks nor lists unless asked for.
#[tokio::test]
async fn an_unverified_build_is_tested_as_its_category() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "adder".to_owned(),
        specs: Specs {
            width: Some(8),
            latency: Some(99),
            ..Specs::default()
        },
        ..Details::default()
    };
    let id = store(&db, "cca-8-dust-out", typed).await;
    let report = results::refresh(&db, &id, false)
        .await
        .unwrap()
        .expect("it is tested");
    assert!(report.failed(), "the fixture fails the adder test");
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(s.category, "adder");
    assert!(s.unverified.is_some());
    assert!(!s.verified());
    assert!(s.tags.iter().any(|t| t.name == tag::FAILING));
    assert_eq!(s.specs.latency, Some(99), "its typed details stay");
    assert_eq!(s.specs.width, Some(8));
    let stored = results::current(&db, &s).await.unwrap();
    assert!(stored.is_some_and(|report| report.failed()));
    let board = app::leaderboard::board(
        &[&s],
        &app::leaderboard::Wanted::default(),
        s.measures(),
    );
    assert!(board.builds.is_empty(), "an unverified build never ranks");
}

#[tokio::test]
#[ignore = "measures whole builds: just test-full"]
async fn a_new_file_with_the_same_circuit_keeps_its_result() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let id = store(&db, "rca-slice-capped", typed).await;
    results::refresh(&db, &id, false).await.unwrap();
    let ran_at = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT ran_at FROM simulation WHERE build_id = ?",
        )
        .bind(&id)
        .fetch_one(&db)
        .await
        .unwrap()
    };
    let first = ran_at().await;

    // A copy with a building block recoloured: another file, the same
    // circuit.
    let old = app::store::versions::current_file(&db, &id)
        .await
        .unwrap()
        .unwrap();
    let blocks = app::schem::Blocks::read(&old).unwrap();
    let mut grid: std::collections::HashMap<[i32; 3], String> =
        blocks.iter().map(|(p, s)| (p, s.to_owned())).collect();
    let (&pos, _) = grid
        .iter()
        .find(|(_, s)| s.as_str() == "minecraft:white_concrete")
        .unwrap();
    grid.insert(pos, "minecraft:light_gray_concrete".to_owned());
    let mut nbt = app::schem::decode(&old).unwrap();
    let entities = nbt.take_entities();
    nbt.write_blocks([0, 0, 0], blocks.size, &grid, entities)
        .unwrap();
    let new = app::schem::encode(nbt).unwrap();
    let prepared = prepare::prepare_for(&new, common::IN_PLACE).unwrap();
    let how = app::store::versions::Replacing::NextVersion {
        added_by: None,
        added_from: None,
        note: None,
        restores: None,
    };
    app::store::versions::replace(&db, &id, &prepared, how)
        .await
        .unwrap();

    std::thread::sleep(std::time::Duration::from_millis(1100));
    let report = results::refresh(&db, &id, false).await.unwrap();
    assert!(report.is_some_and(|r| r.passed() && r.timing().is_some()));
    assert_eq!(ran_at().await, first, "it was not simulated again");
}

/// Editing an adder's details, as renaming its author, keeps what the
/// simulation measured: its result on the same file stands, so nothing
/// runs again to set them back.
#[tokio::test]
#[ignore = "measures whole builds: just test-full"]
async fn editing_an_adders_details_keeps_what_was_measured() {
    let db = setup_test_db().await;
    let id = store(
        &db,
        "rca-slice-capped",
        Details {
            category: "adder".to_owned(),
            ..Details::default()
        },
    )
    .await;
    results::refresh(&db, &id, false).await.unwrap();
    let measured = builds::get(&db, &id).await.unwrap().unwrap();
    assert!(
        measured.specs.latency.is_some() && measured.specs.throughput.is_some()
    );

    let mut edited = Details::of(&measured);
    edited.credits.authors = vec!["Someone_Else".to_owned()];
    edited.description = Some("A slice.".to_owned());
    let data = app::store::versions::current_file(&db, &id)
        .await
        .unwrap()
        .unwrap();
    let build = Candidate {
        bedrock: false,
        data: &data,
        conventional: true,
        passes: false,
    };
    let ready = details::check(&db, edited, build, false)
        .await
        .unwrap()
        .unwrap();
    builds::set_details(&db, &id, &ready).await.unwrap();
    results::refresh(&db, &id, false).await.unwrap();

    let s = builds::get(&db, &id).await.unwrap().unwrap();
    // Respelled as the player spells it, whatever that is.
    assert!(
        matches!(s.credits.authors.as_slice(), [name] if name.eq_ignore_ascii_case("someone_else"))
    );
    assert_eq!(s.description.as_deref(), Some("A slice."));
    let fields = |s: &Build| {
        (
            s.specs.width,
            s.specs.orientation,
            s.specs.latency,
            s.specs.synchronized,
            s.specs.throughput,
            s.specs.design.clone(),
            s.logic(),
            s.stacking.clone(),
        )
    };
    assert_eq!(fields(&s), fields(&measured));
}

/// A new version of a circuit tested before takes its result, and still
/// comes to lie with its inputs at logical 0, however its levers were
/// saved.
#[tokio::test]
async fn a_new_version_of_a_tested_circuit_lies_at_logical_zero() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let id = store(&db, "alpha-rca", typed).await;
    assert!(results::refresh(&db, &id, false).await.unwrap().is_some());
    let on = |data: &[u8]| {
        app::schem::Blocks::read(data)
            .unwrap()
            .iter()
            .filter(|(_, state)| {
                state.contains("lever") && state.contains("powered=true")
            })
            .count()
    };
    let current = app::store::versions::current_file(&db, &id)
        .await
        .unwrap()
        .unwrap();
    let levers_on = on(&current);

    // The same circuit, saved with one more lever on and a block touching
    // nothing of it added, so it is a new file.
    let blocks = app::schem::Blocks::read(&current).unwrap();
    let [w, h, l] = blocks.size;
    let stray = (0..w)
        .flat_map(|x| (0..h).flat_map(move |y| (0..l).map(move |z| [x, y, z])))
        .find(|&pos| {
            let near = |[x, y, z]: [i32; 3]| {
                [
                    [1, 0, 0],
                    [-1, 0, 0],
                    [0, 1, 0],
                    [0, -1, 0],
                    [0, 0, 1],
                    [0, 0, -1],
                ]
                .iter()
                .all(|[dx, dy, dz]| {
                    blocks.get([x + dx, y + dy, z + dz]) == app::schem::AIR
                })
            };
            blocks.get(pos) == app::schem::AIR && near(pos)
        })
        .expect("an empty place touching nothing");
    let (pos, lever) = blocks
        .iter()
        .find(|(_, state)| {
            state.contains("lever") && state.contains("powered=false")
        })
        .unwrap();
    let thrown = std::collections::BTreeMap::from([
        (stray, "minecraft:white_concrete".to_owned()),
        (pos, lever.replace("powered=false", "powered=true")),
    ]);
    let data = app::schem::edit(&current, &thrown).unwrap();
    eprintln!(
        "DEBUG same {} lever {lever} on now {}",
        data == current,
        on(&data)
    );
    let mut prepared = prepare::prepare_for(&data, common::IN_PLACE).unwrap();
    prepared.data = data;
    prepared.sha256 = app::schem::sha256(&prepared.data);
    let how = app::store::versions::Replacing::NextVersion {
        added_by: None,
        added_from: None,
        note: None,
        restores: None,
    };
    app::store::versions::replace(&db, &id, &prepared, how)
        .await
        .unwrap();

    let report = results::refresh(&db, &id, false).await.unwrap().unwrap();
    assert!(report.passed());
    let now = app::store::versions::current_file(&db, &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(on(&now), levers_on);
}

/// A failing build probed again keeps the roles of the nearest reading
/// whose test ran, as an upload's are found: a 16-bit adder whose operands
/// are each split in two, its carry out never on, reads as two operands of
/// 16 bits, not four of 8; probed again after, nothing is left to change.
#[test]
fn a_failing_build_probed_again_keeps_its_nearest_reading() {
    let raw = std::fs::read("tests/fixtures/adder-16-split-no-carry-out.schem")
        .expect("fixture is readable");
    let data = app::standard::standardize::without_trapdoors(&raw).unwrap();
    let (file, found) = app::recognize::probe::reprobe(&data, "adder")
        .unwrap()
        .expect("its test ran");
    assert!(!found);
    let lines = app::interface::read(&app::schem::Blocks::read(&file).unwrap());
    let operands: Vec<usize> = lines
        .inputs
        .iter()
        .filter(|port| {
            matches!(port.role, Some(app::schem::lines::Role::Operand(_)))
        })
        .map(|port| port.bits.len())
        .collect();
    assert_eq!(operands, [16, 16]);
    assert!(
        app::recognize::probe::reprobe(&file, "adder")
            .unwrap()
            .is_none()
    );
}

/// A 1-bit carry-save adder is wired as a full adder is, so evaluating its
/// file finds an adder; filed as a carry-save adder, it is still timed, by
/// its sum and its carry both, neither a status line.
#[tokio::test]
async fn a_one_bit_carry_save_adder_is_timed_by_both_outputs() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "carry_save_adder".to_owned(),
        ..Details::default()
    };
    let id = store(&db, "rca-1-carry-in-east", typed).await;
    let report = results::tested(&db, &id, false).await.unwrap().unwrap();
    assert!(report.passed(), "{report:?}");
    let timing = report.timing().expect("timed");
    assert_eq!(timing.outputs.len(), 2);
    assert!(timing.outputs.iter().all(|output| !output.status));
    let slowest = timing.outputs.iter().map(|o| o.latency).max();
    assert_eq!(timing.latency(), slowest);
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(s.specs.latency, slowest.map(|t| t.max(0).into()));
    // Its copies stack into a wider one, as a 1-bit one's must, though its
    // lines are kept as a full adder's carry in and carry out.
    assert!(!s.stacking.is_empty(), "{:?}", s.stacking);
}

/// A 1-bit carry-save adder whose copies don't stack into a wider one is
/// a full adder alone, which goes up as an adder: as a carry-save adder,
/// its test says so, though every case of its own comes out right.
#[tokio::test]
async fn a_one_bit_carry_save_adder_must_stack() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "carry_save_adder".to_owned(),
        ..Details::default()
    };
    let id = store(&db, "rca-1-vert-output-out", typed).await;
    let report = results::tested(&db, &id, false).await.unwrap().unwrap();
    assert!(
        matches!(&report, Report::Broken { reason } if reason == "Copies: expected to stack, found they don't"),
        "{report:?}"
    );

    // As an adder, it passes, stacking or not.
    let db = setup_test_db().await;
    let typed = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let id = store(&db, "rca-1-vert-output-out", typed).await;
    let report = results::tested(&db, &id, false).await.unwrap().unwrap();
    assert!(report.passed(), "{report:?}");
}

/// A build kept as built that works is standardized once it passes so, as
/// an upload of its category is, rather than ranking on no board for a
/// step the site can take itself: so the 32×32 multiplier b7417bdb was
/// left once moved out of Other, its upper product unread.
#[tokio::test]
async fn a_working_build_kept_as_built_is_standardized() {
    let db = setup_test_db().await;
    let typed = Details {
        category: "multiplier".to_owned(),
        ..Details::default()
    };
    let id = store(&db, "mult-8-calculate", typed).await;
    // It works: its test passed.
    let report = results::refresh(&db, &id, false).await.unwrap();
    assert!(report.is_some_and(|report| report.passed()));
    sqlx::query(
        "UPDATE build SET conventional = 0,
            unverified = 'Inputs and outputs can''t be read'
         WHERE id = ?",
    )
    .bind(&id)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("DELETE FROM build_flag WHERE build_id = ?")
        .bind(&id)
        .execute(&db)
        .await
        .unwrap();
    let kept = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(kept.unranked().as_deref(), Some("kept as built"));

    let report = results::refresh(&db, &id, true).await.unwrap();
    assert!(report.is_some_and(|report| report.passed()));
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert!(s.file.conventional);
    assert!(s.unverified.is_none());
    assert!(s.ranks(), "{:?}", s.unranked());
    // Its upper product read from its file, which no detail its author
    // gives says, as a 32×32 multiplier giving 64 bits was named 32×32=32.
    let flags: Vec<&str> = s.flags.iter().map(|flag| flag.name).collect();
    assert_eq!(flags, ["upper_product"]);
}
