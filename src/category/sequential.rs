//! Testing a counter, a shift register, or a T flip-flop: a value it holds,
//! shown on its widest output, that its control lines change as they pulse,
//! counting it up or down, shifting it toward its high or its low bit,
//! loading input A into it, clearing it, or toggling it.
//!
//! A counter has input A, as wide as its value, a
//! clock lever, whose every 2-tick pulse counts it up or down, and a write
//! enable lever. Loading A may also work without a clock pulse. Its clock may
//! read inverted, counting while its lever is off and resting while it is
//! on, as its test finds. A T flip-flop has one too: one bit,
//! toggled by each pulse of its one control line. A shift register's lines
//! are found by trying each, pulsed alone or with one of its other levers
//! held on, from a value no two operations agree on; one must shift.
//!
//! Each operation is then checked: a count through every value and round,
//! a load of every value of A, and a clear or a shift from many values.
//!
//! A pulse is a button's press, or a lever turned on and off, each run
//! until nothing changes, but for a counter's clock, which is on for
//! exactly [`PULSE`] ticks. Status lines, such as a shift out or a
//! counter's carry out, are left out.

use crate::simulate::{Rule, untested};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};

use crate::{
    category::{self, test::Runs},
    interface,
    schem::Blocks,
    simulate::{
        Run, Signal, Value, Wrong,
        bench::{mask, patterns},
        broken,
        circuit::{Circuit, MAX_TICKS},
        stacking::{self, Stacker, Step},
        timing::{BitTiming, InputTiming, OutputTiming, Start, Takes, Timing},
    },
};

/// Which kind of build a test takes it for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Counter,
    ShiftRegister,
    TFlipFlop,
}

impl Kind {
    /// The category it tests for.
    fn category(self) -> category::Kind {
        match self {
            Kind::Counter => category::Kind::Counter,
            Kind::ShiftRegister => category::Kind::ShiftRegister,
            Kind::TFlipFlop => category::Kind::TFlipFlop,
        }
    }
}

/// What a pulse does to the value held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Up,
    Down,
    Load,
    Clear,
    /// Every bit inverted, a T flip-flop's.
    Toggle,
    /// Toward the high bit, the low bit taking `in`.
    ShiftUp {
        fill: bool,
    },
    /// Toward the low bit, the high bit taking `in`.
    ShiftDown {
        fill: bool,
    },
}

impl Op {
    /// What it makes of `value`, `data` on A, `width` bits wide.
    fn apply(self, value: Value, data: Value, width: usize) -> Value {
        let all = mask(width);
        match self {
            Op::Up => value.wrapping_add(1) & all,
            Op::Down => value.wrapping_sub(1) & all,
            Op::Load => data & all,
            Op::Clear => 0,
            Op::Toggle => !value & all,
            Op::ShiftUp { fill } => (value << 1 | Value::from(fill)) & all,
            Op::ShiftDown { fill } => {
                (value >> 1 | Value::from(fill) << (width - 1)) & all
            }
        }
    }

    /// Such as `counts up`.
    fn words(self) -> &'static str {
        match self {
            Op::Up => "counts up",
            Op::Down => "counts down",
            Op::Load => "loads A",
            Op::Clear => "clears it",
            Op::Toggle => "inverts it",
            Op::ShiftUp { .. } => "shifts it up",
            Op::ShiftDown { .. } => "shifts it down",
        }
    }

    /// Whether it is checked over a run of pulses, as a count is.
    fn counts(self) -> bool {
        matches!(self, Op::Up | Op::Down | Op::Toggle)
    }

    fn shifts(self) -> bool {
        matches!(self, Op::ShiftUp { .. } | Op::ShiftDown { .. })
    }
}

/// The operation, if any, that took `value` to `got` with `data` on A:
/// one of `value` and `data` that no two operations agree on.
fn classify(value: Value, data: Value, got: Value, width: usize) -> Option<Op> {
    let ops = [
        Op::Up,
        Op::Down,
        Op::Clear,
        Op::Load,
        Op::ShiftUp { fill: false },
        Op::ShiftUp { fill: true },
        Op::ShiftDown { fill: false },
        Op::ShiftDown { fill: true },
    ];
    ops.into_iter()
        .find(|op| op.apply(value, data, width) == got)
}

/// A way to make an operation: pulsing control line `pulse`, with control
/// lever `held` on, if any; each by its place among the control lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Way {
    pulse: usize,
    held: Option<usize>,
}

/// The ticks a counter's clock is on for a pulse: every counter counts
/// once for each 2-tick pulse.
const PULSE: u32 = 2;

/// The longest gap a counter's pulses are tried at for its throughput.
const SLOWEST_PULSES: u32 = 40;

/// The ticks a counter's clock is held on to see whether it keeps counting.
const HELD: u32 = 60;

/// The counts a counter makes while its clock is held [`HELD`] ticks that
/// show it keeps counting, rather than counting once for the pulse.
const FREE_RUNNING: Value = 4;

/// A counter's clock: its place among the control lines, and whether it
/// reads inverted, pulsing while its lever is off and resting while on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Clock {
    line: usize,
    inverted: bool,
}

/// A build's lines, by their ports: input A, if it has one, its control
/// lines, each one bit, and the output showing the value it holds; and a
/// counter's clock, once its test finds it.
#[derive(Clone)]
struct Lines {
    data: Option<usize>,
    controls: Vec<usize>,
    state: usize,
    width: usize,
    names: Vec<String>,
    state_name: String,
    data_name: Option<(String, usize)>,
    clock: Option<Clock>,
}

