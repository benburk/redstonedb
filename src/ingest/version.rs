//! A new file taken as a build's next version: prepared, compared
//! with the current one, and refused where it cannot replace it; and
//! one build merged into another as its next version.

use crate::{
    build::{Build, Prepared},
    compare::blocks::{Comparison, compare, contents, warnings},
    ingest::{
        prepare::{self, Purpose},
        publish,
    },
    interface::inspect,
    schem::{
        self, Blocks,
        turn::{self, Turn},
    },
    store::versions,
};
use sqlx::SqlitePool;

/// Compare the placed circuit, including sign text and container items,
/// ignoring the lever settings and power saved with it.
fn same_layout(old: &Blocks, new: &Blocks) -> bool {
    old.size == new.size
        && old.iter().all(|(pos, state)| {
            let other = new.get(pos);
            (state == other
                || schem::as_placed(state) == schem::as_placed(other))
                && (state == schem::AIR
                    || contents(old, pos) == contents(new, pos))
        })
}

/// The number of build `s`'s version laid block for block as `blocks`,
/// how its levers stand and what is powered aside, if one is.
async fn laid_as(
    db: &SqlitePool,
    s: &Build,
    blocks: &Blocks,
) -> anyhow::Result<Option<i64>> {
    for listed in versions::list(db, &s.id).await? {
        let Some(data) = versions::data(db, &s.id, listed.version).await?
        else {
            continue;
        };
        if same_layout(&Blocks::read(&data)?, blocks) {
            return Ok(Some(listed.version));
        }
    }
    Ok(None)
}

/// A file prepared as the build's next version, how it compares with the
/// current one, why it cannot replace it, and what to warn of when it
/// may.
pub struct Checked {
    pub prepared: Prepared,
    /// The file as given, kept with the version as its uploader sent it.
    pub uploaded: Vec<u8>,
    pub comparison: Comparison,
    pub refusals: Vec<String>,
    pub warnings: Vec<String>,
}

/// Prepares `file`, standardized if asked, as build `s`'s next version and
/// checks it against the current one.
pub async fn check(
    db: &SqlitePool,
    s: &Build,
    file: &[u8],
    standardize: bool,
) -> anyhow::Result<Checked> {
    checked(db, s, file, standardize, None).await
}

/// [`check`], but for a file build `leaving` holds, which a merge moves
/// into `s` and so may be on the site already.
async fn checked(
    db: &SqlitePool,
    s: &Build,
    file: &[u8],
    standardize: bool,
    leaving: Option<&str>,
) -> anyhow::Result<Checked> {
    let current = versions::current_file(db, &s.id).await?.unwrap_or_default();
    let current = Blocks::read(&current)?;
    let (prepared, comparison) = if s.file.bedrock {
        let prepared = prepare::prepare_for(file, Purpose::Bedrock)?;
        let comparison = compare(&current, &prepared.blocks);
        (prepared, comparison)
    } else {
        aligned(&current, s, file, standardize).await?
    };
    let warnings = warnings(comparison);
    let mut refusals = Vec::new();
    // Only problems the current version doesn't have count against it, so
    // a build from before a rule can still be fixed. They are the check by
    // function's, as an upload's, colour playing no part: inputs are its
    // levers, buttons, and comparators with air behind, and outputs its
    // repeaters and comparators facing air.
    if !s.file.bedrock && s.file.conventional {
        // Dust on top of an input is a fault only on a data input, which
        // probing a recognized build checks.
        let current = inspect::inspect(&current);
        let had: Vec<inspect::Rule> =
            current.faults().map(|problem| problem.rule).collect();
        let found = inspect::inspect(&prepared.blocks);
        let broken: Vec<&str> = found
            .faults()
            .filter(|problem| !had.contains(&problem.rule))
            .map(|problem| problem.message.as_str())
            .collect();
        match broken.as_slice() {
            [] => {}
            [only] => refusals.push(format!("New convention problem: {only}")),
            [first, ..] => refusals.push(format!(
                "{} new convention problems, such as: {first}",
                broken.len()
            )),
        }
    }
    let holder = versions::holder(db, &prepared.sha256).await?;
    match holder {
        Some((other, number)) if other == s.id => {
            refusals.push(format!("Same file as version {number}"));
        }
        Some((other, _)) if leaving == Some(other.as_str()) => {}
        Some(_) => refusals
            .push("File already on the site as another build".to_owned()),
        None if !s.file.bedrock => {
            // Laid the same as a version before, only how its levers stood
            // and its power differing, it is that version again, which
            // comes to rest with its inputs at logical 0 all the same.
            if let Some(number) = laid_as(db, s, &prepared.blocks).await? {
                refusals.push(format!(
                    "Same as version {number} after ignoring lever settings and power"
                ));
            }
        }
        None => {}
    }
    Ok(Checked {
        prepared,
        uploaded: file.to_vec(),
        comparison,
        refusals,
        warnings,
    })
}

