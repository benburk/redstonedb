//! The check of a build by its function rather than its colours: its
//! inputs are its levers and buttons, and its comparators with nothing
//! behind them, found wherever they are, and its outputs its repeaters and
//! comparators powering nothing, on any block. What the site can put right
//! itself, it does and lists; what only the author can, it names with the
//! blocks at fault.
//!
//! The rules:
//!
//! - An input is a lever, or any button for a pulse, on a solid block, a
//!   lamp too, its input block: on its side, or for a control line on its
//!   top or bottom too. The lever touches nothing else that carries
//!   power.
//! - A signal-strength input, taking a value from 0 to 15, is a comparator
//!   with nothing behind it, the cell its `facing` points at air, giving
//!   out into the build; a tester drives it by putting a barrel there. See
//!   [`repeater_outputs::strength_input`].
//! - The input block drives dust on any side, on top and below too,
//!   torches, repeaters, and comparators, and nothing else powers it or
//!   touches it but plain blocks, a target, and, on top, a redstone block,
//!   none of which power a solid block. One that drives dust is hard: a bus
//!   must drive it through a repeater.
//! - The lever's spot takes a repeater pointed into the input block, so a
//!   bus can drive the input: nothing below it but air or a solid block,
//!   and nothing behind it; and the build compiled with every lever so
//!   swapped is the same circuit, the proof by the rules of redstone.
//! - Every output, data or status, is a repeater or comparator powering
//!   nothing, the cell in front of it air, on a block of any kind or
//!   colour; see [`repeater_outputs::find`]. A repeater gives a bit; whether
//!   a comparator's strength is read as a bit or a value from 0 to 15 its
//!   category's test decides. Each is read by the block holding it up, as
//!   a signal-strength input is.
//! - A repeater with air behind it, beyond the file's box too, is an
//!   input missing its lever and the block it hangs on: nothing can power
//!   it.
//! - A bus's bits run in a line, evenly spaced: straight, or rising one
//!   block for each block across, or two such lines with their bits
//!   alternating, as [`repeater_outputs::lines`] groups outputs.

use std::collections::{BTreeMap, HashSet};

pub use crate::interface::problem::{Problem, Rule, place};
use crate::{
    interface::repeater_outputs,
    schem::{self, Blocks, Direction, Pos, Switch, block},
};

/// What the check found: what it puts right, and what it can't.
#[derive(Default, Debug)]
pub struct Report {
    pub fixes: Vec<String>,
    pub errors: Vec<Problem>,
    /// What else it found, such as which inputs need strong power.
    pub notes: Vec<String>,
    /// The levers and buttons, each by its input block, grouped into buses
    /// and lone lines.
    pub inputs: Vec<Run>,
    /// The signal-strength inputs, each by the block under its comparator,
    /// grouped as outputs are.
    pub digits: Vec<Run>,
    /// The outputs, each by the block under its repeater or comparator,
    /// grouped into buses and lone lines.
    pub outputs: Vec<Run>,
}

/// Inputs or outputs in a line, evenly spaced, from one end to the other;
/// a lone line is a run of one.
#[derive(Debug, Clone)]
pub struct Run {
    pub bits: Vec<Pos>,
    /// From each bit to the next; zero for a lone line.
    pub step: Pos,
}

/// An input: the switch, and what its block drives.
struct Input {
    switch: Switch,
    /// Whether its block drives dust, so it needs strong power.
    hard: bool,
}

/// What the upload page says of a build with no inputs, which tells how
/// to mark one.
pub const NO_INPUTS: &str = "Inputs: expected some, found none";

/// What the upload page says of a build with no outputs, which tells how
/// to mark one.
pub const NO_OUTPUTS: &str = "Outputs: expected some, found none";

