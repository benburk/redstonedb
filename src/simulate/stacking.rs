//! Whether copies of a build stack into a wider one of its kind, as
//! stacking would join them. Copies go west or up, never north, east, or
//! down, and only where they touch or overlap: copies with air between
//! them are separate builds side by side, but for a build 1 block wide
//! the way it stacks, which counts as 2 wide; see `stack::touches`.
//!
//! Copies that add bits are tried only at the pitch classes, `PITCHES`:
//! copies 1, 2, or 4 blocks a bit apart, along the way the build's bits
//! run, west for a horizontal build and up for a vertical one, and both
//! ways for a 1-bit build, whose one bit runs neither. The tightest pitch
//! whose copies work is the build's class, and it counts in each looser
//! class too, so no looser one is tried.
//!
//! How copies must work depends on the category's group, as its
//! `category::Copies` says:
//!
//! - Where data crosses bits, as an adder's carry does, copies must chain
//!   into one wider build: a stack is a wider adder, incrementer, or carry
//!   out, tested as one, the cheapest checks first, as `stacked` runs an
//!   adder's.
//! - Where each copy is a cell of its own, as a gate's or a monostable's,
//!   each copy must still compute or pulse alone, its neighbours not
//!   interfering, which a stack's full test of the wider gate or
//!   monostable shows, each bit's case alone and all together.
//! - Where copies share lines, as an inverter's control or a register's or
//!   buffer's, they must work together on them, and the most copies that
//!   do is kept, as a shared line that runs too far fails.
//!
//! Where no pitch class works a way, an adder's copies, a subtractor's,
//! or a hex adder's, the builds the adder test tests, are tried end to end
//! too, at each step that is a whole pitch from the narrowest the box
//! rule's box cuts its core to, as `interface::measured` finds it, its
//! layers past that repeating the copy before's, to its whole width, where
//! the outputs and inputs sticking out of one copy meet the next's: an
//! adder whose copies work only 5 apart is 5-wide stackable, a class of
//! its own, which counts in no other. No other kind's copies are tried
//! but at the classes, as a stack of them at another pitch is of no use.
//!
//! Cells narrower than a step, copies of a gate or a monostable with air
//! between them, cannot meet, so each works alone, and they are taken to
//! stack untested, `stack::apart`: a 3-wide gate is 4-wide stackable, and
//! a 1-wide one 2-wide. Copies that touch are tested. A build 1 block
//! wide the way its copies go counts as 2 wide, so the copies 2 apart of
//! one that chains or shares lines are tried too, though they must reach
//! across the air to work; no other copies with air between are.
//!
//! A stack tested is long enough that one copy sits between two others
//! and that it is longer than dust carries a signal, 15 blocks, plus a
//! copy, so a path through copies without a repeater or torch to renew it
//! fails; copies sharing lines are added until one more fails. Copies that
//! work then are taken to stack any number of times.
//!
//! Each step is tried with each box its copies may repeat, the box rule's
//! first, then boxes leaving more to the first copy; see `stack::find_box`.
//! The first box whose copies work goes with the step.

use serde::{Deserialize, Serialize};

use super::MAX_STACKED;
use crate::{
    interface::{self, Interface, Orientation},
    schem::{Blocks, lines::Role},
    stack::{self, Copies, Faces, PITCHES, StackDirection},
};

/// How a category's copies stacked must work together: the group its
/// stacking test puts them in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    /// Data crosses its bits, as an adder's carry, a comparison's result,
    /// or an ALU's, a multiplier's, a shifter's, or a converter's whole
    /// value does, so copies must chain into one wider build.
    #[default]
    CrossesBits,
    /// Each bit is a cell of its own, as a gate's or a monostable's: each
    /// copy must still compute or pulse alone, its neighbours not
    /// interfering, and the stack be the wider build.
    Cells,
    /// Its cells share lines, as an inverter's control line, or a
    /// register's or buffer's control lines and data bus: copies must work
    /// together on them, and how many still do is kept, as a shared line
    /// reaches only so far.
    SharedLines,
}