/// The lines of the build in `blocks`, as its colours mark them.
fn lines(blocks: &Blocks, kind: Kind) -> Result<(interface::Interface, Lines)> {
    let mut interface = interface::read(blocks);
    // A counter's button is its clock and its lever its write enable, and
    // a T flip-flop's one control line its toggle.
    interface::name_lines(kind.category().lines(), &mut interface);
    let mut data = None;
    let mut controls = Vec::new();
    for (i, port) in interface.inputs.iter().enumerate() {
        if port.signal_strength {
            bail!(
                "Input {}: expected levers, found a signal-strength input",
                port.name
            );
        }
        if port.control() {
            if port.bits.len() != 1 {
                broken!(
                    "Control line {}: expected 1 bit, found {}",
                    port.name,
                    port.bits.len()
                );
            }
            controls.push(i);
        } else if data.replace(i).is_some() {
            broken!("Inputs: expected at most 1 bus, found more");
        }
    }
    let Some((state, port)) = interface
        .outputs
        .iter()
        .enumerate()
        .filter(|(_, port)| !port.status())
        .max_by_key(|(_, port)| port.bits.len())
    else {
        broken!("Output: expected 1, found none");
    };
    if controls.is_empty() {
        broken!("Control line: expected 1, found none");
    }
    let width = port.bits.len();
    if width > 32 {
        bail!("Width: expected at most 64 bits, found {width}");
    }
    let lines = Lines {
        data,
        names: controls
            .iter()
            .map(|&i| interface.inputs[i].name.clone())
            .collect(),
        state_name: port.name.clone(),
        data_name: data.map(|i| {
            (
                interface.inputs[i].name.clone(),
                interface.inputs[i].bits.len(),
            )
        }),
        controls,
        state,
        width,
        clock: None,
    };
    Ok((interface, lines))
}

/// The build in `blocks` running fresh, read through `interface` as
/// `lines`, its clock resting: a lever read inverted on.
fn machine<'a>(
    blocks: &Blocks,
    interface: &interface::Interface,
    lines: &'a Lines,
) -> Result<Machine<'a>> {
    let held: Vec<(usize, Value)> = lines
        .clock
        .filter(|clock| clock.inverted)
        .map(|clock| (lines.controls[clock.line], 1))
        .into_iter()
        .collect();
    let mut circuit = Circuit::resting(blocks, interface, &held)?;
    circuit.settle()?;
    Ok(Machine { circuit, lines })
}

/// The build running, with its lines.
struct Machine<'a> {
    circuit: Circuit,
    lines: &'a Lines,
}