/// The check of a build by function: its levers and buttons, its
/// signal-strength inputs, and its outputs, each read by the block
/// holding it, its colour playing no part.
pub fn inspect(blocks: &Blocks) -> Report {
    let mut report = Report::default();
    let inputs = inputs(blocks, &mut report);
    report.inputs = runs(
        &inputs
            .iter()
            .map(|input| {
                (input.switch.block, (input.switch.side, input.switch.button))
            })
            .collect::<Vec<_>>(),
    );
    for run in digits(blocks, &mut report) {
        let strengths: Vec<_> =
            super::input_strengths(blocks, &run.bits).collect();
        if let Some(&(_, strength)) = strengths.first() {
            if let Some(&(_, other)) =
                strengths.iter().find(|&&(_, power)| power != strength)
            {
                problem(
                    &mut report,
                    Rule::ConflictingInputStrength,
                    strengths.iter().map(|&(pos, _)| pos).collect(),
                    &format!(
                        "The comparator input bus has conflicting strengths ({strength}ss and {other}ss)."
                    ),
                    &[],
                );
            }
            report.inputs.push(run);
        } else {
            report.digits.push(run);
        }
    }
    unpowered_repeaters(blocks, &mut report);
    if report.inputs.is_empty()
        && report.digits.is_empty()
        && blocks.switches().is_empty()
    {
        problem(&mut report, Rule::NoInputs, Vec::new(), NO_INPUTS, &[]);
    }
    report.outputs = outputs(blocks, &mut report);
    let supports: HashSet<_> = report
        .outputs
        .iter()
        .flat_map(|r| r.bits.iter().copied())
        .collect();
    for input in &inputs {
        let switch = &input.switch;
        if supports.contains(&switch.block) {
            problem(
                &mut report,
                Rule::SharedInputOutput,
                vec![switch.block, switch.pos],
                if switch.button {
                    "The button at {} shares block {} with an output."
                } else {
                    "The lever at {} shares block {} with an output."
                },
                &[switch.pos, switch.block],
            );
        }
    }
    let hard = inputs.iter().filter(|input| input.hard).count();
    if !inputs.is_empty() {
        report.notes.push(format!(
            "{hard} of {} inputs drive dust, so a bus drives them through \
             repeaters",
            inputs.len()
        ));
    }
    report
}

/// Each repeater with air behind it, which nothing can power: an input
/// missing its lever and the block it hangs on.
fn unpowered_repeaters(blocks: &Blocks, report: &mut Report) {
    let unpowered: Vec<Pos> = blocks
        .matching(|state| schem::short(state) == "repeater")
        .filter(|&(at, state)| {
            Direction::facing(state).is_some_and(|facing| {
                let behind = blocks.get(schem::step(at, facing));
                matches!(schem::short(behind), "air" | "cave_air" | "void_air")
            })
        })
        .map(|(at, _)| at)
        .collect();
    for at in unpowered {
        problem(
            report,
            Rule::RepeaterWithoutInput,
            vec![at],
            "Repeater at {}: expected a lever behind it, found nothing",
            &[at],
        );
    }
}

/// Each of `found`, standing at the position `at` gives, by the block
/// under it, or a problem `rule` saying `what` stands at the file's bottom
/// with nothing under it, where the site can't read it.
fn held<T>(
    found: Vec<T>,
    at: impl Fn(&T) -> Pos,
    (rule, what): (Rule, impl Fn(&T) -> String),
    report: &mut Report,
) -> Vec<T> {
    let (held, bottom): (Vec<T>, Vec<T>) =
        found.into_iter().partition(|one| at(one)[1] > 0);
    for one in &bottom {
        problem(
            report,
            rule,
            vec![at(one)],
            &format!("{} at {{}}: nothing under it in the file", what(one)),
            &[at(one)],
        );
    }
    held
}

/// The signal-strength inputs, comparators with air behind giving out into
/// the build, grouped into buses as [`repeater_outputs::strength_lines`]
/// groups them, each run of the blocks under them.
fn digits(blocks: &Blocks, report: &mut Report) -> Vec<Run> {
    let found = held(
        repeater_outputs::strength_inputs(blocks),
        |input| input.at,
        (
            Rule::InputAtBottom,
            |_: &repeater_outputs::StrengthInput| "Input comparator".to_owned(),
        ),
        report,
    );
    under(repeater_outputs::strength_lines(&found))
}

/// The outputs, repeaters and comparators powering nothing, grouped into
/// buses as [`repeater_outputs::lines`] groups them, each run of the blocks
/// under them.
fn outputs(blocks: &Blocks, report: &mut Report) -> Vec<Run> {
    let found = repeater_outputs::find(blocks);
    if found.is_empty() {
        problem(report, Rule::NoOutputs, Vec::new(), NO_OUTPUTS, &[]);
    }
    let found = held(
        found,
        |output| output.at,
        (Rule::OutputAtBottom, |output: &repeater_outputs::Output| {
            format!("Output {}", output.kind())
        }),
        report,
    );
    under(repeater_outputs::lines(&found))
}