/// How a category's copies stacked are tested: the group they must work
/// together in, what they do with the build's buses, and whether they are
/// tried end to end where no pitch class works, as the adder test's
/// builds' are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Copying {
    pub group: Group,
    pub copies: Copies,
    pub end_to_end: bool,
}

/// The farthest dust carries a signal, which a stack tested must reach
/// past.
pub(crate) const DUST_REACH: i64 = 15;

/// The most copies stacked of a build whose copies share lines; one whose
/// copies work with this many is taken to stack any number of times.
pub(crate) const MOST_COPIES: usize = 16;

/// What stacking copies of a build found.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Stacking {
    /// Copies every `step` chain into one build of `bits` bits, as an
    /// adder's carries do, whose every case came out right.
    Stacks {
        step: Step,
        copies: usize,
        bits: usize,
        cases: u64,
        /// The bits a place on its buses holds, as [`Stacker`] has it.
        #[serde(default = "one_bit", skip_serializing_if = "is_one_bit")]
        place: usize,
        /// Each step tried that failed, with why.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
    /// Copies of a register every `step`, words on its shared data bus,
    /// make a register file whose every cell stores and reads right:
    /// `copies` of them, `registers` cells in all, in `cases` cases.
    /// `most` is how many copies work when one more does not, as a shared
    /// bus that runs too far fails; `None` when every number tried worked.
    Registers {
        step: Step,
        copies: usize,
        registers: usize,
        cases: u64,
        most: Option<usize>,
    },
    /// Copies every `step` make a wider build of `bits` bits whose every
    /// case came out right: `copies` of them, in `cases` cases, each a
    /// cell of its own, as a gate's, or sharing lines, as an inverter's
    /// control or a register's. `most` is as for `Registers`, kept only
    /// for copies that share lines.
    Wider {
        step: Step,
        copies: usize,
        bits: usize,
        cases: u64,
        most: Option<usize>,
        /// The bits a place on its buses holds, as [`Stacker`] has it.
        #[serde(default = "one_bit", skip_serializing_if = "is_one_bit")]
        place: usize,
        /// The other way copies make a wider one, as a 1-bit gate's may
        /// both west and up.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        also: Vec<Apart>,
        /// For a register, how its copies stack as words on its shared
        /// data bus too, if they do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<Apart>,
        /// Each step tried that failed, with why.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
    /// They make no working build of its kind, as an adder whose carries do
    /// not chain or a register with no step that works, with the step
    /// tried last when there was one.
    Not {
        step: Option<Step>,
        reason: String,
        /// Each step tried that failed, with why, the last `step`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
}

/// A step copies were tried at that failed, and why, so a build's page
/// can say why its copies don't stack closer.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    pub step: Step,
    pub reason: String,
}

/// The bits a place holds where a report kept none: one, a bit.
fn one_bit() -> usize {
    1
}

/// Whether `place` holds one bit, as a report need not say.
#[allow(clippy::trivially_copy_pass_by_ref, reason = "as serde calls it")]
fn is_one_bit(place: &usize) -> bool {
    *place == 1
}

/// The places each of `copies` adds, of `bits` in all, `place` bits a
/// place.
fn per_copy(bits: usize, copies: usize, place: usize) -> usize {
    bits / copies.max(1) / place.max(1)
}

impl Stacking {
    /// Each step tried that failed, with why: closer than the steps that
    /// work, or every step, when none does.
    pub fn tried(&self) -> &[Tried] {
        match self {
            Stacking::Stacks { tried, .. }
            | Stacking::Wider { tried, .. }
            | Stacking::Not { tried, .. } => tried,
            Stacking::Registers { .. } => &[],
        }
    }

    /// The ways it stacks, as a build's stacking is kept: each with its
    /// step, its box, the most copies that work, and, for copies that add
    /// bits, their pitch class, in blocks a place; none when it does not
    /// stack.
    pub fn directions(&self) -> Vec<StackDirection> {
        match self {
            Stacking::Stacks {
                step,
                copies,
                bits,
                place,
                ..
            } => vec![StackDirection {
                pitch: step.pitch(per_copy(*bits, *copies, *place)),
                ..step.direction()
            }],
            Stacking::Registers { step, most, .. } => {
                vec![Apart::of(*step, *most).direction(None)]
            }
            Stacking::Wider {
                step,
                copies,
                bits,
                most,
                also,
                words,
                place,
                ..
            } => {
                let bits = Some(per_copy(*bits, *copies, *place));
                [Apart::of(*step, *most)]
                    .iter()
                    .chain(also)
                    .map(|apart| apart.direction(bits))
                    .chain(words.iter().map(|words| words.direction(None)))
                    .collect()
            }
            Stacking::Not { .. } => Vec::new(),
        }
    }
}

/// One way copies stack: every `step`, `copies` of them, in `cases` cases,
/// none for cells 1 wide taken to stack untested, as [`Stacker::at`] has
/// them. `most` is as for `Stacking::Registers`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Apart {
    pub step: Step,
    pub copies: usize,
    pub cases: u64,
    pub most: Option<usize>,
}