impl Machine<'_> {
    /// The value held.
    fn read(&self) -> Value {
        self.circuit.get(self.lines.state)
    }

    /// Whether control line `line` is a button.
    fn button(&self, line: usize) -> bool {
        self.circuit.is_button(self.lines.controls[line], 0)
    }

    /// Whether control line `line` is a counter's clock.
    fn clock(&self, line: usize) -> bool {
        self.lines.clock.is_some_and(|clock| clock.line == line)
    }

    /// Turns control line `line` on or off, as it reads: a clock read
    /// inverted is on with its lever off.
    fn set(&mut self, line: usize, on: bool) {
        let inverted = self
            .lines
            .clock
            .is_some_and(|clock| clock.line == line && clock.inverted);
        let port = self.lines.controls[line];
        self.circuit.set(port, Value::from(on != inverted));
    }

    /// Makes `way` with `data` on A, running until nothing changes.
    fn apply(&mut self, way: Way, data: Value) -> Result<()> {
        if let Some(port) = self.lines.data {
            self.circuit.set(port, data);
            self.circuit.settle()?;
        }
        if let Some(held) = way.held {
            self.set(held, true);
            self.circuit.settle()?;
        }
        self.pulse(way.pulse)?;
        if let Some(held) = way.held {
            self.set(held, false);
            self.circuit.settle()?;
        }
        Ok(())
    }

    /// Brings the value held to `value`, as `setter` sets it: loading it,
    /// or counting to it.
    fn reach(&mut self, setter: Setter, value: Value) -> Result<()> {
        if setter.1 == Op::Load {
            return self.apply(setter.0, value);
        }
        for _ in 0..=mask(self.lines.width) {
            if self.read() == value {
                return Ok(());
            }
            self.apply(setter.0, 0)?;
        }
        bail!("Counter: expected to count to {value}, found it never does")
    }

    /// Pulses `way` with A as it is, watching the value held tick by tick
    /// until nothing changes: each bit's change ticks, from the pulse.
    fn watch(&mut self, way: Way) -> Result<Vec<Vec<i32>>> {
        if let Some(held) = way.held {
            self.set(held, true);
            self.circuit.settle()?;
        }
        let port = self.lines.controls[way.pulse];
        let button = self.button(way.pulse);
        let clock = self.clock(way.pulse);
        if button {
            self.circuit.press(port, 0);
        } else {
            self.set(way.pulse, true);
        }
        let ticks = self.transitions(clock.then_some(way.pulse))?;
        if !button && !clock {
            self.set(way.pulse, false);
            self.circuit.settle()?;
        }
        if let Some(held) = way.held {
            self.set(held, false);
            self.circuit.settle()?;
        }
        Ok(ticks)
    }

    /// Observe the output from a single edge. A clock pulse also has
    /// a fixed trailing edge, even if the circuit has settled already.
    fn transitions(&mut self, pulse: Option<usize>) -> Result<Vec<Vec<i32>>> {
        let width = self.lines.width;
        let mut ticks: Vec<Vec<i32>> = vec![Vec::new(); width];
        let mut last = self.read();
        let mut tick = 0;
        // A clock is let off after its pulse, whatever is changing.
        while pulse.is_some() && tick < PULSE.cast_signed()
            || self.circuit.pending()
        {
            self.circuit.tick();
            tick += 1;
            if let Some(line) = pulse
                && tick == PULSE.cast_signed()
            {
                self.set(line, false);
            }
            if tick > MAX_TICKS.cast_signed() {
                untested!(
                    Rule::StillChanging;
                    "Circuit: expected to settle after a pulse, still changing after {MAX_TICKS} ticks"
                );
            }
            let now = self.read();
            for (bit, changes) in ticks.iter_mut().enumerate() {
                if (now ^ last) >> bit & 1 == 1 {
                    changes.push(tick);
                }
            }
            last = now;
        }
        Ok(ticks)
    }

    /// Pulses control line `line`: presses its button, turns its lever on
    /// and off, or turns a clock on for [`PULSE`] ticks.
    fn pulse(&mut self, line: usize) -> Result<()> {
        let port = self.lines.controls[line];
        if self.button(line) {
            self.circuit.press(port, 0);
        } else if self.clock(line) {
            self.set(line, true);
            for _ in 0..PULSE {
                self.circuit.tick();
            }
            self.set(line, false);
        } else {
            self.set(line, true);
            self.circuit.settle()?;
            self.set(line, false);
        }
        self.circuit.settle()?;
        Ok(())
    }

    /// The ticks from one count to the next while clock line `clock` is held
    /// on, for a counter that keeps counting so by `op`: held [`HELD`]
    /// ticks, it counts [`FREE_RUNNING`] times or more. `None` for one that
    /// counts once a pulse, or too narrow to tell, its count wrapping.
    fn free_running(&mut self, clock: usize, op: Op) -> Result<Option<i32>> {
        let width = self.lines.width;
        if mask(width) < Value::from(HELD) {
            return Ok(None);
        }
        let before = self.read();
        self.set(clock, true);
        for _ in 0..HELD {
            self.circuit.tick();
        }
        self.set(clock, false);
        self.circuit.settle()?;
        let after = self.read();
        let counts = match op {
            Op::Up => after.wrapping_sub(before) & mask(width),
            Op::Down => before.wrapping_sub(after) & mask(width),
            _ => 0,
        };
        if counts < FREE_RUNNING {
            return Ok(None);
        }
        // The ticks a count, to the nearest.
        let every = (Value::from(HELD) + counts / 2) / counts;
        Ok(i32::try_from(every).ok())
    }

    /// Stream one operation per cycle without waiting for the previous
    /// result. The same sampling delay must read every result, even when
    /// several operations are in flight or a later load hides a bad count.
    fn streams(
        &mut self,
        drive: Drive,
        cases: &[(Op, Value)],
        delay: u32,
    ) -> bool {
        let data = self.lines.data.expect("counter input");
        let period = drive.period;
        let mut expected = self.read();
        let mut samples = Vec::new();
        let mut offsets: Vec<_> = (1..=delay + period).collect();
        let drain = delay.div_ceil(period) as usize;
        for cycle in 0..cases.len() + drain {
            if let Some(&(op, value)) = cases.get(cycle) {
                let load = op == Op::Load;
                self.set(drive.enable, load);
                for tick in 0..period {
                    if tick == drive.data_at {
                        self.circuit.set(data, value);
                    }
                    if tick == drive.clock_at {
                        self.set(drive.clock, !load || drive.clock_loads);
                    }
                    if tick == drive.clock_at + PULSE {
                        self.set(drive.clock, false);
                    }
                    if tick == drive.release {
                        self.set(drive.enable, false);
                    }
                    self.circuit.tick();
                    samples.push(self.read());
                }
                if drive.clock_at + PULSE == period {
                    self.set(drive.clock, false);
                }
            } else {
                self.set(drive.enable, false);
                for _ in 0..period {
                    self.circuit.tick();
                    samples.push(self.read());
                }
            }
            if let Some(index) = cycle.checked_sub(drain) {
                let (action, input) = cases[index];
                expected = action.apply(expected, input, self.lines.width);
                let base = index * period as usize;
                offsets.retain(|&d| samples[base + d as usize - 1] == expected);
                if offsets.is_empty() {
                    return false;
                }
            }
        }
        self.set(drive.enable, false);
        self.circuit.settle().is_ok() && self.read() == expected
    }
}

/// One fixed input schedule for the entire stream, in ticks from each
/// cycle's start. Adjacent loads can keep write enable asserted.
#[derive(Clone, Copy)]
struct Drive {
    clock: usize,
    enable: usize,
    period: u32,
    clock_at: u32,
    data_at: u32,
    release: u32,
    clock_loads: bool,
}

fn stream_cases(count: Op, width: usize) -> Vec<(Op, Value)> {
    let loads = counter_loads(width);
    let mut cases = Vec::new();
    // Try switching modes early so unsuitable schedules fail quickly.
    for (i, &value) in loads.iter().enumerate() {
        cases.push((Op::Load, value));
        cases.push((count, 0));
        if i % 2 == 1 {
            cases.push((count, 0));
            cases.push((Op::Load, value ^ mask(width)));
        }
    }
    cases.extend(loads.into_iter().map(|v| (Op::Load, v)));
    cases.extend((0..(mask(width) + 2).min(MOST_COUNTS)).map(|_| (count, 0)));
    cases
}

/// What a build was found to do, and the cases that checked it.
struct Found {
    ways: Vec<(Way, Op)>,
    cases: u64,
    wrong: u64,
    examples: Vec<Wrong>,
}

/// The most wrong cases a run keeps to show.
const EXAMPLES: usize = 10;

/// The most pulses a count is checked over.
const MOST_COUNTS: Value = 300;

/// The pulses a toggle is checked over: enough that one toggling only on
/// some pulses, or every other, shows it.
const TOGGLES: Value = 16;