/// Checks the Java file in each orientation and keeps the closest match
/// to the current version.
async fn aligned(
    current: &Blocks,
    s: &Build,
    file: &[u8],
    standardize: bool,
) -> anyhow::Result<(Prepared, Comparison)> {
    // An adder's or register's inputs are its levers and buttons, given
    // their roles by probing before standardizing, as an upload's are.
    let coloured = if standardize {
        publish::probed(file, &s.category).await?
    } else {
        file.to_vec()
    };
    // Saved again from the game, it may lie another way than the version
    // before: it is compared turned and mirrored as matches that best.
    let mut best: Option<(Prepared, Comparison)> = None;
    for mirrored in [false, true] {
        for quarters in 0..4 {
            let turned = turn::turned(&coloured, Turn { mirrored, quarters })?;
            let prepared =
                prepare::prepare_for(&turned, Purpose::of(s, standardize))?;
            let comparison = compare(current, &prepared.blocks);
            if best
                .as_ref()
                .is_none_or(|(_, b)| comparison.changed < b.changed)
            {
                best = Some((prepared, comparison));
            }
        }
    }
    Ok(best.expect("it was compared at least once"))
}

/// Moves build `from`'s current file into build `into` as its next version,
/// added by `by`, with `note`, its uploader's file kept, and deletes `from`, as a
/// build uploaded on its own is folded into the one it fixes: the file is
/// checked as any new version of `into` is, but for `from` holding it.
/// Returns the version's number, or why it can't be one.
pub async fn merge(
    db: &SqlitePool,
    from: &Build,
    into: &Build,
    by: Option<uuid::Uuid>,
    note: &str,
) -> anyhow::Result<Result<i64, Vec<String>>> {
    if from.id == into.id {
        return Ok(Err(vec!["Can't merge a build into itself".to_owned()]));
    }
    if from.file.bedrock != into.file.bedrock {
        return Ok(Err(vec![
            "Can't merge builds of different editions".to_owned(),
        ]));
    }
    let Some(number) = versions::list(db, &from.id)
        .await?
        .first()
        .map(|v| v.version)
    else {
        return Ok(Err(vec!["Missing file to merge".to_owned()]));
    };
    let file = versions::file(db, &from.id, number)
        .await?
        .ok_or_else(|| anyhow::anyhow!("its version {number} has no file"))?;
    let checked = checked(db, into, &file, false, Some(&from.id)).await?;
    if !checked.refusals.is_empty() {
        return Ok(Err(checked.refusals));
    }
    let uploaded = versions::uploaded(db, &from.id, number).await?;
    // A file is held by one version at most, so `from` goes first, its file
    // and its uploader's read already and every check passed.
    let mut tx = db.begin().await?;
    crate::store::builds::purge(&mut *tx, &from.id).await?;
    let how = versions::Replacing::NextVersion {
        added_by: by,
        added_from: None,
        note: Some(note),
        restores: None,
    };
    let added =
        versions::replace_in(&mut tx, &into.id, &checked.prepared, how).await?;
    tx.commit().await?;
    if let Some(uploaded) = uploaded {
        versions::set_uploaded(db, &into.id, added, &uploaded).await?;
    }
    Ok(Ok(added))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_text_and_inventory_fixes_are_new_versions() {
        let old = Blocks::read(include_bytes!(
            "../../tests/fixtures/rca-1-strength-inputs.schem"
        ))
        .unwrap();
        let mut sign = old.clone();
        let line = sign
            .signs
            .values_mut()
            .flatten()
            .find(|s| *s == "3ss")
            .unwrap();
        *line = "2ss".to_owned();
        assert!(!same_layout(&old, &sign));
        assert_eq!(compare(&old, &sign).changed, 1);

        let mut barrel = old.clone();
        let items = barrel.containers.values_mut().next().unwrap();
        items.clear();
        assert!(!same_layout(&old, &barrel));
        assert_eq!(compare(&old, &barrel).changed, 1);
    }

    #[test]
    fn resaving_power_and_reordering_items_are_still_duplicates() {
        let mut old = Blocks::read(include_bytes!(
            "../../tests/fixtures/rca-1-strength-inputs.schem"
        ))
        .unwrap();
        old.containers
            .values_mut()
            .next()
            .unwrap()
            .push(("minecraft:stone".to_owned(), 1));
        let mut new = old.clone();
        new.containers.values_mut().next().unwrap().reverse();
        new.comparators.clear();
        assert!(same_layout(&old, &new));
        let lever = |powered| {
            Blocks::from_grid([1;3], &[
            ([0;3], format!("minecraft:lever[face=floor,facing=east,powered={powered}]"))
        ].into())
        };
        assert!(same_layout(&lever(false), &lever(true)));
    }
}