impl Apart {
    /// Copies every `step`, `most` of them at most, as a direction is
    /// kept.
    fn of(step: Step, most: Option<usize>) -> Self {
        Apart {
            step,
            copies: 0,
            cases: 0,
            most,
        }
    }

    /// The direction it stacks, with the most copies that work, and the
    /// pitch class of copies each adding `places`, or none for copies that
    /// add words.
    pub fn direction(self, places: Option<usize>) -> StackDirection {
        StackDirection {
            max_copies: self.most.and_then(|n| i64::try_from(n).ok()),
            pitch: places.and_then(|places| self.step.pitch(places)),
            ..self.step.direction()
        }
    }
}

/// How far each copy sits from the one before, and the box later copies
/// repeat.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub west: i64,
    pub up: i64,
    /// `None` for the box the box rule finds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<Faces>,
}

impl Step {
    pub fn direction(self) -> StackDirection {
        StackDirection {
            west: self.west,
            up: self.up,
            max_copies: None,
            faces: self.faces,
            pitch: None,
        }
    }

    /// A step `west` and `up` with the box rule's box.
    pub fn new(west: i64, up: i64) -> Self {
        Step {
            west,
            up,
            faces: None,
        }
    }

    /// Its pitch for copies each adding `places`: the blocks a place, a
    /// bit or a hex digit, a class, 1, 2, or 4, or, for an adder, its own
    /// width end to end; `None` for a step that is no whole number of
    /// blocks a place, as an adder's end to end may be, or goes both ways.
    pub fn pitch(self, places: usize) -> Option<i64> {
        let places = i64::try_from(places).ok()?;
        let length = self.west + self.up;
        (places > 0 && Way::of(self).is_some() && length % places == 0)
            .then_some(length / places)
    }

    /// The step with the box its copies of the build in `data` repeat,
    /// found by `works`, copies `along_bits` or across them, with their
    /// buses as `buses` says; see `stack::find_box`. The `Err` is why the
    /// box rule's box failed.
    pub fn find<T, E>(
        self,
        data: &[u8],
        along_bits: bool,
        buses: stack::Buses,
        mut works: impl FnMut(Step) -> Result<T, E>,
    ) -> Option<Result<(Step, T), E>> {
        let of = |direction: StackDirection| Step {
            faces: direction.faces,
            ..self
        };
        let found = stack::find_box(
            data,
            self.direction(),
            along_bits,
            buses,
            |direction| works(of(direction)),
        )
        .ok()?;
        Some(found.map(|(direction, t)| (of(direction), t)))
    }