/// A value of `width` bits no two operations agree on from, with `salt`
/// for a second such value: neither all off nor all on, its bits mixed.
fn telling(width: usize, salt: Value) -> Value {
    let all = mask(width);
    let value = Value::from(
        0xB2D4_96A5_C3E1_7F0B_u64
            .rotate_left(u32::try_from(salt * 7).unwrap_or(0)),
    ) & all;
    if width < 3 || value == 0 || value == all {
        // Narrow builds have few values; any not 0 does.
        return (1 + salt) & all;
    }
    value
}

/// Every way to make an operation: each control line pulsed alone, then
/// with each other lever held on.
fn ways(machine: &Machine) -> Vec<Way> {
    let n = machine.lines.controls.len();
    let mut ways: Vec<Way> =
        (0..n).map(|pulse| Way { pulse, held: None }).collect();
    for pulse in 0..n {
        for held in (0..n).filter(|&held| held != pulse) {
            if !machine.button(held) {
                ways.push(Way {
                    pulse,
                    held: Some(held),
                });
            }
        }
    }
    ways
}

/// Runs the counter or shift register in `blocks` through its cases.
pub fn check(blocks: &Blocks, kind: Kind) -> Result<Run> {
    let (interface, lines) = lines(blocks, kind)?;
    let (lines, found) = found(blocks, &interface, lines, kind)?;
    Ok(run(&lines, found))
}

/// The ways `lines`' build in `blocks` makes each operation, and its
/// cases, with its lines as the test found them: a counter's clock and
/// write enable told apart.
fn found(
    blocks: &Blocks,
    interface: &interface::Interface,
    lines: Lines,
    kind: Kind,
) -> Result<(Lines, Found)> {
    if kind == Kind::Counter {
        return counter(blocks, interface, &lines);
    }
    let found = find(&|| machine(blocks, interface, &lines), &lines, kind)?;
    Ok((lines, found))
}

/// The ways `lines`' build makes each operation, and its cases, for a
/// shift register or a T flip-flop.
fn find<'a>(
    fresh: &dyn Fn() -> Result<Machine<'a>>,
    lines: &Lines,
    kind: Kind,
) -> Result<Found> {
    if kind == Kind::TFlipFlop {
        return toggle(fresh, lines);
    }
    let all_ways = ways(&fresh()?);
    let setter = setter(fresh, &all_ways, lines.width, kind)?;
    let found = operations(fresh, &all_ways, setter, lines.width)?;
    if !found.iter().any(|&(_, op)| op.shifts()) {
        broken!("Control lines: expected one to shift the value, found none");
    }
    let mut tally = Tally::default();
    for &(way, op) in &found {
        tally.check(fresh, lines, setter, way, op)?;
    }
    Ok(Found {
        ways: found,
        cases: tally.cases,
        wrong: tally.wrong,
        examples: tally.examples,
    })
}

/// How the counter in `blocks`, of `lines`, makes its operations, and its
/// cases, with its clock and write enable named: its two levers each tried
/// as its clock, read as it is and inverted, until a 2-tick pulse of one
/// counts up or down and, held on through a pulse, the other loads A.
fn counter(
    blocks: &Blocks,
    interface: &interface::Interface,
    lines: &Lines,
) -> Result<(Lines, Found)> {
    let (2, Some(width)) = (
        lines.controls.len(),
        lines.data_name.as_ref().map(|&(_, b)| b),
    ) else {
        broken!(
            "Inputs: expected A, a clock, and a write enable, found {}",
            lines
                .data_name
                .iter()
                .map(|(name, _)| name)
                .chain(&lines.names)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        );
    };
    if width != lines.width {
        broken!("A: expected {} bits, found {width}", lines.width);
    }
    if lines.controls.iter().any(|&port| {
        interface.inputs[port]
            .bits
            .iter()
            .any(|bit| button(blocks, bit))
    }) {
        broken!("Clock and write enable: expected levers, found a button");
    }
    let mut why = None;
    for line in 0..2 {
        for inverted in [false, true] {
            let names = (0..2)
                .map(|i| if i == line { "clock" } else { "write enable" })
                .map(str::to_owned)
                .collect();
            let tried = Lines {
                clock: Some(Clock { line, inverted }),
                names,
                ..lines.clone()
            };
            match counts(&|| machine(blocks, interface, &tried), &tried) {
                Ok(found) => return Ok((tried, found)),
                Err(err) => {
                    why.get_or_insert(err);
                }
            }
        }
    }
    Err(why.unwrap_or_else(|| {
        anyhow::anyhow!("Counter: expected to count, found it never does")
    }))
}

/// Whether input bit `bit` of `blocks` is pressed by a button.
fn button(blocks: &Blocks, bit: &interface::Bit) -> bool {
    bit.entry.is_some_and(|side| {
        crate::schem::id(blocks.get(crate::schem::step(bit.pos, side)))
            .ends_with("_button")
    })
}

