//! Files for unit tests to start from.

use std::collections::BTreeMap;

use crate::schem::{self, Blocks, Pos};

/// The fixture `name` with its input colours, lime, light blue, and
/// magenta, turned white, as a build without colour conventions is.
pub(super) fn uncoloured(name: &str) -> Vec<u8> {
    let data = std::fs::read(format!("tests/fixtures/{name}.schem")).unwrap();
    let blocks = Blocks::read(&data).unwrap();
    let changes: BTreeMap<Pos, String> = blocks
        .iter()
        .filter(|&(_, state)| {
            [
                crate::interface::colour::INPUT_COLOURS[0],
                crate::interface::colour::INPUT_COLOURS[1],
                crate::interface::colour::CONTROL,
            ]
            .iter()
            .any(|c| schem::short(state) == format!("{c}_concrete"))
        })
        .map(|(pos, _)| (pos, "minecraft:white_concrete".to_owned()))
        .collect();
    crate::schem::edit(&data, &changes).unwrap()
}