    /// The layout copies stacked this way give, as the bits of an adder
    /// whose copies add up run the way it stacks; see
    /// `StackDirection::orientation`.
    pub fn orientation(self) -> Option<Orientation> {
        self.direction().orientation()
    }

    /// Such as `16 up` or `2 west and 2 up`.
    pub fn describe(self) -> String {
        [(self.west, "west"), (self.up, "up")]
            .into_iter()
            .filter(|&(n, _)| n > 0)
            .map(|(n, way)| format!("{n} {way}"))
            .collect::<Vec<_>>()
            .join(" and ")
    }
}

/// A way copies go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    West,
    Up,
}

impl Way {
    /// A step of `n` blocks this way.
    pub fn step(self, n: i64) -> Step {
        match self {
            Way::West => Step::new(n, 0),
            Way::Up => Step::new(0, n),
        }
    }

    /// The way the bits of a build run whose copies this way add bits.
    pub fn orientation(self) -> Orientation {
        match self {
            Way::West => Orientation::Horizontal,
            Way::Up => Orientation::Vertical,
        }
    }

    /// The other way.
    #[must_use]
    pub fn across(self) -> Way {
        match self {
            Way::West => Way::Up,
            Way::Up => Way::West,
        }
    }

    /// The way `step` goes; `None` for a step both ways or neither.
    pub fn of(step: Step) -> Option<Way> {
        match (step.west > 0, step.up > 0) {
            (true, false) => Some(Way::West),
            (false, true) => Some(Way::Up),
            _ => None,
        }
    }
}

/// The ways copies of a build `bits` bits wide add bits: both, west
/// first, for a 1-bit build, whose one bit runs neither way, and for a
/// wider one the way its bits run, as its widest operand in `interface`
/// runs, west for a horizontal build and up for a vertical one, and none
/// for a diagonal build.
pub fn bit_ways(interface: &Interface, bits: usize) -> Vec<Way> {
    if bits <= 1 {
        return vec![Way::West, Way::Up];
    }
    match interface::suggested(interface).1 {
        None => vec![Way::West, Way::Up],
        Some(Orientation::Horizontal) => vec![Way::West],
        Some(Orientation::Vertical) => vec![Way::Up],
        Some(Orientation::Diagonal) => Vec::new(),
    }
}

/// The cases copies stacked a step ran, every one right, or why not.
type Works<'a> = dyn Fn(Step, usize, stack::Buses) -> Result<u64, String> + 'a;

/// A build's copies stacked and tested as its category's group asks; see
/// the module's notes. [`Stacker::search`] tries each pitch class each
/// way, and [`Stacker::at`] one step.
pub struct Stacker<'a> {
    data: &'a [u8],
    /// What its category says of its copies: what they do with its buses
    /// and lines, and how they must work together.
    how: Copying,
    /// The bits each copy adds.
    bits: usize,
    /// The bits a place on its buses holds: four for a hex digit, else
    /// one. Pitches are blocks a place, so a hex adder's copies a digit
    /// every 2 blocks are 2 wide, as copies a bit every 2 blocks are.
    place: usize,
    /// The ways its copies may add bits.
    ways: Vec<Way>,
    /// The cases `copies` stacked `step`, their buses as given, ran, every
    /// one right, or why not.
    works: Box<Works<'a>>,
    /// Why no step works, when none does.
    not: String,
}

impl<'a> Stacker<'a> {
    /// Copies of the build in `data`, tested as `how` says, each adding
    /// `bits` bits, the ways `ways`, tested by `works`; `not` says why none
    /// stack.
    pub(crate) fn new(
        data: &'a [u8],
        how: Copying,
        (bits, ways): (usize, Vec<Way>),
        works: impl Fn(Step, usize, stack::Buses) -> Result<u64, String> + 'a,
        not: &str,
    ) -> Self {
        Stacker {
            data,
            how,
            bits,
            place: 1,
            ways,
            works: Box::new(works),
            not: not.to_owned(),
        }
    }

