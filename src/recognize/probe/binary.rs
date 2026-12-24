//! Reading comparators with air behind as binary inputs. Nothing on such a
//! comparator says whether it takes a hex digit or a bit, so a build no
//! category of hex digits takes is tried with each of them a bit, off at 0
//! and on at one strength, every strength in turn, the strongest that
//! holds kept: a comparator may need exactly one, as a build that
//! subtracts does, so no strength says whether a weaker one works. The
//! strength found goes on a sign, where its author would have put it, so
//! everything after reads the build as it would one they had signed. A
//! sign already giving a strength is left as it is, and so never tried
//! as anything else.

use std::collections::{BTreeMap, HashSet};

use super::Recognition;
use crate::{
    category::Kind,
    interface::{self, inspect, repeater_outputs},
    schem::{self, Blocks, Direction, Pos},
    simulate::budget,
};

/// The lines a sign holds.
const SIGN_LINES: usize = 4;

/// The build in `blocks` recognized with the comparators `report` takes
/// for hex digits read as bits instead, `recognize` telling what a file so
/// signed is, probed as the kind `meant` when one is; `None` for a build
/// with none, one meant as a kind that takes digits, one with no room for
/// the signs, or one no strength makes any kind, or none in the time
/// there is.
pub(super) fn binary(
    blocks: &Blocks,
    report: &inspect::Report,
    meant: Option<Kind>,
    mut recognize: impl FnMut(&[u8]) -> anyhow::Result<Recognition>,
) -> anyhow::Result<Option<Recognition>> {
    if report.digits.is_empty() || meant.is_some_and(Kind::digit_inputs) {
        return Ok(None);
    }
    for strength in (1..=15).rev() {
        let Some(signed) = signed(blocks, report, strength)? else {
            return Ok(None);
        };
        let recognition = match recognize(&signed) {
            Ok(recognition) => recognition,
            Err(err) if budget::ran_out(&err) => return Ok(None),
            Err(err) => return Err(err),
        };
        if recognition.found.is_some() {
            let file = once_a_line(&recognition.file)?;
            return Ok(Some(Recognition {
                file,
                ..recognition
            }));
        }
        if budget::check().is_err() {
            return Ok(None);
        }
    }
    Ok(None)
}

/// The file of `blocks` with `strength` signed on every comparator of
/// `report`'s digit inputs with room for it, as which of them make a line
/// is not known yet; `None` when a run of them has none.
fn signed(
    blocks: &Blocks,
    report: &inspect::Report,
    strength: u8,
) -> anyhow::Result<Option<Vec<u8>>> {
    let mut signs = BTreeMap::new();
    for run in &report.digits {
        let before = signs.len();
        signs.extend(run.bits.iter().filter_map(|&support| {
            let (pos, facing, mut lines) = place(blocks, support)?;
            lines.push(format!("{strength}ss"));
            Some((pos, (facing, lines)))
        }));
        if signs.len() == before {
            return Ok(None);
        }
    }
    Ok(Some(blocks.with_wall_signs(&signs)?.encode()?))
}

/// Where a strength is signed for the input comparator on `support`, as
/// [`interface::comparator_sign`] reads it: the cell under its empty input
/// side, the way a sign there faces, and what one there already says, as
/// an ALU's names operations. `None` where another block is in the way, or
/// its sign is full.
fn place(
    blocks: &Blocks,
    support: Pos,
) -> Option<(Pos, Direction, Vec<String>)> {
    let at = schem::step(support, Direction::Up);
    let facing = repeater_outputs::strength_input(blocks, at)?.facing;
    let pos = schem::step(support, facing);
    if repeater_outputs::is_air(blocks.get(pos)) {
        return Some((pos, facing, Vec::new()));
    }
    let lines = blocks.signs.get(&pos)?;
    if blocks.sign_block(pos) != Some(support) {
        return None;
    }
    let said: Vec<String> = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .cloned()
        .collect();
    (said.len() < SIGN_LINES).then_some((pos, facing, said))
}

/// The file in `data`, its lines found, with the strength of each input
/// line signed once, on its first bit with a sign, which gives the whole
/// line its strength: any other sign saying nothing but it goes.
fn once_a_line(data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let blocks = Blocks::read(data)?;
    let mut extra: HashSet<Pos> = HashSet::new();
    for port in interface::read(&blocks).inputs {
        let supports: Vec<Pos> = port.bits.iter().map(|bit| bit.pos).collect();
        let mut signs = interface::input_strengths(&blocks, &supports)
            .map(|(pos, _)| pos)
            .collect::<Vec<_>>();
        // One that says more keeps the strength, as it stays anyway.
        let alone = |pos: &Pos| {
            let lines = blocks.signs[pos].iter();
            lines.filter(|line| !line.trim().is_empty()).count() == 1
        };
        signs.sort_by_key(alone);
        signs.dedup();
        extra.extend(signs.into_iter().skip(1).filter(alone));
    }
    if extra.is_empty() {
        return Ok(data.to_vec());
    }
    let air = extra.into_iter().map(|pos| (pos, schem::AIR.to_owned()));
    schem::edit(data, &air.collect())
}