/// How a counter, of `lines`, its clock and write enable named, makes its
/// operations, and its cases: its clock, pulsed, counts up or down, and
/// pulsed with its write enable on loads A.
fn counts<'a>(
    fresh: &dyn Fn() -> Result<Machine<'a>>,
    lines: &Lines,
) -> Result<Found> {
    let at = |name: &str| lines.names.iter().position(|line| line == name);
    let (Some(clock), Some(enable)) = (at("clock"), at("write enable")) else {
        broken!("Clock and write enable: expected both, found one or none");
    };
    let load = Way {
        pulse: clock,
        held: Some(enable),
    };
    let clock = Way {
        pulse: clock,
        held: None,
    };
    let first = telling(lines.width, 0);
    let mut machine = fresh()?;
    machine.apply(load, first)?;
    if machine.read() != first {
        broken!(
            "Clock: expected a pulse with write enable on to load A, found no load"
        );
    }
    machine.apply(clock, 0)?;
    let got = machine.read();
    let Some(count @ (Op::Up | Op::Down)) =
        classify(first, 0, got, lines.width).filter(|_| got != first)
    else {
        broken!("Clock: expected a pulse to count, found {first} → {got}");
    };
    let setter = (load, Op::Load);
    let mut ways = vec![(clock, count), (load, Op::Load)];
    let mut tally = Tally::default();
    for &(way, op) in &ways {
        tally.check(fresh, lines, setter, way, op)?;
    }
    // Choose one rule for the whole build. A partial or data-dependent
    // load must not be excused by picking a different rule for each case.
    let mut machine = fresh()?;
    let mut asynchronous = None;
    for data in counter_loads(lines.width) {
        let before = machine.read();
        machine
            .circuit
            .set(lines.data.expect("counter input"), data);
        machine.circuit.settle()?;
        let held = machine.read();
        machine.pulse(enable)?;
        let got = machine.read();
        tally.write_enable(&mut asynchronous, before, data, held, got);
    }
    if asynchronous == Some(true) {
        ways.push((
            Way {
                pulse: enable,
                held: None,
            },
            Op::Load,
        ));
    }
    Ok(Found {
        ways,
        cases: tally.cases,
        wrong: tally.wrong,
        examples: tally.examples,
    })
}