    /// It, each place on its buses holding `place` bits, as a hex digit
    /// holds four.
    pub(crate) fn placed(self, place: usize) -> Self {
        Stacker {
            place: place.max(1),
            ..self
        }
    }

    /// The places each copy adds: its bits, or its digits.
    fn places(&self) -> i64 {
        i64::try_from(self.bits / self.place).unwrap_or(i64::MAX)
    }

    /// The group its copies are in.
    fn group(&self) -> Group {
        self.how.group
    }

    /// Whether its copies share lines, so they are added until one more
    /// fails, rather than as many as reach past what dust carries.
    fn shared(&self) -> bool {
        self.group() == Group::SharedLines
    }

    /// What copies stacked `way` do with the build's buses and lines.
    fn buses(&self, way: Way) -> stack::Buses {
        stack::Buses::of(self.how.copies, way.orientation())
    }

    /// The bits each copy adds.
    pub fn bits(&self) -> usize {
        self.bits
    }

    /// How many copies to test stacked `step`, reaching past what dust
    /// carries; two for copies that share lines, which [`Stacker::search`]
    /// adds to. `None` when two would be wider than the simulator tests.
    fn copies(&self, step: Step) -> Option<usize> {
        if self.shared() {
            (2 * self.bits <= MAX_STACKED).then_some(2)
        } else {
            copies(step, self.bits)
        }
    }

    /// Whether `copies` stacked `step` work, the box rule's box first,
    /// then boxes leaving out more of the first copy: the step with the
    /// box that works and the cases run, or why not. Copies apart, as
    /// `stack::touches` has them, never stack, but cells apart, a block of
    /// air or more between each, are taken to work untested, no cases run,
    /// as nothing of one is beside the next; see [`Stacker::untested`].
    pub fn at(&self, step: Step, copies: usize) -> Result<(Step, u64), String> {
        if self.untested(step) {
            return Ok((step, 0));
        }
        let touching = stack::touches(self.data, step.direction())
            .map_err(|err| err.to_string())?;
        if !touching {
            return Err(format!(
                "Copies {} apart: air between them",
                step.describe()
            ));
        }
        let buses = self.buses(Way::of(step).unwrap_or(Way::West));
        step.find(self.data, true, buses, |step| {
            (self.works)(step, copies, buses)
        })
        .unwrap_or_else(|| Err("File can't be read".to_owned()))
    }

    /// Whether copies stacked `step` are cells apart, which cannot meet,
    /// so they are taken to stack untested.
    fn untested(&self, step: Step) -> bool {
        self.group() == Group::Cells
            && stack::apart(self.data, step.direction()).unwrap_or(false)
    }

    /// Whether its copies are tried end to end where no class works, as
    /// the adder test's builds' are.
    fn end_to_end(&self) -> bool {
        self.how.end_to_end
    }