/// `runs` of components, each of the blocks under them.
fn under(runs: Vec<Run>) -> Vec<Run> {
    runs.into_iter()
        .map(|run| Run {
            bits: run
                .bits
                .iter()
                .map(|&at| schem::step(at, Direction::Down))
                .collect(),
            step: run.step,
        })
        .collect()
}

impl Report {
    /// The inputs and outputs found, in short, as the upload page shows
    /// them: each run by its length, a lone line as 1, such as `Inputs:
    /// switches 8, 8, 1; comparators 8, 8. Outputs: 8, 1.`
    pub fn summary(&self) -> String {
        let lengths = |runs: &[Run]| {
            runs.iter()
                .map(|run| run.bits.len().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut inputs = Vec::new();
        if !self.inputs.is_empty() {
            inputs.push(format!("switches {}", lengths(&self.inputs)));
        }
        if !self.digits.is_empty() {
            inputs.push(format!("comparators {}", lengths(&self.digits)));
        }
        let inputs = if inputs.is_empty() {
            "none".to_owned()
        } else {
            inputs.join("; ")
        };
        let outputs = if self.outputs.is_empty() {
            "none".to_owned()
        } else {
            lengths(&self.outputs)
        };
        format!("Inputs: {inputs}. Outputs: {outputs}.")
    }

    /// Its faults but those only a data input's, which probing tells
    /// apart; see [`Rule::data_only`].
    pub fn faults(&self) -> impl Iterator<Item = &Problem> {
        self.errors
            .iter()
            .filter(|problem| !problem.rule.data_only())
    }

    /// Its problems that are faults only on a data input, each one's first
    /// block the input block.
    pub fn data_only(&self) -> impl Iterator<Item = &Problem> {
        self.errors
            .iter()
            .filter(|problem| problem.rule.data_only())
    }

    /// Each fault on a block of `data`, the data inputs probing found, of
    /// a rule only a data input breaks.
    pub fn data_faults(&self, data: &[Pos]) -> Vec<Problem> {
        self.data_only()
            .filter(|problem| {
                problem.at.first().is_some_and(|block| data.contains(block))
            })
            .map(|problem| Problem {
                message: format!("{}, on a data input", problem.message),
                ..problem.clone()
            })
            .collect()
    }
}

/// Records a problem that breaks `rule` at blocks `at`; each `{}` in
/// `sentence` stands for one of `places`, in order.
pub(crate) fn problem(
    report: &mut Report,
    rule: Rule,
    at: Vec<Pos>,
    sentence: &str,
    places: &[Pos],
) {
    report.errors.push(Problem::new(rule, at, sentence, places));
}

pub(crate) fn short(blocks: &Blocks, pos: Pos) -> &str {
    schem::short(blocks.get(pos))
}

fn words(name: &str) -> String {
    name.replace('_', " ")
}

/// A switch named `name` as a fault's subject: `Lever` or `Button`.
fn noun(name: &str) -> &'static str {
    if name.ends_with("_button") {
        "Button"
    } else {
        "Lever"
    }
}

/// Whether a component at `from` pointing its `facing` points into `to`:
/// a repeater's or comparator's `facing` is the side it reads from.
fn points_into(blocks: &Blocks, from: Pos, to: Pos) -> bool {
    Direction::facing(blocks.get(from))
        .is_some_and(|facing| schem::step(from, facing.opposite()) == to)
}

fn reads_from(blocks: &Blocks, from: Pos, block: Pos) -> bool {
    Direction::facing(blocks.get(from))
        .is_some_and(|facing| schem::step(from, facing) == block)
}

fn inputs(blocks: &Blocks, report: &mut Report) -> Vec<Input> {
    let switches = blocks.switches();
    let mut found = Vec::new();
    for switch in switches {
        if !placed(blocks, &switch, report) {
            continue;
        }
        if vertical(&switch) {
            // Read as an input only when it wires as one; otherwise its
            // place is what is wrong, not what it touches. It leaves no
            // spot for a repeater, which its fault says on a data input.
            let mut own = Report::default();
            lever_touches(blocks, &switch, &mut own);
            let hard = input_block(blocks, &switch, &mut own);
            let rule = if own.errors.is_empty() {
                Rule::DataSwitchOnTopOrBottom
            } else {
                Rule::SwitchOnTopOrBottom
            };
            on_top_or_bottom(blocks, &switch, rule, report);
            if own.errors.is_empty() {
                found.push(Input { switch, hard });
            }
            continue;
        }
        lever_touches(blocks, &switch, report);
        let hard = input_block(blocks, &switch, report);
        repeater_room(blocks, &switch, report);
        found.push(Input { switch, hard });
    }
    found
}

/// Whether the switch is on the top or bottom of its block.
fn vertical(switch: &Switch) -> bool {
    matches!(switch.side, Direction::Up | Direction::Down)
}

/// The switch on the top or bottom of its block, as `rule` has it: one
/// that wires as an input is an input all the same, read as the game
/// powers its block, but a fault on a data input, which a bus drives
/// through a repeater in the lever's spot; see [`Rule::data_only`].
fn on_top_or_bottom(
    blocks: &Blocks,
    switch: &Switch,
    rule: Rule,
    report: &mut Report,
) {
    let (lever, block) = (switch.pos, switch.block);
    let where_ = if switch.side == Direction::Up {
        "top"
    } else {
        "bottom"
    };
    problem(
        report,
        rule,
        vec![block, lever],
        &format!(
            "{} at {{}}: on {where_} of block",
            noun(short(blocks, lever))
        ),
        &[lever],
    );
}

/// Whether the switch is placed as an input's: on a solid block.
fn placed(blocks: &Blocks, switch: &Switch, report: &mut Report) -> bool {
    let (lever, block) = (switch.pos, switch.block);
    let name = short(blocks, lever).to_owned();
    let block_name = short(blocks, block).to_owned();
    if !block::holds_input(&block_name) {
        problem(
            report,
            Rule::InputBlockNotSolid,
            vec![block],
            &format!(
                "{} at {{}}: on non-solid {}",
                noun(&name),
                words(&block_name)
            ),
            &[lever],
        );
        return false;
    }
    true
}

/// What the switch itself touches: it powers dust and components beside
/// it, not only its block. A repeater or comparator takes power from a
/// switch only at its back, so one with the switch at its side or front
/// is no fault.
fn lever_touches(blocks: &Blocks, switch: &Switch, report: &mut Report) {
    let (lever, block) = (switch.pos, switch.block);
    let name = short(blocks, lever).to_owned();
    for side in Direction::ALL {
        let next = schem::step(lever, side);
        if next == block {
            continue;
        }
        let touched = short(blocks, next);
        let powered = match touched {
            "redstone_wire" | "redstone_lamp" | "piston" | "sticky_piston" => {
                true
            }
            "repeater" | "comparator" => reads_from(blocks, next, lever),
            _ => false,
        };
        if powered {
            problem(
                report,
                Rule::SwitchTouchesRedstone,
                vec![lever, next],
                &format!(
                    "{} at {{}}: touches {} at {{}}",
                    noun(&name),
                    words(touched)
                ),
                &[lever, next],
            );
        }
    }
}

/// What the input block drives and what else touches it; whether it
/// drives dust, so needs strong power.
fn input_block(blocks: &Blocks, switch: &Switch, report: &mut Report) -> bool {
    let (lever, block) = (switch.pos, switch.block);
    let mut dust = 0;
    let mut drives = 0;
    for side in Direction::ALL {
        let next = schem::step(block, side);
        if next == lever {
            continue;
        }
        let state = blocks.get(next);
        let next_name = schem::short(state);
        let wrong = |what: &str| (vec![block, next], what.to_owned());
        let fault = match next_name {
            // Dust on any side, on top and below too, takes its power, a
            // lever's or a bus's repeater's alike.
            "redstone_wire" => {
                dust += 1;
                drives += 1;
                None
            }
            "redstone_torch" | "redstone_wall_torch" => {
                if schem::torch_block(next, state) == Some(block) {
                    drives += 1;
                    None
                } else if side == Direction::Down {
                    Some(wrong("torch below powers it"))
                } else {
                    None
                }
            }
            // A repeater or comparator reading it takes its bit, at full
            // strength whether a lever or a bus's repeater powers it.
            "repeater" | "comparator" if reads_from(blocks, next, block) => {
                drives += 1;
                None
            }
            "repeater" | "comparator" if points_into(blocks, next, block) => {
                Some(wrong(&format!("{next_name} points into it")))
            }
            // A target takes no power from the block it touches, on any
            // side.
            "repeater" | "comparator" | "lever" | "air" | "target" => None,
            "redstone_block" if side == Direction::Up => None,
            _ if next_name.ends_with("_button")
                || next_name.ends_with("sign")
                || !block::is_component(next_name)
                || schem::slots(state).is_some() =>
            {
                None
            }
            _ => Some(wrong(&format!("touches {}", words(next_name)))),
        };
        if let Some((at, what)) = fault {
            problem(
                report,
                Rule::InputBlockWiring,
                at,
                &format!("Input at {{}}: {what}"),
                &[block],
            );
        }
    }
    if drives == 0 {
        problem(
            report,
            Rule::InputDrivesNothing,
            vec![block],
            "Input at {}: expected to drive the circuit, found it drives nothing",
            &[block],
        );
    }
    dust > 0
}

/// Whether the spot behind the switch, where a bus's driver would feed
/// the repeater put in its place, is free.
pub(crate) fn free_behind(blocks: &Blocks, switch: &Switch) -> bool {
    let behind = short(blocks, schem::step(switch.pos, switch.side));
    behind == "air" || behind.ends_with("sign")
}

/// Room for a repeater in the switch's place, standing on a block, so a
/// bus can drive the input; the spot behind it may be taken only on a
/// control line, see [`Rule::BlockBehindLever`].
fn repeater_room(blocks: &Blocks, switch: &Switch, report: &mut Report) {
    let lever = switch.pos;
    let name = short(blocks, lever).to_owned();
    let below = short(blocks, schem::step(lever, Direction::Down));
    let behind = schem::step(lever, switch.side);
    let behind_name = short(blocks, behind);
    if !(below == "air" || block::holds_input(below)) {
        problem(
            report,
            Rule::NoRoomForRepeater,
            vec![lever],
            &format!(
                "{} at {{}}: {} below blocks repeater",
                noun(&name),
                words(below)
            ),
            &[lever],
        );
    } else if !free_behind(blocks, switch) {
        problem(
            report,
            Rule::BlockBehindLever,
            vec![switch.block, lever, behind],
            &format!(
                "{} at {{}}: {} behind blocks repeater",
                noun(&name),
                words(behind_name)
            ),
            &[lever],
        );
    }
}

/// The positions grouped into runs: lines of evenly spaced bits, the
/// longest first, each bit sharing its `kind` (for an input, its lever's
/// side and whether it is a button) with the rest of its run; then, of
/// what is left, lines of at least [`SLOPED_BITS`] rising one block for
/// each two across, as a tall multiplier's B may climb, which the
/// conventions don't lay; what is left after that, lone lines.
pub fn runs<K: PartialEq + Copy>(bits: &[(Pos, K)]) -> Vec<Run> {
    let kind: BTreeMap<Pos, K> = bits.iter().copied().collect();
    let mut left: HashSet<Pos> = kind.keys().copied().collect();
    let mut found = walk(&kind, &mut left, &steps(), 2);
    found.extend(walk(&kind, &mut left, &sloped_steps(), SLOPED_BITS));
    let mut lone: Vec<Pos> = left.into_iter().collect();
    lone.sort_unstable();
    found.extend(lone.into_iter().map(|bit| Run {
        bits: vec![bit],
        step: [0, 0, 0],
    }));
    found
}

/// The fewest bits a line rising one block for each two across must have
/// to be read as a bus, so a few lone levers that happen to lie so stay
/// lone.
pub const SLOPED_BITS: usize = 4;

/// Whether `step` is one the conventions lay a bus's bits by: along one
/// axis, or rising one block for each block across; a lone line's, none,
/// is too.
pub fn conventional(step: Pos) -> bool {
    step == [0, 0, 0] || steps().contains(&step) || steps().contains(&neg(step))
}

/// The runs of at least `fewest` bits of those `left`, taking each step of
/// `steps`, the longest first, each taken out of `left` as it is found.
fn walk<K: PartialEq + Copy>(
    kind: &BTreeMap<Pos, K>,
    left: &mut HashSet<Pos>,
    steps: &[Pos],
    fewest: usize,
) -> Vec<Run> {
    let mut found = Vec::new();
    loop {
        let mut best: Option<Run> = None;
        let mut starts: Vec<Pos> = left.iter().copied().collect();
        starts.sort_unstable();
        for &start in &starts {
            for &step in steps {
                // Only from an end, so each line is walked once.
                if left.contains(&schem::add(start, neg(step)))
                    && kind[&schem::add(start, neg(step))] == kind[&start]
                {
                    continue;
                }
                let mut run = vec![start];
                let mut next = schem::add(start, step);
                while left.contains(&next) && kind[&next] == kind[&start] {
                    run.push(next);
                    next = schem::add(next, step);
                }
                if run.len() >= fewest
                    && best.as_ref().is_none_or(|b| run.len() > b.bits.len())
                {
                    best = Some(Run { bits: run, step });
                }
            }
        }
        let Some(run) = best else { break };
        for bit in &run.bits {
            left.remove(bit);
        }
        found.push(run);
    }
    found
}

fn neg(pos: Pos) -> Pos {
    [-pos[0], -pos[1], -pos[2]]
}

/// Every step a run may take, up to 8 blocks apart: along one axis, or
/// rising one block for each block across.
fn steps() -> Vec<Pos> {
    let mut steps = Vec::new();
    for s in 1..=8 {
        steps.extend([[s, 0, 0], [0, s, 0], [0, 0, s], [-s, 0, 0], [0, 0, -s]]);
        steps.extend([[s, s, 0], [-s, s, 0], [0, s, s], [0, s, -s]]);
    }
    steps
}

/// Every step rising one block for each two across, up to 4 blocks up.
fn sloped_steps() -> Vec<Pos> {
    let mut steps = Vec::new();
    for s in 1..=4 {
        steps.extend([[2 * s, s, 0], [-2 * s, s, 0]]);
        steps.extend([[0, s, 2 * s], [0, s, -2 * s]]);
    }
    steps
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn switch_and_output_need_separate_supports() {
        let states: HashMap<Pos, String> = [
            ([1, 0, 1], "stone"),
            ([1, 0, 2], "lever[face=wall,facing=south,powered=false]"),
            (
                [1, 1, 1],
                "repeater[delay=1,facing=west,locked=false,powered=false]",
            ),
            ([0, 1, 1], "stone"),
        ]
        .into_iter()
        .map(|(pos, state)| (pos, format!("minecraft:{state}")))
        .collect();
        let report = inspect(&Blocks::from_grid([3, 2, 3], &states));
        let problem = report
            .faults()
            .find(|p| p.rule == Rule::SharedInputOutput)
            .unwrap();
        assert_eq!(problem.at, [[1, 0, 1], [1, 0, 2]]);
        assert!(
            problem
                .rule
                .advice()
                .unwrap()
                .fix
                .contains("separate input block")
        );
    }

    /// The input-block faults the check finds in an input, its lever on
    /// the south and dust to the north, with `other` beside its block, on
    /// top or on its east.
    fn faults_with(other: &str, on_top: bool) -> Vec<String> {
        let states: HashMap<Pos, String> = [
            ([0, 1, 1], "white_concrete"),
            ([0, 1, 2], "lever[face=wall,facing=south,powered=false]"),
            ([0, 0, 0], "white_concrete"),
            (
                [0, 1, 0],
                "redstone_wire[east=none,north=side,power=0,south=side,west=none]",
            ),
            (if on_top { [0, 2, 1] } else { [1, 1, 1] }, other),
        ]
        .into_iter()
        .map(|(pos, state)| (pos, format!("minecraft:{state}")))
        .collect();
        inspect(&Blocks::from_grid([2, 3, 3], &states))
            .errors
            .into_iter()
            .filter(|problem| problem.rule == Rule::InputBlockWiring)
            .map(|problem| problem.message)
            .collect()
    }

    /// What the check finds of a repeater on a block giving out north into
    /// dust, with `behind` south of it.
    fn repeater_faults(behind: &str) -> Vec<Rule> {
        let states: HashMap<Pos, String> = [
            ([0, 0, 0], "white_concrete"),
            ([0, 0, 1], "white_concrete"),
            (
                [0, 1, 0],
                "redstone_wire[east=none,north=side,power=0,south=side,west=none]",
            ),
            ([0, 1, 1], "repeater[delay=1,facing=south,locked=false,powered=false]"),
            ([0, 1, 2], behind),
        ]
        .into_iter()
        .map(|(pos, state)| (pos, format!("minecraft:{state}")))
        .collect();
        inspect(&Blocks::from_grid([1, 2, 3], &states))
            .errors
            .into_iter()
            .map(|problem| problem.rule)
            .filter(|&rule| rule == Rule::RepeaterWithoutInput)
            .collect()
    }

    /// A repeater with air behind it can never turn on: an input missing
    /// its block and lever, as on the negator 6379e1df's version 2.
    #[test]
    fn a_repeater_nothing_can_power_is_a_fault() {
        assert_eq!(repeater_faults("air"), [Rule::RepeaterWithoutInput]);
        assert_eq!(repeater_faults("redstone_block"), []);
    }

    /// What the check finds of a lever on a block's south, a repeater
    /// east of the lever facing `facing`.
    fn lever_beside_repeater(facing: &str) -> Vec<Rule> {
        let repeater = format!(
            "repeater[delay=1,facing={facing},locked=false,powered=false]"
        );
        let states: HashMap<Pos, String> = [
            ([1, 0, 1], "stone".to_owned()),
            ([2, 0, 2], "stone".to_owned()),
            ([1, 1, 1], "stone".to_owned()),
            (
                [1, 1, 2],
                "lever[face=wall,facing=south,powered=false]".to_owned(),
            ),
            ([2, 1, 2], repeater),
        ]
        .into_iter()
        .map(|(pos, state)| (pos, format!("minecraft:{state}")))
        .collect();
        inspect(&Blocks::from_grid([3, 2, 3], &states))
            .errors
            .into_iter()
            .map(|problem| problem.rule)
            .filter(|&rule| rule == Rule::SwitchTouchesRedstone)
            .collect()
    }

    /// A lever powers a repeater only at its back: one beside the lever
    /// facing elsewhere, as on the negator 4962de32, is no fault.
    #[test]
    fn a_lever_touches_a_repeater_only_at_its_back() {
        assert_eq!(
            lever_beside_repeater("west"),
            [Rule::SwitchTouchesRedstone]
        );
        assert_eq!(lever_beside_repeater("north"), []);
        assert_eq!(lever_beside_repeater("east"), []);
    }

    #[test]
    fn a_plain_target_or_redstone_block_may_sit_on_an_input_block() {
        for block in ["stone", "target[power=0]", "redstone_block"] {
            assert_eq!(
                faults_with(block, true),
                Vec::<String>::new(),
                "{block}"
            );
        }
        // A target may touch it on any side.
        assert_eq!(faults_with("target[power=0]", false), Vec::<String>::new());
        assert_eq!(
            faults_with("redstone_block", false),
            ["Input at (0, 1, 1): touches redstone block"]
        );
    }

    /// A block behind a lever is a fault only on a data input, where a
    /// bus's driver would feed the repeater in the lever's place.
    #[test]
    fn only_a_data_input_needs_the_spot_behind_its_lever_free() {
        let states: HashMap<Pos, String> = [
            ([0, 1, 1], "white_concrete"),
            ([0, 1, 2], "lever[face=wall,facing=south,powered=false]"),
            ([0, 1, 3], "white_concrete"),
            ([0, 0, 0], "white_concrete"),
            (
                [0, 1, 0],
                "redstone_wire[east=none,north=side,power=0,south=side,west=none]",
            ),
        ]
        .into_iter()
        .map(|(pos, state)| (pos, format!("minecraft:{state}")))
        .collect();
        let report = inspect(&Blocks::from_grid([1, 2, 4], &states));
        let rules: Vec<Rule> = report.faults().map(|p| p.rule).collect();
        assert_eq!(rules, [Rule::NoOutputs]);
        assert_eq!(report.data_faults(&[]), []);
        let said: Vec<String> = report
            .data_faults(&[[0, 1, 1]])
            .into_iter()
            .map(|problem| problem.message)
            .collect();
        assert_eq!(
            said,
            [
                "Lever at (0, 1, 2): white concrete behind blocks repeater, \
                 on a data input"
            ]
        );
    }

    /// The outputs `inspect` finds of a block `under` with `on` on top, a
    /// repeater or dust, and `front` north of it.
    fn outputs_of(under: &str, on: &str, front: &str) -> Vec<Run> {
        let states: HashMap<Pos, String> =
            [([0, 0, 1], under), ([0, 1, 1], on), ([0, 1, 0], front)]
                .into_iter()
                .filter(|(_, state)| *state != "air")
                .map(|(pos, state)| (pos, format!("minecraft:{state}")))
                .collect();
        inspect(&Blocks::from_grid([1, 2, 2], &states)).outputs
    }

    const REPEATER: &str =
        "repeater[delay=1,facing=south,locked=false,powered=false]";

    /// A repeater facing air is an output whatever block holds it up, read
    /// by that block; one powering a block in front of it carries the
    /// circuit on and isn't one.
    #[test]
    fn a_repeater_facing_air_on_any_block_is_an_output() {
        for under in ["yellow_concrete", "white_concrete", "stone"] {
            let found = outputs_of(under, REPEATER, "air");
            assert_eq!(found.len(), 1, "{under}");
            assert_eq!(found[0].bits, [[0, 0, 1]]);
        }
        assert!(
            outputs_of("yellow_concrete", REPEATER, "black_wool").is_empty()
        );
    }

    /// Dust on a lone yellow block, the old rule's output, is no output:
    /// colour plays no part.
    #[test]
    fn dust_on_a_coloured_block_is_no_output() {
        let dust =
            "redstone_wire[east=none,north=side,power=0,south=side,west=none]";
        assert!(outputs_of("yellow_concrete", dust, "air").is_empty());
    }

    /// A comparator with air behind giving out into dust is a
    /// signal-strength input, read by the block under it; its colour plays
    /// no part, and with no lever it is input enough.
    #[test]
    fn a_comparator_with_air_behind_is_a_digit_input() {
        let states: HashMap<Pos, String> = [
            ([0, 0, 2], "white_concrete"),
            (
                [0, 1, 2],
                "comparator[facing=south,mode=compare,powered=false]",
            ),
            ([0, 0, 1], "stone"),
            (
                [0, 1, 1],
                "redstone_wire[east=none,north=side,power=0,south=side,west=none]",
            ),
            ([0, 0, 0], "stone"),
            ([0, 1, 0], REPEATER),
        ]
        .into_iter()
        .map(|(pos, state)| (pos, format!("minecraft:{state}")))
        .collect();
        let report = inspect(&Blocks::from_grid([1, 2, 4], &states));
        assert_eq!(report.digits.len(), 1);
        assert_eq!(report.digits[0].bits, [[0, 0, 2]]);
        assert!(report.inputs.is_empty());
        assert!(!report.errors.iter().any(|p| p.rule == Rule::NoInputs));
    }

    /// The owner's 8-digit hex adder, ported: its 16 digit inputs are
    /// comparators with air behind, read as two buses of digits and no
    /// outputs, and its sum and carry out are read by their repeaters and
    /// comparators alone.
    #[test]
    fn a_hex_adders_digit_inputs_are_no_outputs() {
        let data = std::fs::read("tests/fixtures/hex-cca-8.schem").unwrap();
        let blocks = Blocks::read(&data).unwrap();
        let report = inspect(&blocks);
        let lengths = |runs: &[Run]| -> Vec<usize> {
            runs.iter().map(|run| run.bits.len()).collect()
        };
        assert_eq!(lengths(&report.digits), [8, 8]);
        assert_eq!(lengths(&report.outputs), [8, 1]);
    }

    /// The owner's parity circuit as uploaded, its dust climbing light gray
    /// glass, with its output on a repeater: the glass under its dust is no
    /// output.
    #[test]
    fn a_parity_circuit_on_a_glass_staircase_has_its_repeater_as_output() {
        let raw = std::fs::read("tests/fixtures/parity-8.schem").unwrap();
        let blocks = Blocks::read(&raw).unwrap();
        assert_eq!(inspect(&blocks).outputs.len(), 1);
    }

    /// A tall multiplier's B, its levers climbing one block for each two
    /// across, is read as one bus, from either end, though no convention
    /// lays one so; three such levers stay lone lines.
    #[test]
    fn levers_rising_one_for_each_two_across_are_a_bus() {
        let climbing = |n: i32| -> Vec<(Pos, ())> {
            (0..n).map(|k| ([1, 23 + k, 48 - 2 * k], ())).collect()
        };
        let found = runs(&climbing(24));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].bits.len(), 24);
        assert!(!conventional(found[0].step));
        assert_eq!(runs(&climbing(3)).len(), 3);
        // A conventional line beside it is read first, as before.
        let mut both = climbing(8);
        both.extend((0..8).map(|k| ([8, 22 + 2 * k, 50], ())));
        let found = runs(&both);
        assert_eq!(found.len(), 2);
        assert!(conventional(found[0].step) || conventional(found[1].step));
    }
}