/// Fastest tested interval supporting counts, loads and transitions
/// between them, with one input schedule and one output sampling phase.
pub fn throughput(
    blocks: &Blocks,
    kind: Kind,
    timing: &Timing,
) -> Result<Option<i32>> {
    if kind != Kind::Counter {
        return Ok(None);
    }
    let (interface, lines) = lines(blocks, kind)?;
    let (lines, found) = counter(blocks, &interface, &lines)?;
    let Some(&(way, op)) = found.ways.iter().find(|&&(_, op)| op.counts())
    else {
        return Ok(None);
    };
    let Some(enable) = found.ways.iter().find_map(|(w, _)| w.held) else {
        return Ok(None);
    };
    let asynchronous = found
        .ways
        .iter()
        .any(|(way, action)| *action == Op::Load && way.held.is_none());
    let modes: &[bool] = if asynchronous {
        &[true, false]
    } else {
        &[true]
    };
    let cases = stream_cases(op, lines.width);
    let delay = timing
        .outputs
        .iter()
        .map(|o| o.latency + o.carried)
        .max()
        .unwrap_or_default()
        .max(0)
        .cast_unsigned();
    for period in PULSE + 1..=SLOWEST_PULSES {
        // Try aligned inputs, then offset data or the clock. Bound the
        // search even for a build that cannot sustain a regular stream.
        let offsets = (0..=(period - PULSE).min(3)).flat_map(|clock_at| {
            (0..period.min(4)).map(move |data_at| (clock_at, data_at))
        });
        for (clock_at, data_at) in offsets {
            // A load triggered on release needs time with enable off.
            // Try short pulses too, including enable alone when verified.
            let releases = (PULSE..=period.min(delay + PULSE)).chain(
                std::iter::once(period).filter(|_| period > delay + PULSE),
            );
            for release in releases {
                for &clock_loads in modes {
                    let drive = Drive {
                        clock: way.pulse,
                        enable,
                        period,
                        clock_at,
                        data_at,
                        release,
                        clock_loads,
                    };
                    if machine(blocks, &interface, &lines)?
                        .streams(drive, &cases, delay)
                    {
                        return Ok(Some(period.cast_signed()));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// How copies of the T flip-flop in `data`, whose own cases came out
/// right, stack beside each other, each a cell of its own: each copy's
/// toggle, pulsed alone, toggles one bit of the stack's and no other, a
/// bit no other copy's toggles, and pulsed again toggles it back. `None`
/// when it is no T flip-flop.
pub fn toggle_stacker(data: &[u8]) -> Option<Stacker<'_>> {
    let blocks = Blocks::read(data).ok()?;
    check(&blocks, Kind::TFlipFlop)
        .ok()
        .filter(|run| run.wrong == 0)?;
    let works = move |step: Step, copies: usize, buses| {
        stacking::run_stacked(data, (step, copies), buses, |blocks| {
            let fault = |err: anyhow::Error| err.to_string();
            let (interface, lines) =
                lines(blocks, Kind::TFlipFlop).map_err(fault)?;
            if lines.controls.len() != copies || lines.width != copies {
                return Err(format!(
                    "{copies} copies don't each keep their own toggle and bit"
                ));
            }
            let fresh = || -> Result<Machine> {
                let mut circuit = Circuit::new(blocks, &interface)?;
                circuit.settle()?;
                Ok(Machine {
                    circuit,
                    lines: &lines,
                })
            };
            let (mut toggled, mut cases) = (0, 0);
            for copy in 0..copies {
                let way = Way {
                    pulse: copy,
                    held: None,
                };
                let mut machine = fresh().map_err(fault)?;
                let before = machine.read();
                machine.apply(way, 0).map_err(fault)?;
                let flipped = machine.read() ^ before;
                machine.apply(way, 0).map_err(fault)?;
                cases += 2;
                if flipped.count_ones() != 1
                    || flipped & toggled != 0
                    || machine.read() != before
                {
                    return Err(format!(
                        "{copies} copies don't each toggle their own bit"
                    ));
                }
                toggled |= flipped;
            }
            Ok(cases)
        })
    };
    let ways = (1, stacking::bit_ways(&interface::read(&blocks), 1));
    let not = "No pitch makes copies that each toggle their own bit";
    Some(Stacker::new(
        data,
        category::Kind::TFlipFlop.copying(),
        ways,
        works,
        not,
    ))
}

/// How a T flip-flop, of `lines`, makes its one operation, and its cases:
/// each pulse of its one control line toggles the bit it holds.
fn toggle<'a>(
    fresh: &dyn Fn() -> Result<Machine<'a>>,
    lines: &Lines,
) -> Result<Found> {
    let ([_], None, 1) =
        (lines.controls.as_slice(), &lines.data_name, lines.width)
    else {
        broken!(
            "Lines: expected 1 input and 1 output bit, found {} and {}",
            lines.controls.len() + usize::from(lines.data.is_some()),
            lines.width
        );
    };
    let way = Way {
        pulse: 0,
        held: None,
    };
    let mut tally = Tally::default();
    tally.check(fresh, lines, (way, Op::Toggle), way, Op::Toggle)?;
    Ok(Found {
        ways: vec![(way, Op::Toggle)],
        cases: tally.cases,
        wrong: tally.wrong,
        examples: tally.examples,
    })
}

/// A way to set the value held, and how it sets it: a load, or else a
/// count, to count to it.
type Setter = (Way, Op);

/// The way, of `all_ways`, that sets the value of a build of `width`
/// bits: one that loads A, or else, for a narrow build, one that counts.
fn setter<'a>(
    fresh: &dyn Fn() -> Result<Machine<'a>>,
    all_ways: &[Way],
    width: usize,
    kind: Kind,
) -> Result<Setter> {
    let first = telling(width, 0);
    for &way in all_ways {
        let mut machine = fresh()?;
        machine.apply(way, first)?;
        if machine.read() == first {
            return Ok((way, Op::Load));
        }
    }
    if width <= 10 {
        for &way in all_ways {
            let mut machine = fresh()?;
            let start = machine.read();
            machine.apply(way, 0)?;
            let got = machine.read();
            if let Some(op @ (Op::Up | Op::Down)) =
                classify(start, 0, got, width)
                && got != start
            {
                return Ok((way, op));
            }
        }
    }
    broken!(
        "Control lines: expected one that {}, found none",
        match kind {
            Kind::Counter => "counts",
            Kind::ShiftRegister | Kind::TFlipFlop => "loads A",
        }
    );
}

/// What each of `all_ways` does, from a value no two operations agree on:
/// with A all off, as a count or shift is made, and then with A on another
/// such value, which only a load takes. Each operation once, by the first
/// way found, a lever held that changes nothing of a line's own operation
/// being no part of it.
fn operations<'a>(
    fresh: &dyn Fn() -> Result<Machine<'a>>,
    all_ways: &[Way],
    setter: Setter,
    width: usize,
) -> Result<Vec<(Way, Op)>> {
    let (first, second) = (telling(width, 0), telling(width, 1));
    let mut found: Vec<(Way, Op)> = Vec::new();
    for &way in all_ways {
        let tried = |data: Value| -> Result<Value> {
            let mut machine = fresh()?;
            machine.reach(setter, first)?;
            machine.apply(way, data)?;
            Ok(machine.read())
        };
        let op = if tried(second)? == second {
            Some(Op::Load)
        } else {
            let got = tried(0)?;
            classify(first, 0, got, width)
                .filter(|&op| got != first && op != Op::Load)
        };
        let Some(op) = op else {
            continue;
        };
        let held_for_nothing = way.held.is_some()
            && found
                .iter()
                .any(|&(other, same)| other.pulse == way.pulse && same == op);
        if !held_for_nothing && !found.iter().any(|&(_, same)| same == op) {
            found.push((way, op));
        }
    }
    Ok(found)
}

/// Alternate low and high values so an increment cannot mimic a load
/// and both directions of each bit are exercised.
fn counter_loads(width: usize) -> Vec<Value> {
    if width > 8 {
        return patterns(width);
    }
    (0..=mask(width) / 2)
        .flat_map(|v| [v, mask(width) - v])
        .collect()
}

fn load_values(width: usize) -> Vec<Value> {
    if width <= 8 {
        (0..=mask(width)).collect()
    } else {
        patterns(width)
    }
}

/// The cases checked, and those wrong.
#[derive(Default)]
struct Tally {
    cases: u64,
    wrong: u64,
    examples: Vec<Wrong>,
}

impl Tally {
    fn write_enable(
        &mut self,
        asynchronous: &mut Option<bool>,
        before: Value,
        data: Value,
        held: Value,
        got: Value,
    ) {
        if before != data && held == before {
            asynchronous.get_or_insert(got == data);
        }
        let loads = *asynchronous == Some(true);
        if held != before {
            self.note(before, data, before, held, "A alone keeps it");
        } else if loads {
            self.note(before, data, data, got, "write enable alone loads A");
        } else {
            self.note(before, data, before, got, "write enable alone keeps it");
        }
    }

    /// Counts a case: `got` from `before` with `data` on A, where `expected`
    /// was due, made as `what` says.
    fn note(
        &mut self,
        before: Value,
        data: Value,
        expected: Value,
        got: Value,
        what: &str,
    ) {
        self.cases += 1;
        if got != expected {
            self.wrong += 1;
            if self.examples.len() < EXAMPLES {
                self.examples.push(Wrong {
                    op: Some(what.to_owned()),
                    inputs: vec![before, data],
                    expected: vec![expected],
                    got: vec![got],
                });
            }
        }
    }

    /// Checks operation `op`, made by `way`: a count through every value
    /// and round, a load of every value of A, or a clear or a shift from
    /// many values, each set by `setter`.
    fn check<'a>(
        &mut self,
        fresh: &dyn Fn() -> Result<Machine<'a>>,
        lines: &Lines,
        setter: Setter,
        way: Way,
        op: Op,
    ) -> Result<()> {
        let width = lines.width;
        let what = format!("{} {}", way_words(lines, way), op.words());
        let mut machine = fresh()?;
        if op.counts() {
            let pulses = if op == Op::Toggle {
                TOGGLES
            } else {
                (mask(width) + 2).min(MOST_COUNTS)
            };
            for _ in 0..pulses {
                let before = machine.read();
                machine.apply(way, 0)?;
                self.note(
                    before,
                    0,
                    op.apply(before, 0, width),
                    machine.read(),
                    &what,
                );
            }
            return Ok(());
        }
        let values = load_values(width);
        // Counting to each value is slow, so fewer are tried.
        let tried = if setter.1 == Op::Load {
            values.len()
        } else {
            32
        };
        for &value in values.iter().take(tried) {
            // A is all off but for a load, as a count or shift is made.
            let data = if op == Op::Load { value } else { 0 };
            if op != Op::Load {
                machine.reach(setter, value)?;
            }
            let before = machine.read();
            machine.apply(way, data)?;
            self.note(
                before,
                data,
                op.apply(before, data, width),
                machine.read(),
                &what,
            );
        }
        Ok(())
    }
}

/// Such as `clock`, or `clock with write enable on`.
fn way_words(lines: &Lines, way: Way) -> String {
    match way.held {
        Some(held) => {
            format!("{} with {} on", lines.names[way.pulse], lines.names[held])
        }
        None => lines.names[way.pulse].clone(),
    }
}

/// The run `found` makes.
fn run(lines: &Lines, found: Found) -> Run {
    let pattern = found
        .ways
        .iter()
        .map(|&(way, op)| format!("{} {}", way_words(lines, way), op.words()))
        .collect::<Vec<_>>()
        .join("; ");
    // Each case starts from the value held, then A, as a wrong one shows.
    let held = Signal {
        name: "held".to_owned(),
        bits: lines.width,
    };
    let mut inputs: Vec<Signal> = std::iter::once(held)
        .chain(lines.data_name.iter().map(|(name, bits)| Signal {
            name: name.clone(),
            bits: *bits,
        }))
        .collect();
    inputs.extend(lines.names.iter().map(|name| Signal {
        name: name.clone(),
        bits: 1,
    }));
    Run {
        pattern,
        cases: found.cases,
        exhaustive: lines.width <= 8,
        wrong: found.wrong,
        inputs,
        outputs: vec![Signal {
            name: lines.state_name.clone(),
            bits: lines.width,
        }],
        examples: found.examples,
        ..Run::default()
    }
}

/// How fast the counter or shift register in `blocks` changes its value:
/// for its count and load or its shift, tick by tick from each pulse
/// until nothing changes, over a count through every value, or shifts from
/// many. Meant for one whose cases all came out right.
pub fn time(
    blocks: &Blocks,
    kind: Kind,
    cancel: &AtomicBool,
) -> Result<Timing> {
    let (interface, lines) = lines(blocks, kind)?;
    let (lines, found) = found(blocks, &interface, lines, kind)?;
    let fresh = || machine(blocks, &interface, &lines);
    let Some(&(way, op)) = found
        .ways
        .iter()
        .find(|&&(_, op)| op.counts() || op.shifts())
    else {
        bail!("Timing: expected a count or shift to time, found none");
    };
    let load = found
        .ways
        .iter()
        .find(|&&(_, op)| op == Op::Load)
        .map(|&(way, _)| way);
    let width = lines.width;
    let mut machine = fresh()?;
    let carried = machine.circuit.carried();
    let mut clocked = Clocked::new(width);
    for step in 0..(mask(width) + 1).min(MOST_COUNTS) {
        if cancel.load(Ordering::Relaxed) {
            bail!("Timing cancelled");
        }
        // A shift is timed from a fresh value each pulse, loaded when it
        // can be, as shifting runs the value out.
        if op.shifts()
            && let Some(load) = load
        {
            machine.apply(load, telling(width, step))?;
        }
        let ticks = carried.arrived(lines.state, &machine.watch(way)?);
        clocked.add(&ticks);
    }
    let mut consistent = true;
    if kind == Kind::Counter {
        let Some(enable) = load.and_then(|w| w.held) else {
            bail!("Timing: missing counter write enable");
        };
        let asynchronous = found
            .ways
            .iter()
            .any(|(w, op)| *op == Op::Load && w.held.is_none());
        consistent = fixed_delay(&clocked.settles);
        let start = clocked.settles.len();
        // A fixed difference between count and load can be compensated
        // by moving the control pulse. Variation within either cannot.
        let mut loader = fresh()?;
        let mut load_edge = None;
        for data in counter_loads(width) {
            if cancel.load(Ordering::Relaxed) {
                bail!("Timing cancelled");
            }
            loader.circuit.set(lines.data.expect("counter input"), data);
            loader.circuit.settle()?;
            loader.set(enable, true);
            let opening = loader.transitions(None)?;
            let pulse = if asynchronous {
                Vec::new()
            } else {
                loader.watch(way)?
            };
            loader.set(enable, false);
            let closing = loader.transitions(None)?;
            let mut changes = vec![Vec::new(); width];
            // Measure from the edge that causes the change, excluding
            // arbitrary time spent holding write enable. Keep every flip.
            for (edge, ticks) in [opening, pulse, closing].iter().enumerate() {
                if ticks.iter().all(Vec::is_empty) {
                    continue;
                }
                consistent &= *load_edge.get_or_insert(edge) == edge;
                for (bit, flips) in changes.iter_mut().zip(ticks) {
                    bit.extend_from_slice(flips);
                }
            }
            // Edge-relative times can overlap. Retain the worst delay
            // even for a bit that changes again on release.
            for bit in &mut changes {
                bit.sort_unstable();
            }
            clocked.add(&carried.arrived(lines.state, &changes));
        }
        consistent &= fixed_delay(&clocked.settles[start..]);
    }
    let mut timing = clocked.timing(&lines, way, carried.port(lines.state));
    timing.synced &= consistent;
    if kind == Kind::Counter {
        timing.free_running = fresh()?.free_running(way.pulse, op)?;
    }
    Ok(timing)
}

fn fixed_delay(delays: &[i32]) -> bool {
    delays.windows(2).all(|pair| pair[0] == pair[1])
}

/// The changes of the value held, each pulse's, as they are timed.
struct Clocked {
    bits: Vec<BitTiming>,
    glitches: u64,
    staggered: u64,
    changes: u64,
    /// The tick each pulse's change settled by.
    settles: Vec<i32>,
}

impl Clocked {
    fn new(width: usize) -> Self {
        Clocked {
            bits: vec![
                BitTiming {
                    first_change: 0,
                    latency: 0,
                    glitches: 0,
                };
                width
            ],
            glitches: 0,
            staggered: 0,
            changes: 0,
            settles: Vec::new(),
        }
    }

    /// Takes one pulse's change ticks, each bit's.
    fn add(&mut self, ticks: &[Vec<i32>]) {
        self.changes += 1;
        let firsts: Vec<i32> =
            ticks.iter().filter_map(|t| t.first().copied()).collect();
        if firsts.iter().any(|&t| t != firsts[0]) {
            self.staggered += 1;
        }
        if ticks.iter().any(|t| t.len() > 1) {
            self.glitches += 1;
        }
        for (bit, t) in self.bits.iter_mut().zip(ticks) {
            if let (Some(&first), Some(&end)) = (t.first(), t.last()) {
                bit.first_change = bit.first_change.max(first);
                bit.latency = bit.latency.max(end);
                if t.len() > 1 {
                    bit.glitches += 1;
                }
            }
        }
        if let Some(&end) = ticks.iter().filter_map(|t| t.last()).max() {
            self.settles.push(end);
        }
    }

    /// The timing its pulses of `way` give, `carried` the ticks its output
    /// takes to carry the value out.
    fn timing(mut self, lines: &Lines, way: Way, carried: i32) -> Timing {
        self.settles.sort_unstable();
        let at = |share: usize| {
            crate::simulate::timing::percentile(&self.settles, share)
        };
        let (median, p99) = (at(50), at(99));
        Timing {
            inputs: vec![InputTiming {
                name: lines.names[way.pulse].clone(),
                tick: Some(0),
                earliest: None,
                port: None,
            }],
            outputs: vec![OutputTiming {
                name: lines.state_name.clone(),
                status: false,
                latency: self
                    .bits
                    .iter()
                    .map(|bit| bit.latency)
                    .max()
                    .unwrap_or(0),
                first_change: self
                    .bits
                    .iter()
                    .map(|bit| bit.first_change)
                    .min()
                    .unwrap_or(0),
                carried,
                glitches: self.glitches,
                staggered: self.staggered,
                glitch: None,
                bits: self.bits,
            }],
            synced: self.glitches == 0 && self.staggered == 0,
            median,
            p99,
            slowest: self.settles.last().copied().unwrap_or(0),
            changes: self.changes,
            start: Start::Clock,
            takes: Takes::Open,
            ..Timing::default()
        }
    }
}

/// A counter's, a shift register's, or a T flip-flop's test: a value held
/// and changed as control lines pulse, so passing it is holding state.
impl Runs for Kind {
    fn check(&self, blocks: &Blocks, _quick: bool) -> Result<Run> {
        check(blocks, *self)
    }

    fn remembers(&self, _blocks: &Blocks) -> Result<Option<bool>> {
        Ok(Some(true))
    }

    fn stacker<'a>(&self, data: &'a [u8]) -> Option<Stacker<'a>> {
        match self {
            Kind::TFlipFlop => toggle_stacker(data),
            Kind::Counter | Kind::ShiftRegister => None,
        }
    }

    fn throughput(
        &self,
        blocks: &Blocks,
        _data: &[u8],
        timing: &Timing,
    ) -> Result<Option<i32>> {
        throughput(blocks, *self, timing)
    }

    fn time(
        &self,
        blocks: &Blocks,
        _patterned: bool,
        cancel: &AtomicBool,
    ) -> Result<Timing> {
        time(blocks, *self, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_cannot_switch_load_modes_or_follow_unselected_data() {
        for (first, second) in [(1, 1), (0, 2)] {
            let mut tally = Tally::default();
            let mut mode = None;
            tally.write_enable(&mut mode, 0, 0, 0, 0);
            assert_eq!(mode, None);
            tally.write_enable(&mut mode, 0, 1, 0, first);
            assert_eq!(tally.wrong, 0);
            tally.write_enable(&mut mode, first, 2, first, second);
            assert_eq!(tally.wrong, 1);
            tally.write_enable(&mut mode, 0, 1, 1, 1);
            assert_eq!(tally.wrong, 2);
        }
    }

    #[test]
    fn a_data_dependent_delay_is_not_fixed() {
        assert!(fixed_delay(&[4, 4, 4]));
        assert!(!fixed_delay(&[4, 3, 4]));
    }

    /// From a telling value, with A all off, as a count, clear, or shift
    /// is tried, each gives a value of its own; a load is told by giving
    /// A's other telling value.
    #[test]
    fn each_operation_is_told_apart_from_a_telling_value() {
        for width in [3, 7, 8, 16] {
            let (value, data) = (telling(width, 0), telling(width, 1));
            assert_ne!(value, data);
            let ops = [
                Op::Up,
                Op::Down,
                Op::Clear,
                Op::ShiftUp { fill: false },
                Op::ShiftUp { fill: true },
                Op::ShiftDown { fill: false },
                Op::ShiftDown { fill: true },
            ];
            for op in ops {
                let got = op.apply(value, 0, width);
                assert_eq!(
                    classify(value, 0, got, width),
                    Some(op),
                    "{width} {op:?}"
                );
            }
            assert_eq!(Op::Load.apply(value, data, width), data);
        }
    }
}