    /// The steps, in blocks, copies are tried at `way`: each class's,
    /// then, for the adder test's builds, end to end, each step from the
    /// narrowest the box rule's box at any step cuts the build's core to
    /// that way, as `interface::measured` finds it, or the narrower its
    /// operands' and outputs' bits span, to its whole width, outputs and
    /// inputs sticking out of it meeting the next copy's, tried only once
    /// no class works. A step end to end need be no whole pitch, as an
    /// 8-bit adder 2 blocks a bit may stack 18 up, its copies overlapping
    /// by the layers under its least significant bit.
    pub(crate) fn steps(&self, way: Way) -> Vec<i64> {
        let places = self.places();
        let mut steps: Vec<i64> =
            PITCHES.iter().map(|pitch| pitch * places).collect();
        if !self.end_to_end() {
            return steps;
        }
        let Ok(blocks) = Blocks::read(self.data) else {
            return steps;
        };
        let (low, high) = interface::measured(&blocks);
        let axis = usize::from(way == Way::Up);
        let core = i64::from(high[axis] - low[axis] + 1);
        let whole = i64::from(blocks.size[axis]);
        // The core less what of it the box rule leaves to the first copy,
        // as its layers past the step repeat the copy before's.
        let narrowest = (1..=whole)
            .filter_map(|n| {
                stack::rule_box(&blocks, way.step(n).direction()).ok()
            })
            .map(|[least, most]| {
                i64::from(
                    most[axis].min(high[axis]) - least[axis].max(low[axis]) + 1,
                )
            })
            .fold(core, i64::min);
        // Copies closer than their bits span would put bits on bits.
        let bits = blocks.roles.as_ref().and_then(|roles| {
            let along = roles
                .0
                .iter()
                .filter(|(_, role)| {
                    matches!(role, Role::Operand(_) | Role::Output(_))
                })
                .map(|(pos, _)| i64::from(pos[axis]));
            let (least, most) = along.fold(None, |span, at| match span {
                None => Some((at, at)),
                Some((least, most)) => Some((at.min(least), at.max(most))),
            })?;
            Some(most - least + 1)
        });
        let narrowest = bits.map_or(narrowest, |bits| narrowest.min(bits));
        let narrowest = narrowest.max(1);
        for width in narrowest..=whole {
            if !steps.contains(&width) {
                steps.push(width);
            }
        }
        steps
    }

    /// Each way its copies add bits, at the tightest pitch class that
    /// works, or else end to end, with the most copies that do where they
    /// share lines, the tightest first and west on a tie; or the last step
    /// tried whose copies touch and why it failed, or, where none touch,
    /// why not.
    pub fn search(&self) -> Result<Vec<Apart>, (Option<Step>, String)> {
        self.search_all().0
    }

    /// As [`Stacker::search`], with each step tried that failed and why.
    #[allow(clippy::type_complexity, reason = "search's, with the steps tried")]
    pub fn search_all(
        &self,
    ) -> (Result<Vec<Apart>, (Option<Step>, String)>, Vec<Tried>) {
        let mut found: Vec<(i64, Apart)> = Vec::new();
        let mut last = (None, self.not.clone());
        let mut tried = Vec::new();
        let mut tested = false;
        for &way in &self.ways {
            for length in self.steps(way) {
                let step = way.step(length);
                let Some(copies) = self.copies(step) else {
                    continue;
                };
                let touching = self.untested(step)
                    || stack::touches(self.data, step.direction())
                        .unwrap_or(false);
                if tested && !touching {
                    continue;
                }
                tested |= touching;
                match self.at(step, copies) {
                    Ok((step, cases)) => {
                        let apart = Apart {
                            step,
                            copies,
                            cases,
                            most: None,
                        };
                        found.push((length, self.most(apart)));
                        break;
                    }
                    Err(reason) => {
                        tried.push(Tried {
                            step,
                            reason: reason.clone(),
                        });
                        last = (Some(step), reason);
                    }
                }
            }
        }
        found.sort_by_key(|&(length, _)| length);
        if found.is_empty() {
            return (Err(last), tried);
        }
        (
            Ok(found.into_iter().map(|(_, apart)| apart).collect()),
            tried,
        )
    }

    /// `apart` with as many copies as work, for copies that share lines,
    /// up to [`MOST_COPIES`] and as wide as the simulator tests; `most`
    /// the copies that work when one more does not.
    fn most(&self, mut apart: Apart) -> Apart {
        if !self.shared() {
            return apart;
        }
        let fitting = MAX_STACKED / self.bits.max(1);
        while apart.copies < MOST_COPIES.min(fitting) {
            let Ok((_, cases)) = self.at(apart.step, apart.copies + 1) else {
                apart.most = Some(apart.copies);
                break;
            };
            apart.copies += 1;
            apart.cases = cases;
        }
        apart
    }

