//! A version's file as its uploader sent it, kept as an archive beside the
//! stored file the site standardizes: turned and mirrored to lie as the
//! stored file does, the way under which the most places hold the same
//! kind of block in both, the same redstone component, or a building block
//! of the same kind, solid, see-through, or one a comparator reads, as a
//! furnace is and the barrel standing in for it. A version from before
//! its uploader's file was kept may keep its colours instead, the block
//! its author put in each building block's place, which [`apply`] puts
//! back on its stored file.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use crate::{
    interface::colour,
    schem::{
        self, Blocks, Pos, block,
        turn::{self, Turn},
    },
};

/// The block for each building block's place that differs from the
/// stored file's, in the stored file's positions, as kept for a version
/// from before its uploader's file was.
pub type Colouring = Vec<(Pos, String)>;

/// What kind of block `state` is, for laying an author's file as the
/// stored one lies: air, a component by its name, or a building block by kind.
fn kind(state: &str) -> &str {
    let name = schem::short(state);
    if name == "air" || name.ends_with("sign") {
        // A sign passes redstone by, and standardizing takes most out.
        "air"
    } else if name == "barrel"
        || name == "hopper"
        || colour::barrel_stands_in(name)
    {
        "container"
    } else if block::see_through(name) {
        "see-through"
    } else if name == "redstone_lamp" {
        // A lamp an input's lever sat on was made that input's block.
        "solid"
    } else if block::is_component(name) {
        name
    } else {
        "solid"
    }
}

/// Whether `kind` is a building block's, which a colouring may choose.
fn building(kind: &str) -> bool {
    matches!(kind, "solid" | "see-through" | "container")
}

/// The author's file `original` turned and mirrored to lie as the stored
/// file `stored` does: the way whose blocks, at the best place within it,
/// differ in kind from the fewest of the stored file's. As it is, when no
/// way holds the stored file's box.
pub fn laid_like(original: &[u8], stored: &[u8]) -> Result<Vec<u8>> {
    let stored = Blocks::read(stored)?;
    let mut best: Option<(usize, Vec<u8>)> = None;
    for mirrored in [false, true] {
        for quarters in 0..4 {
            let data = turn::turned(original, Turn { mirrored, quarters })?;
            let turned = Blocks::read(&data)?;
            let room = [0, 1, 2].map(|i| turned.size[i] - stored.size[i]);
            if room.iter().any(|&r| r < 0) {
                continue;
            }
            let mut fewest = usize::MAX;
            for dx in 0..=room[0] {
                for dy in 0..=room[1] {
                    for dz in 0..=room[2] {
                        let differ = stored
                            .iter()
                            .filter(|&(pos, state)| {
                                let [x, y, z] = pos;
                                let theirs =
                                    turned.get([x + dx, y + dy, z + dz]);
                                kind(theirs) != kind(state)
                            })
                            .count();
                        fewest = fewest.min(differ);
                    }
                }
            }
            if best.as_ref().is_none_or(|(n, _)| fewest < *n) {
                best = Some((fewest, data));
            }
        }
    }
    Ok(best.map_or_else(|| original.to_vec(), |(_, data)| data))
}

/// The file in `data` in the colours of `colouring`: each of its places
/// still holding a building block of the kind the colouring's block is,
/// so a place a later version emptied, or a block of another kind, is
/// left as it is.
pub fn apply(data: &[u8], colouring: &Colouring) -> Result<Vec<u8>> {
    let blocks = Blocks::read(data)?;
    let inside = |[x, y, z]: Pos| {
        let [w, h, l] = blocks.size;
        (0..w).contains(&x) && (0..h).contains(&y) && (0..l).contains(&z)
    };
    let mut changes: BTreeMap<Pos, String> = colouring
        .iter()
        .filter(|(pos, block)| {
            inside(*pos)
                && building(kind(block))
                && kind(blocks.get(*pos)) == kind(block)
        })
        .cloned()
        .collect();
    if changes.is_empty() {
        return Ok(data.to_vec());
    }
    lamps_at_rest(data, &blocks, &mut changes)?;
    schem::edit(data, &changes)
}

/// Each lamp among `changes`, a colouring of the file in `data` read as
/// `blocks`, lit as the build at rest lights it, as `//update` would, not
/// as its author's file was saved: the stored file settled with those
/// lamps in it and its levers as they are. Its other building blocks carry
/// power as the author's do, which the simulator may not model, such as
/// wool.
fn lamps_at_rest(
    data: &[u8],
    blocks: &Blocks,
    changes: &mut BTreeMap<Pos, String>,
) -> Result<()> {
    let off = |state: &str| schem::with_property(state, "lit", "false");
    let lamps: BTreeMap<Pos, String> = changes
        .iter()
        .filter(|(_, block)| schem::short(block) == "redstone_lamp")
        .map(|(&pos, block)| (pos, off(block)))
        .collect();
    if lamps.is_empty() {
        return Ok(());
    }
    let with_lamps = Blocks::read(&schem::edit(data, &lamps)?)?;
    let on: BTreeSet<Pos> = blocks
        .iter()
        .filter(|(_, state)| {
            schem::short(state) == "lever"
                && schem::property(state, "powered") == Some("true")
        })
        .map(|(pos, _)| pos)
        .collect();
    let (settled, _) = crate::simulate::settled(&with_lamps, &on)?;
    for (pos, lamp) in lamps {
        let lit = settled
            .get(&pos)
            .and_then(|state| schem::property(state, "lit"))
            .unwrap_or("false");
        changes.insert(pos, schem::with_property(&lamp, "lit", lit));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("tests/fixtures/{name}.schem")).unwrap()
    }

    /// The stored file's first few solid places, made blue wool in a copy
    /// turned a half turn and mirrored: the copy is laid back as the
    /// stored file lies, its wool in the stored file's places.
    #[test]
    fn a_turned_copy_is_laid_as_the_stored_file_lies() {
        let stored = fixture("alpha-rca");
        let blocks = Blocks::read(&stored).unwrap();
        let solid: Vec<Pos> = blocks
            .iter()
            .filter(|(_, state)| kind(state) == "solid")
            .map(|(pos, _)| pos)
            .take(5)
            .collect();
        let wool: BTreeMap<Pos, String> = solid
            .iter()
            .map(|&pos| (pos, "minecraft:blue_wool".to_owned()))
            .collect();
        let authors = schem::edit(&stored, &wool).unwrap();
        let turn = Turn {
            mirrored: true,
            quarters: 2,
        };
        let turned = turn::turned(&authors, turn).unwrap();
        let laid = Blocks::read(&laid_like(&turned, &stored).unwrap()).unwrap();
        for (pos, state) in blocks.iter() {
            let want = if solid.contains(&pos) {
                "minecraft:blue_wool"
            } else {
                state
            };
            assert_eq!(laid.get(pos), want, "at {pos:?}");
        }
    }

    /// Kept colours go back on the stored file's places, but for one of
    /// another kind than the place's, which is left as it is.
    #[test]
    fn kept_colours_go_back_on_places_of_their_kind() {
        let stored = fixture("alpha-rca");
        let blocks = Blocks::read(&stored).unwrap();
        let (pos, _) = blocks.iter().find(|(_, s)| kind(s) == "solid").unwrap();
        let wool = vec![(pos, "minecraft:blue_wool".to_owned())];
        let coloured = Blocks::read(&apply(&stored, &wool).unwrap()).unwrap();
        assert_eq!(coloured.get(pos), "minecraft:blue_wool");
        let glass = vec![(pos, "minecraft:glass".to_owned())];
        assert_eq!(apply(&stored, &glass).unwrap(), stored);
    }
}
