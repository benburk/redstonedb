//! A version's file as its uploader sent it, kept as an archive: laid as
//! the stored file lies, and carried by a version the site makes of it,
//! such as one with its unused blocks taken out.

mod common;

use app::{
    build::Details,
    ingest::{
        details::{self, Candidate},
        publish,
    },
    schem::Blocks,
    store::versions::{self, Replacing},
};

/// Each block of `data`, by position, for comparing two files block by
/// block whatever their bytes.
fn placed(data: &[u8]) -> Vec<(app::schem::Pos, String)> {
    let blocks = Blocks::read(data).unwrap();
    let mut placed: Vec<_> = blocks
        .iter()
        .map(|(pos, state)| (pos, state.to_owned()))
        .collect();
    placed.sort();
    placed
}

#[tokio::test]
async fn an_uploaded_file_is_laid_as_stored_and_carried() {
    let db = common::database().await;
    let first = common::conventional("alpha-rca");
    let given = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let ready = details::check(&db, given, Candidate::of(&first), false)
        .await
        .unwrap()
        .unwrap();
    let id = publish::store(&db, &first, &ready, None, None, None, None)
        .await
        .unwrap()
        .unwrap();
    // With none kept, it is the stored file.
    let stored = versions::uploaded(&db, &id, 1).await.unwrap().unwrap();
    assert_eq!(placed(&stored), placed(&first.data));

    // The author's copy in blue wool, turned a half turn, is kept laid as
    // the stored file lies.
    let blocks = Blocks::read(&first.data).unwrap();
    let wool: std::collections::BTreeMap<_, _> = blocks
        .iter()
        .filter(|(_, state)| app::schem::short(state) == "white_concrete")
        .map(|(pos, _)| (pos, "minecraft:blue_wool".to_owned()))
        .collect();
    let authors = app::schem::edit(&first.data, &wool).unwrap();
    let turn = app::schem::turn::Turn {
        mirrored: false,
        quarters: 2,
    };
    let turned = app::schem::turn::turned(&authors, turn).unwrap();
    versions::set_uploaded(&db, &id, 1, &turned).await.unwrap();
    let kept = versions::uploaded(&db, &id, 1).await.unwrap().unwrap();
    assert_eq!(placed(&kept), placed(&authors));

    // A version the site makes of it keeps its uploader's file.
    let mut pruned = common::conventional("alpha-rca");
    pruned.data = app::schem::edit(
        &first.data,
        &std::collections::BTreeMap::from([(
            *wool.keys().next().unwrap(),
            "minecraft:air".to_owned(),
        )]),
    )
    .unwrap();
    pruned.sha256 = app::schem::sha256(&pruned.data);
    let how = Replacing::NextVersion {
        added_by: Some(app::account::REDSTONEDB),
        added_from: None,
        note: Some("Unused blocks taken out"),
        restores: None,
    };
    versions::replace(&db, &id, &pruned, how).await.unwrap();
    let carried = versions::uploaded(&db, &id, 2).await.unwrap().unwrap();
    assert_eq!(placed(&carried), placed(&authors));
}

/// A new version saved again from the game lying another way, here a half
/// turn, is compared turned back, so it keeps every block.
#[tokio::test]
async fn a_turned_new_version_is_compared_turned_back() {
    let db = common::database().await;
    let first = common::conventional("alpha-rca");
    let given = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let ready = details::check(&db, given, Candidate::of(&first), false)
        .await
        .unwrap()
        .unwrap();
    let id = publish::store(&db, &first, &ready, None, None, None, None)
        .await
        .unwrap()
        .unwrap();
    let s = app::store::builds::get(&db, &id).await.unwrap().unwrap();
    let turn = app::schem::turn::Turn {
        mirrored: true,
        quarters: 2,
    };
    let turned = app::schem::turn::turned(&first.data, turn).unwrap();
    let checked = app::ingest::version::check(&db, &s, &turned, false)
        .await
        .unwrap();
    assert_eq!(checked.comparison.changed, 0);
}