    /// What stacking its copies finds: a chain of them, or a wider build,
    /// each way they work; or why none do.
    pub fn stacking(&self) -> Stacking {
        let (found, tried) = self.search_all();
        match found {
            Err((step, reason)) => Stacking::Not {
                step,
                reason,
                tried,
            },
            Ok(ways) if self.group() == Group::CrossesBits => {
                let first = ways[0];
                Stacking::Stacks {
                    step: first.step,
                    copies: first.copies,
                    bits: first.copies * self.bits,
                    cases: first.cases,
                    place: self.place,
                    tried,
                }
            }
            Ok(mut ways) => {
                let first = ways.remove(0);
                Stacking::Wider {
                    step: first.step,
                    copies: first.copies,
                    bits: first.copies * self.bits,
                    cases: first.cases,
                    most: first.most,
                    also: ways,
                    words: None,
                    place: self.place,
                    tried,
                }
            }
        }
    }
}

/// How many copies to test: three, so one sits between two others, and
/// enough that the stack reaches past what dust carries by a copy; but no
/// wider than the simulator tests, and `None` when two would be.
fn copies(step: Step, width: usize) -> Option<usize> {
    let length = u64::try_from(step.west + step.up).ok()?;
    let reach = u64::try_from(DUST_REACH + 1).ok()?;
    let reaching = usize::try_from(reach.div_ceil(length) + 1).ok()?;
    let fitting = MAX_STACKED / width;
    let copies = reaching.max(3).min(fitting);
    (copies >= 2).then_some(copies)
}

/// The cases a stack of `copies` of the build in `data`, stacked `step`
/// with its buses as `buses` says, ran under `works`, or why not.
pub(crate) fn run_stacked(
    data: &[u8],
    (step, copies): (Step, usize),
    buses: stack::Buses,
    works: impl FnOnce(&Blocks) -> Result<u64, String>,
) -> Result<u64, String> {
    let (stacked, _) = stack::stack(data, &[(step.direction(), copies)], buses)
        .map_err(|err| format!("Copies don't fit together: {err:#}"))?;
    let blocks = Blocks::read(&stacked).map_err(|err| err.to_string())?;
    works(&blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_lies_the_way_it_steps() {
        let step = Step::new;
        assert_eq!(step(0, 2).orientation(), Some(Orientation::Vertical));
        assert_eq!(step(5, 0).orientation(), Some(Orientation::Horizontal));
        assert_eq!(step(1, 1).orientation(), Some(Orientation::Diagonal));
    }

    #[test]
    fn enough_copies_reach_past_what_dust_carries() {
        let step = |west, up| Step::new(west, up);
        // A 1-bit slice 2 wide: 9 copies, 18 blocks.
        assert_eq!(copies(step(2, 0), 1), Some(9));
        // An 8-bit adder 16 high: three, one in the middle.
        assert_eq!(copies(step(0, 16), 8), Some(3));
        // A 16-bit one: three would be 48 bits, so two.
        assert_eq!(copies(step(0, 32), 16), Some(2));
        assert_eq!(copies(step(0, 64), 32), None);
    }

    #[test]
    fn a_step_is_classed_by_the_blocks_a_bit() {
        // A 1-bit XOR every 2 and an 8-bit adder every 16 up: pitch 2.
        assert_eq!(Step::new(2, 0).pitch(1), Some(2));
        assert_eq!(Step::new(0, 16).pitch(8), Some(2));
        assert_eq!(Step::new(0, 8).pitch(8), Some(1));
        // A 1-bit adder end to end every 7: pitch 7; an 8-bit one every
        // 12 up has no whole pitch.
        assert_eq!(Step::new(7, 0).pitch(1), Some(7));
        assert_eq!(Step::new(0, 12).pitch(8), None);
        assert_eq!(Step::new(1, 1).pitch(1), None);
    }
}
