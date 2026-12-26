//! What recognizing a build changes in its file: blocks the simulator does
//! not model swapped before it is read, and, once it is read, its signs
//! and lamps taken out and its lines' roles kept.

use std::collections::BTreeMap;

use crate::{
    category::Kind,
    schem::{
        self, Blocks, Direction, Pos,
        lines::{self, Role},
    },
};

/// The file in `data` with what the simulator does not model but redstone
/// treats as a plain block in its place: a slab, stairs, or glowstone as
/// white stained glass, which redstone sees through as it does them, and a
/// furnace, cauldron, or cake as a barrel giving the same strength. Every
/// colour stays.
pub(super) fn simulatable(data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let data = crate::standard::standardize::barrels(data, &[])?;
    let blocks = Blocks::read(&data)?;
    let changes: BTreeMap<Pos, String> = blocks
        .iter()
        .filter(|&(_, state)| schem::block::like_glass(schem::short(state)))
        .map(|(pos, _)| (pos, "minecraft:white_stained_glass".to_owned()))
        .collect();
    if changes.is_empty() {
        return Ok(data);
    }
    crate::schem::edit(&data, &changes)
}

/// The file in `data`, which carries no roles, carrying those its shape
/// gives it, see [`crate::interface::shaped_roles`]: as every reading of a
/// file with none would read its lines, but kept, so turning it moves them
/// with its blocks rather than reading them again as it then lies. A file
/// that can't be read is left as it is.
pub(super) fn shaped(data: &[u8]) -> Vec<u8> {
    let roles = Blocks::read(data)
        .map(|blocks| crate::interface::shaped_roles(&blocks));
    match roles {
        Ok(roles) if !roles.is_empty() => {
            lines::with(data, Some(&roles)).unwrap_or_else(|_| data.to_vec())
        }
        _ => data.to_vec(),
    }
}

/// The file in `data`, carrying the roles probing found, found to be a `kind`
/// or read as one whose test got cases wrong, less its signs: the site names
/// its lines itself, keeping the names signs gave them with its roles. An
/// ALU's sign on a control or status line stays, naming the operations a line
/// chooses and which status line is its carry out, overflow, shift out, or
/// zero, as does a barrel shifter's, naming the amount a line shifts by:
/// their tests read them, and without them its lines read as one, which no
/// test takes. A register's, RAM's, or buffer's go, as its test finds which
/// line reads and which writes itself. A sign marking a bus's least or most
/// significant bit stays too, whatever the kind, as its buses are read in the
/// order it gives. Its lamps, which only show a signal, become plain solid
/// blocks; see [`unlit`].
pub(super) fn unlabelled(kind: Kind, data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let reads_signs = matches!(
        kind,
        Kind::Alu
            | Kind::BarrelShifter
            | Kind::FloatingPointAdder
            | Kind::FloatingPointMultiplier
    );
    let blocks = Blocks::read(data)?;
    // A status line's sign hangs on the block holding its output up, which
    // carries its role, as a control line's does on its lever's block.
    let on_line = |pos: Pos| {
        blocks.sign_block(pos).is_some_and(|block| {
            matches!(
                blocks.roles.as_ref().and_then(|roles| roles.get(block)),
                Some(Role::Control | Role::Status)
            )
        })
    };
    let orders = |lines: &[String]| {
        lines.iter().any(|line| {
            matches!(line.trim().to_lowercase().as_str(), "lsb" | "msb")
        })
    };
    let mut changes: BTreeMap<Pos, String> = blocks
        .signs
        .iter()
        .filter(|&(&pos, lines)| {
            let input = blocks.sign_block(pos).is_some_and(|block| {
                crate::interface::input_strengths(&blocks, &[block])
                    .any(|(sign, _)| sign == pos)
            });
            let stays = (reads_signs && on_line(pos)) || orders(lines) || input;
            !stays
        })
        .map(|(&pos, _)| (pos, schem::AIR.to_owned()))
        .collect();
    changes.extend(
        unlit(&blocks)
            .into_iter()
            .map(|pos| (pos, SOLID.to_owned())),
    );
    if changes.is_empty() {
        return Ok(data.to_vec());
    }
    crate::schem::edit(data, &changes)
}

/// The solid block a lamp gives way to.
pub(super) const SOLID: &str = "minecraft:white_concrete";

/// The lamps in `blocks` that may give way to a plain solid block: as
/// redstone a lamp is one, powered and passing power on alike, and lit it
/// only shows the signal. A lamp an observer watches stays, as it sees the
/// lamp light, and so does one holding up an output's component, which
/// may be what marks that output; see `docs/conventions.md`.
fn unlit(blocks: &Blocks) -> Vec<Pos> {
    let observed = |pos: Pos| {
        Direction::ALL.into_iter().any(|side| {
            let next = schem::step(pos, side);
            let state = blocks.get(next);
            schem::short(state) == "observer"
                && Direction::facing(state)
                    .is_some_and(|facing| schem::step(next, facing) == pos)
        })
    };
    let holds_output = |pos: Pos| {
        let above = schem::step(pos, Direction::Up);
        matches!(
            blocks.roles.as_ref().and_then(|roles| roles.get(above)),
            Some(Role::Output(_) | Role::Status)
        )
    };
    blocks
        .iter()
        .filter(|(_, state)| schem::short(state) == "redstone_lamp")
        .map(|(pos, _)| pos)
        .filter(|&pos| !observed(pos) && !holds_output(pos))
        .collect()
}
