//! Running a stateless build through its cases: what a test drives and
//! reads, which cases it tries, and how what came out is judged. Each such
//! test states only what sets it apart, as a [`Spec`], and runs the same
//! way.

use std::{collections::HashSet, sync::atomic::AtomicBool};

use anyhow::{Context, Result, bail};

use super::{
    BitCount, Reading, Run, Signal, Timing, Value, Wrong,
    circuit::{Circuit, bit_labels, input_bits, output_bits},
    strength::OutputStrengths,
    timing,
};
use crate::{interface::Interface, schem::Blocks};

/// Up to this many input bits, every combination is tried, as an 8-bit
/// adder's with its carry in; beyond it, every pairing of the test
/// patterns, see [`cases`].
pub(crate) const EXHAUSTIVE_BITS: usize = 17;

/// The most pairings of the test patterns a test tries: past it, an even
/// sample of them, as three wide inputs, a fused multiply-add's, pair too
/// many.
const MOST_PAIRINGS: usize = 1 << 14;

/// The widest input whose every bit `patterns` sets and clears alone.
const WIDE: usize = 32;

/// One case's input values, in the order of its bench's inputs; those it
/// has no input for are 0.
pub(crate) type Case = [Value; 3];

/// What a test drives and reads.
pub(crate) struct Bench {
    /// Input ports, by their place in the interface, in the order of each
    /// case's values.
    pub inputs: Vec<usize>,
    /// Output ports, least significant first, read together as one number.
    pub outputs: Vec<usize>,
    /// What each case is, such as `A + B + carry in`.
    pub pattern: String,
    /// Inputs set once and held through every case, by their place in the
    /// interface, such as the control lines choosing an ALU's operation.
    pub held: Vec<(usize, Value)>,
    /// The bits of the outputs read together that the cases decide; the
    /// rest, such as a status line an operation leaves meaningless, are
    /// not checked.
    pub care: Value,
    /// A control line pressed once each case's inputs settle, as a
    /// sequential multiplier's calculate.
    pub press: Option<usize>,
    /// Whether its control lines may read inverted, powered meaning 0,
    /// which judging tries; not where the kinds name the lines that are,
    /// as an adder's do. A data input, such as an operand, never reads
    /// inverted, nor does an output, its every bit an answer.
    pub invertible: bool,
}

impl Bench {
    /// Fails for a bench too wide to run on `interface`, which the cases'
    /// values cannot hold: an input wider than `MAX_WIDTH`, whose sums or
    /// products would overflow one, or outputs of more bits together than
    /// one holds, as they are read as one. A test asked of a build by
    /// its category is held to its width already, see `Test::of`, but a
    /// guess at what a build is, and its copies stacked wider, are not.
    pub fn fits(&self, interface: &Interface) -> Result<()> {
        if let Some((&port, bits)) = self
            .inputs
            .iter()
            .zip(self.widths(interface))
            .find(|&(_, bits)| bits > super::MAX_WIDTH)
        {
            bail!(
                "Input {}: expected at most {} bits, found {bits}",
                interface.inputs[port].name,
                super::MAX_WIDTH
            );
        }
        let bits: usize = self.output_widths(interface).iter().sum();
        if bits > Value::BITS as usize {
            bail!(
                "Outputs: expected at most {} bits, found {bits}",
                Value::BITS
            );
        }
        Ok(())
    }

    /// A bench driving `inputs` and reading `outputs`, every bit of which
    /// the cases decide, with nothing held.
    pub fn new(inputs: Vec<usize>, outputs: Vec<usize>, pattern: &str) -> Self {
        Bench {
            inputs,
            outputs,
            pattern: pattern.to_owned(),
            held: Vec::new(),
            care: Value::MAX,
            press: None,
            invertible: true,
        }
    }

    /// A bench driving `inputs` and reading `outputs` with `held` set once
    /// and held through every case, as the lines choosing an ALU's
    /// operation are: each is set as given, so none is tried inverted.
    pub fn held(
        inputs: Vec<usize>,
        outputs: Vec<usize>,
        held: Vec<(usize, Value)>,
    ) -> Self {
        Bench {
            held,
            invertible: false,
            ..Bench::new(inputs, outputs, "")
        }
    }

    /// The input bits a press each case counts as, when choosing whether
    /// to try every case: a case pressed runs the build three times over,
    /// set, pressed, and let go, so it costs as much as about four, two
    /// bits' worth. An 8-bit multiplier pressed to calculate so pairs the
    /// test patterns, where one that isn't tries every product.
    pub fn pressed_bits(&self) -> usize {
        if self.press.is_some() { 2 } else { 0 }
    }

    /// Each input's width in bits, in the order of `inputs`.
    pub fn widths(&self, interface: &Interface) -> Vec<usize> {
        self.inputs
            .iter()
            .map(|&i| input_bits(&interface.inputs[i]))
            .collect()
    }

    /// Each output's width in bits, in the order of `outputs`.
    pub fn output_widths(&self, interface: &Interface) -> Vec<usize> {
        self.outputs
            .iter()
            .map(|&i| output_bits(interface, &interface.outputs[i]))
            .collect()
    }
}

/// A stateless test, as it differs from the others: what it drives and
/// reads, the cases it tries, and what each case should give.
pub(crate) struct Spec {
    pub bench: Bench,
    /// What the build may be. Most tests know, so this holds one; an
    /// incrementer may add or subtract, so it holds each kind, and the
    /// one the build gets most right names its cases.
    pub kinds: Vec<Kind>,
}

/// One thing a build may compute: its cases' name, such as `A + B`, what
/// sets it apart from the test's other kinds where more depends on it,
/// and what it gives for a case, before it is cut to the outputs' bits.
pub(crate) struct Kind {
    pub pattern: String,
    pub reading: Option<Reading>,
    pub expected: Box<dyn Fn(&Case) -> Value>,
    /// Output port explicitly interpreted as active low by this kind.
    pub inverted_output: Option<usize>,
}

impl Kind {
    pub fn new(
        pattern: &str,
        expected: impl Fn(&Case) -> Value + 'static,
    ) -> Self {
        Kind {
            pattern: pattern.to_owned(),
            reading: None,
            expected: Box::new(expected),
            inverted_output: None,
        }
    }

    /// The kind, set apart from the test's others by `reading`, which a run
    /// it wins keeps.
    pub fn reading(self, reading: Reading) -> Self {
        Kind {
            reading: Some(reading),
            ..self
        }
    }
}

impl Spec {
    /// Runs the cases through `blocks`, whose interface is `interface`, or
    /// with `quick` a few telling ones, and judges what came out against
    /// the kind it gets most right.
    pub fn check(
        self,
        blocks: &Blocks,
        interface: &Interface,
        quick: bool,
    ) -> Result<Run> {
        self.bench.fits(interface)?;
        let widths = self.bench.widths(interface);
        let lines = self.bench.pressed_bits();
        let (cases, exhaustive, patterns) = chosen(&widths, lines, quick);
        let (got, strengths) =
            measuring(blocks, interface, &self.bench, &cases, None)?;
        let run = best(interface, &self.bench, &self.kinds, &cases, &got)
            .context("a test has something to check")?;
        let mut run = run.covering(exhaustive, patterns);
        // How weakly its data inputs may be driven, once it gets every case
        // right; a build that can't be measured so says nothing of it.
        if !quick && run.wrong == 0 {
            run.output_strengths = strengths.measured(interface);
            run.strength = super::strength::measure(
                blocks,
                interface,
                &self.bench,
                &cases,
                &got,
            )
            .ok()
            .flatten();
            run.on_strengths = super::strength::on_strengths(
                blocks,
                interface,
                &self.bench,
                &cases,
                &got,
            )
            .unwrap_or_default();
        }
        Ok(run)
    }

    /// Measures when the outputs settle, on every core, stopping early once
    /// `cancel` is set; with `patterned` each input takes the test
    /// patterns.
    pub fn time(
        self,
        blocks: &Blocks,
        interface: &Interface,
        patterned: bool,
        cancel: &AtomicBool,
    ) -> Result<Timing> {
        self.bench.fits(interface)?;
        if self.bench.press.is_some() {
            let widths = self.bench.widths(interface);
            let every = cases(&widths, self.bench.pressed_bits()).0;
            return timing::pressed(
                blocks,
                interface,
                &self.bench,
                &every,
                cancel,
            );
        }
        let values = patterned.then(|| {
            let patterns = self
                .bench
                .inputs
                .iter()
                .map(|&port| patterns(input_bits(&interface.inputs[port])))
                .collect();
            (patterns, true)
        });
        timing::measure(
            blocks,
            interface,
            &self.bench.inputs,
            &self.bench.held,
            values,
            cancel,
        )
    }
}

/// `bits` ones, the lowest bits.
pub fn mask(bits: usize) -> Value {
    match bits {
        0 => 0,
        bits => Value::MAX >> (Value::BITS as usize).saturating_sub(bits),
    }
}

/// Values of `width` bits that make an adder carry far and across its
/// groups: none and all set; ones and zeros alternating in runs of one,
/// two, and four, at every shift; and each bit alone set or clear. Past
/// `WIDE` bits, only each hex digit's lowest and highest bit is set or
/// cleared alone, a carry into it and out of it, so a 64-bit build pairs
/// as many as a 32-bit one.
pub(crate) fn patterns(width: usize) -> Vec<Value> {
    let all = mask(width);
    let mut found = vec![0, all];
    for period in [2, 4, 8] {
        for shift in 0..period {
            let runs = (0..width)
                .filter(|bit| (bit + shift) % period < period / 2)
                .fold(0, |value, bit| value | 1 << bit);
            found.push(runs);
        }
    }
    let alone = |bit: usize| width <= WIDE || matches!(bit % 4, 0 | 3);
    for bit in (0..width).filter(|&bit| alone(bit)) {
        found.extend([1 << bit, all & !(1 << bit)]);
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// Cases without repeats, in the order they are first given.
#[derive(Default)]
pub(crate) struct Distinct {
    pub cases: Vec<Case>,
    seen: HashSet<Case>,
}

impl Distinct {
    /// Adds `case` unless it is already in.
    pub fn add(&mut self, case: Case) {
        if self.seen.insert(case) {
            self.cases.push(case);
        }
    }

    pub fn len(&self) -> usize {
        self.cases.len()
    }
}

/// The cases a test runs on inputs of `widths` bits, with whether they
/// are every combination and how many pair the test patterns. The rule
/// is one for every test: every combination when the inputs come to at
/// most [`EXHAUSTIVE_BITS`]; else every pairing of each input's test
/// patterns, see [`patterns`], a 1-bit input, such as a carry in, taking 0
/// and 1, an even sample of them past [`MOST_PAIRINGS`]. A large circuit
/// repeats a few cells, and the patterns put each through every case it
/// has: each bit alone shows it wired to its place, the runs of ones give
/// each pair of bits of A and B every combination, and all set against
/// each bit carries the length of the build. A build of one wide input,
/// whose patterns are few, also takes every value of each byte of it, its
/// other inputs 0.
///
/// `lines` more bits count among its inputs, for lines that choose what
/// the build does, as an ALU's operation, held through each case: an
/// 8-bit ALU of three such lines has 20 bits, too many to try every case
/// of every operation; and for a press each case, see
/// [`Bench::pressed_bits`].
pub(crate) fn cases(widths: &[usize], lines: usize) -> (Vec<Case>, bool, u64) {
    let bits: usize = widths.iter().sum::<usize>() + lines;
    if bits <= EXHAUSTIVE_BITS {
        return (every(widths), true, 0);
    }
    let choices: Vec<Vec<Value>> = widths
        .iter()
        .map(|&width| {
            if width == 1 {
                vec![0, 1]
            } else {
                patterns(width)
            }
        })
        .collect();
    let total: usize = choices.iter().map(Vec::len).product();
    let taken = total.min(MOST_PAIRINGS);
    let mut cases = Distinct::default();
    for i in 0..taken {
        let mut at = i * total / taken;
        let mut case = [0; 3];
        for (value, values) in case.iter_mut().zip(&choices) {
            *value = values[at % values.len()];
            at /= values.len();
        }
        cases.add(case);
    }
    let paired = cases.len() as u64;
    let wide: Vec<usize> =
        (0..widths.len()).filter(|&i| widths[i] > 1).collect();
    if let &[input] = wide.as_slice() {
        let width = widths[input];
        for low in (0..width).step_by(8) {
            for byte in 0..1 << (width - low).min(8) {
                let mut case = [0; 3];
                case[input] = byte << low;
                cases.add(case);
            }
        }
    }
    (cases.cases, false, paired)
}

/// Every combination of inputs of `widths` bits.
fn every(widths: &[usize]) -> Vec<Case> {
    let bits: usize = widths.iter().sum();
    (0..1u64 << bits)
        .map(|packed| {
            let mut case = [0; 3];
            let mut shift = 0;
            for (value, &width) in case.iter_mut().zip(widths) {
                *value = Value::from(packed) >> shift & mask(width);
                shift += width;
            }
            case
        })
        .collect()
}

/// The cases a test runs on inputs of `widths`: with `quick` a few telling
/// ones, as [`paired`] gives them, else as [`cases`] does; with whether
/// they are every one and how many pair the test patterns.
pub(crate) fn chosen(
    widths: &[usize],
    lines: usize,
    quick: bool,
) -> (Vec<Case>, bool, u64) {
    if quick {
        let (cases, count) = paired(widths);
        (cases, false, count)
    } else {
        cases(widths, lines)
    }
}

/// The control lines `on` as a few words, such as `subtract + carry in
/// on`, or `no lines on`.
pub(crate) fn lines_on(on: &[&str]) -> String {
    if on.is_empty() {
        "no lines on".to_owned()
    } else {
        format!("{} on", on.join(" + "))
    }
}

/// Every pairing of a few telling values of each input's width, a 1-bit one
/// taking 0 and 1, with how many there are: a quick look, enough to tell
/// an adder from a multiplier, even for a build slow to run.
pub(crate) fn paired(widths: &[usize]) -> (Vec<Case>, u64) {
    let choices: Vec<Vec<Value>> = widths
        .iter()
        .map(|&width| {
            if width == 1 {
                vec![0, 1]
            } else {
                telling(width)
            }
        })
        .collect();
    let mut cases = vec![[0; 3]];
    for (i, values) in choices.iter().enumerate() {
        cases = cases
            .iter()
            .flat_map(|case| {
                values.iter().map(move |&value| {
                    let mut case = *case;
                    case[i] = value;
                    case
                })
            })
            .collect();
    }
    let count = cases.len() as u64;
    (cases, count)
}

/// About a dozen values of `width` bits that tell functions apart: none,
/// one, and all set; alternate bits and pairs of bits, each way; the top
/// bit alone; the low half set; and two with no pattern.
fn telling(width: usize) -> Vec<Value> {
    let all = mask(width);
    let mut values: Vec<Value> = [
        0,
        1,
        Value::MAX,
        0x5555_5555_5555_5555,
        0xAAAA_AAAA_AAAA_AAAA,
        0x3333_3333_3333_3333,
        0xCCCC_CCCC_CCCC_CCCC,
        1 << (width - 1),
        mask(width / 2),
        0x9E37_79B9_7F4A_7C15,
        0x6A09_E667_F3BC_C908,
    ]
    .iter()
    .map(|value| value & all)
    .collect();
    values.sort_unstable();
    values.dedup();
    values
}

impl Run {
    /// The runs of one build's operations as one run, its pattern naming
    /// each of `labels`; `None` for no runs.
    pub(crate) fn merged(
        runs: impl IntoIterator<Item = Run>,
        labels: &[&str],
    ) -> Option<Run> {
        let mut runs = runs.into_iter();
        let mut merged = runs.next()?;
        for run in runs {
            merged.absorb(run);
        }
        merged.pattern = labels.join(", ");
        Some(merged)
    }

    /// Takes in `other`'s cases, as another operation of the same build,
    /// keeping the first five wrong cases of all.
    pub(crate) fn absorb(&mut self, other: Run) {
        self.cases += other.cases;
        self.wrong += other.wrong;
        self.patterns += other.patterns;
        self.exhaustive &= other.exhaustive;
        for (label, count) in other.wrong_bits {
            match self.wrong_bits.iter_mut().find(|(l, _)| *l == label) {
                Some(bit) => bit.1 += count,
                None => self.wrong_bits.push((label, count)),
            }
        }
        let room = 5usize.saturating_sub(self.examples.len());
        self.examples.extend(other.examples.into_iter().take(room));
    }

    /// Notes whether its cases were every combination, and how many paired
    /// the test patterns.
    pub(crate) fn covering(mut self, exhaustive: bool, patterns: u64) -> Self {
        self.exhaustive = exhaustive;
        self.patterns = patterns;
        self
    }
}

/// The bits of one of a bench's inputs, by its place in each case, to
/// drive the other way round, as a lever saved the wrong way does.
type Flip = Option<(usize, Value)>;

/// Which of a bench's inputs read inverted, a bit per input in the order
/// of its inputs.
type Inversion = u64;

/// Each way a bench's lines may read inverted, the fewest inverted first:
/// each of its control lines, an input such as a carry in or a
/// clock, inverted or not. Its data inputs and its outputs always read as
/// they are, an inverted output being a wrong answer.
fn inversions(bench: &Bench, interface: &Interface) -> Vec<Inversion> {
    if !bench.invertible {
        return vec![0];
    }
    let lines: Vec<u64> = (0..bench.inputs.len())
        .filter(|&i| {
            let port = &interface.inputs[bench.inputs[i]];
            port.control() && !port.signal_strength
        })
        .map(|i| 1 << i)
        .collect();
    let mut all: Vec<(u32, Inversion)> = (0..1u64 << lines.len())
        .map(|chosen| {
            let inversion = lines
                .iter()
                .enumerate()
                .filter(|&(i, _)| chosen >> i & 1 == 1)
                .fold(0, |inversion, (_, &bit)| inversion | bit);
            (chosen.count_ones(), inversion)
        })
        .collect();
    all.sort_by_key(|&(count, _)| count);
    all.into_iter().map(|(_, inversion)| inversion).collect()
}

/// Judging enough cases to rule most readings out before judging all.
const FIRST_LOOK: usize = 256;

/// The kind, and the way its control lines read inverted, that `got` gets
/// most right over `cases`, the fewest lines inverted winning a tie,
/// judged: each reading first on a few cases, then those that do best
/// there on all. Reading lines inverted needs no more simulating, as an
/// inverted input only changes the case a run of the circuit was.
fn best(
    interface: &Interface,
    bench: &Bench,
    kinds: &[Kind],
    cases: &[Case],
    got: &[Value],
) -> Option<Run> {
    let widths = bench.widths(interface);
    let readings: Vec<(&Kind, Inversion)> = kinds
        .iter()
        .flat_map(|kind| {
            inversions(bench, interface)
                .into_iter()
                .map(move |inversion| (kind, inversion))
        })
        .collect();
    let expected = |kind, inversion| reading(kind, &widths, inversion);
    let first = cases.len().min(FIRST_LOOK);
    let looks: Vec<u64> = readings
        .iter()
        .map(|&(kind, inversion)| {
            judge(
                interface,
                bench,
                &cases[..first],
                &got[..first],
                expected(kind, inversion),
            )
            .wrong
        })
        .collect();
    let fewest = *looks.iter().min()?;
    readings
        .iter()
        .zip(&looks)
        .filter(|&(_, &wrong)| wrong == fewest)
        .map(|(&(kind, inversion), _)| {
            let mut run =
                judge(interface, bench, cases, got, expected(kind, inversion));
            run.pattern.clone_from(&kind.pattern);
            run.reading = kind.reading;
            run.inverted = bench
                .inputs
                .iter()
                .enumerate()
                .filter(|&(i, _)| inversion >> i & 1 == 1)
                .map(|(_, &port)| interface.inputs[port].name.clone())
                .chain(
                    kind.inverted_output
                        .map(|i| interface.outputs[i].name.clone()),
                )
                .collect();
            run
        })
        // The fewest lines inverted wins a tie.
        .min_by_key(|run| (run.wrong, run.inverted.len()))
}

/// What `kind` gives for a case, its inputs `inversion` names inverted,
/// each `widths` bits.
fn reading<'k>(
    kind: &'k Kind,
    widths: &'k [usize],
    inversion: Inversion,
) -> impl Fn(&Case) -> Value + 'k {
    move |case: &Case| {
        let mut case = *case;
        for (i, &width) in widths.iter().enumerate() {
            if inversion >> i & 1 == 1 {
                case[i] ^= mask(width);
            }
        }
        (kind.expected)(&case)
    }
}

/// Runs `cases` through the bench's inputs, driving the bits `flip` gives,
/// if any, the other way round, and checks each result against `expected`,
/// cut to as many bits as the outputs hold.
pub(crate) fn sweep(
    blocks: &Blocks,
    interface: &Interface,
    bench: &Bench,
    cases: &[Case],
    flip: Flip,
    expected: impl Fn(&Case) -> Value,
) -> Result<Run> {
    let (got, strengths) = measuring(blocks, interface, bench, cases, flip)?;
    let mut run = judge(interface, bench, cases, &got, expected);
    if run.wrong == 0 {
        run.output_strengths = strengths.measured(interface);
    }
    Ok(run)
}

/// What the bench's outputs show, read together as one number, for each
/// of `cases` run through its inputs, the bits `flip` gives, if any, driven
/// the other way round.
pub(crate) fn observe(
    blocks: &Blocks,
    interface: &Interface,
    bench: &Bench,
    cases: &[Case],
    flip: Flip,
) -> Result<Vec<Value>> {
    Ok(measuring(blocks, interface, bench, cases, flip)?.0)
}

/// [`observe`], with how strong the output bits were through the cases.
fn measuring(
    blocks: &Blocks,
    interface: &Interface,
    bench: &Bench,
    cases: &[Case],
    flip: Flip,
) -> Result<(Vec<Value>, OutputStrengths)> {
    let mut circuit = Circuit::new(blocks, interface)?;
    let mut strengths = OutputStrengths::new(bench);
    for &(port, value) in &bench.held {
        circuit.set(port, value);
    }
    let widths = bench.output_widths(interface);
    let mut results = Vec::with_capacity(cases.len());
    for case in cases {
        for (i, &port) in bench.inputs.iter().enumerate() {
            let flipped = flip.filter(|&(input, _)| input == i);
            circuit.set(port, case[i] ^ flipped.map_or(0, |(_, bits)| bits));
        }
        circuit.settle()?;
        if let Some(port) = bench.press {
            pulse(&mut circuit, port)?;
            circuit.settle()?;
        }
        strengths.read(&circuit);
        let mut got = 0;
        let mut shift = 0;
        for (&port, &width) in bench.outputs.iter().zip(&widths) {
            got |= circuit.get(port) << shift;
            shift += width;
        }
        results.push(got);
    }
    Ok((results, strengths))
}

/// Whether the build holds state: a copy run through the telling cases in
/// turn, making the press the test makes, against a fresh copy for each
/// case given only its inputs, nothing pressed and every control at rest.
/// An output that differs was left behind by what came before.
pub(crate) fn remembers(
    blocks: &Blocks,
    interface: &Interface,
    bench: &Bench,
) -> Result<bool> {
    let (mut cases, _) = paired(&bench.widths(interface));
    cases.truncate(32);
    let history = observe(blocks, interface, bench, &cases, None)?;
    let rest = Bench {
        care: bench.care,
        ..Bench::held(
            bench.inputs.clone(),
            bench.outputs.clone(),
            bench.held.clone(),
        )
    };
    for (case, &was) in cases.iter().zip(&history) {
        let fresh = observe(blocks, interface, &rest, &[*case], None)?;
        if fresh[0] & bench.care != was & bench.care {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the build holds state with any of `settings` held, each a
/// value for the lines that choose what it does, as an ALU's operation, as
/// [`remembers`] tells of a bench driving `inputs` and reading `outputs`.
pub(crate) fn remembers_any(
    blocks: &Blocks,
    interface: &Interface,
    (inputs, outputs): (&[usize], &[usize]),
    settings: impl IntoIterator<Item = Vec<(usize, Value)>>,
) -> Result<bool> {
    for held in settings {
        let bench = Bench::held(inputs.to_vec(), outputs.to_vec(), held);
        if remembers(blocks, interface, &bench)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Presses control line `port`: its button, or its lever turned on and,
/// once that settles, off.
pub(crate) fn pulse(circuit: &mut Circuit, port: usize) -> Result<()> {
    if circuit.is_button(port, 0) {
        circuit.press(port, 0);
    } else {
        circuit.set(port, 1);
        circuit.settle()?;
        circuit.set(port, 0);
    }
    Ok(())
}

/// How `got`, what the outputs showed for each of `cases`, compares with
/// `expected`, cut to as many bits as the outputs hold.
pub(crate) fn judge(
    interface: &Interface,
    bench: &Bench,
    cases: &[Case],
    got: &[Value],
    expected: impl Fn(&Case) -> Value,
) -> Run {
    let widths = bench.output_widths(interface);
    let result_bits: usize = widths.iter().sum();
    // Each output's value from a result, the first holding the lowest bits.
    let split = |result: Value| {
        let mut shift = 0;
        widths
            .iter()
            .map(|&width| {
                let value = result >> shift & mask(width);
                shift += width;
                value
            })
            .collect::<Vec<Value>>()
    };
    let mut wrong = 0;
    let mut wrong_by_bit = vec![0; result_bits];
    let mut examples = Vec::new();
    for (case, &got) in cases.iter().zip(got) {
        // The bits the cases leave open are taken as they came out.
        let want = (expected(case) & bench.care | got & !bench.care)
            & mask(result_bits);
        if want != got {
            wrong += 1;
            for (bit, count) in wrong_by_bit.iter_mut().enumerate() {
                *count += u64::from((want ^ got) >> bit & 1 == 1);
            }
            if examples.len() < 5 {
                examples.push(Wrong {
                    op: None,
                    inputs: case[..bench.inputs.len()].to_vec(),
                    expected: split(want),
                    got: split(got),
                });
            }
        }
    }
    // Each result bit as its output's name, and its place in it when it has
    // more than one.
    let labels: Vec<String> = bench
        .outputs
        .iter()
        .flat_map(|&i| bit_labels(interface, &interface.outputs[i]))
        .collect();
    // Counted only once cases are wrong, so a pass costs nothing more.
    let bit_counts = if wrong == 0 {
        Vec::new()
    } else {
        count_bits(bench, cases, got, &expected, &wrong_by_bit, &labels)
    };
    let wrong_bits = wrong_by_bit
        .into_iter()
        .zip(labels)
        .filter(|&(count, _)| count > 0)
        .map(|(count, label)| (label, count))
        .collect();
    let signals = |ports: &[usize], outputs: bool| {
        ports
            .iter()
            .map(|&i| {
                let (name, bits) = if outputs {
                    let port = &interface.outputs[i];
                    (&port.name, output_bits(interface, port))
                } else {
                    let port = &interface.inputs[i];
                    (&port.name, input_bits(port))
                };
                Signal {
                    name: name.clone(),
                    bits,
                }
            })
            .collect()
    };
    Run {
        pattern: bench.pattern.clone(),
        cases: cases.len() as u64,
        exhaustive: true,
        wrong,
        inputs: signals(&bench.inputs, false),
        outputs: signals(&bench.outputs, true),
        wrong_bits,
        examples,
        bit_counts,
        ..Run::default()
    }
}

/// Each result bit, named by `labels` and wrong as often as `wrong_by_bit`
/// says, with how often it came out on in `got` and was expected on over
/// `cases`.
fn count_bits(
    bench: &Bench,
    cases: &[Case],
    got: &[Value],
    expected: impl Fn(&Case) -> Value,
    wrong_by_bit: &[u64],
    labels: &[String],
) -> Vec<BitCount> {
    let mut on = vec![(0, 0); labels.len()];
    for (case, &got) in cases.iter().zip(got) {
        let want = expected(case) & bench.care | got & !bench.care;
        for (bit, (got_on, want_on)) in on.iter_mut().enumerate() {
            *got_on += u64::from(got >> bit & 1 == 1);
            *want_on += u64::from(want >> bit & 1 == 1);
        }
    }
    on.iter()
        .zip(wrong_by_bit)
        .zip(labels)
        .map(|((&(got_on, expected_on), &wrong), name)| BitCount {
            name: name.clone(),
            wrong,
            got_on,
            expected_on,
        })
        .collect()
}

/// What the bench's tests and the categories' build their cases from.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::{
        interface::{Bit, Port},
        schem::lines::Role,
    };

    /// A port of `bits` bits named `name`, of `role`.
    pub(crate) fn port(name: &str, role: Role, bits: usize) -> Port {
        Port {
            name: name.to_owned(),
            role: Some(role),
            labelled: false,
            bits: (0..bits)
                .map(|_| Bit {
                    pos: [0, 0, 0],
                    entry: None,
                    hard: false,
                    inverted: false,
                })
                .collect(),
            strength: 1,
            on_strength: None,
            words: Vec::new(),
            signal_strength: false,
        }
    }

    /// The run `kinds` best explain of what a build of `inputs` and
    /// `outputs` showed, `got`, for every case of its inputs.
    pub(crate) fn judged(
        inputs: Vec<Port>,
        outputs: Vec<Port>,
        kinds: &[Kind],
        got: impl Fn(&Case) -> Value,
    ) -> Run {
        let interface = Interface {
            inputs,
            outputs,
            binary_outputs: false,
        };
        let bench = Bench::new(
            (0..interface.inputs.len()).collect(),
            (0..interface.outputs.len()).collect(),
            "",
        );
        let (cases, _, _) = cases(&bench.widths(&interface), 0);
        let got: Vec<Value> = cases.iter().map(got).collect();
        best(&interface, &bench, kinds, &cases, &got).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        testing::{judged, port},
        *,
    };
    use crate::schem::lines::Role;

    /// A control line, such as an incrementer's, may read inverted: on, it
    /// means 0. The test finds it, and names it.
    #[test]
    fn a_control_line_may_read_inverted() {
        let run = judged(
            vec![
                port("A", Role::Operand(0), 4),
                port("increment", Role::Control, 1),
            ],
            vec![port("output", Role::Output(0), 4)],
            &[Kind::new("A + increment", |case| case[0] + case[1])],
            |case| (case[0] + (case[1] ^ 1)) & 0xF,
        );
        assert_eq!(run.wrong, 0);
        assert_eq!(run.inverted, ["increment"]);
    }

    /// A data input never reads inverted: a build that gives A + 1 for
    /// every bit of A inverted is no incrementer.
    #[test]
    fn a_data_input_never_reads_inverted() {
        let run = judged(
            vec![port("A", Role::Operand(0), 4)],
            vec![port("output", Role::Output(0), 4)],
            &[Kind::new("A + 1", |case| case[0] + 1)],
            |case| ((!case[0] & 0xF) + 1) & 0xF,
        );
        assert!(run.wrong > 0);
        assert!(run.inverted.is_empty(), "{:?}", run.inverted);
    }

    /// An output never reads inverted, a status line no more than a bus:
    /// an equality comparator whose output is on when A and B differ gets
    /// every case wrong.
    #[test]
    fn an_output_never_reads_inverted() {
        let run = judged(
            vec![
                port("A", Role::Operand(0), 2),
                port("B", Role::Operand(1), 2),
            ],
            vec![port("A = B", Role::Status, 1)],
            &[Kind::new("A = B", |case| Value::from(case[0] == case[1]))],
            |case| Value::from(case[0] != case[1]),
        );
        assert_eq!(run.wrong, run.cases);
    }

    #[test]
    fn the_patterns_take_every_shift_and_each_bit_alone() {
        let found = patterns(16);
        assert_eq!(found.len(), 48);
        for value in [
            0, 0xFFFF, 0x5555, 0xAAAA, 0x3333, 0x6666, 0x0F0F, 0xF0F0, 0x8000,
            0xFFFE,
        ] {
            assert!(found.contains(&value), "{value:#x}");
        }
    }

    /// An 8-bit adder with its carry in, 17 bits, tries every sum; one bit
    /// more, and it pairs the test patterns, a carry in taking 0 and 1.
    #[test]
    fn up_to_17_bits_every_case_beyond_every_pairing_of_the_patterns() {
        let (every, exhaustive, _) = cases(&[8, 8, 1], 0);
        assert!(exhaustive);
        assert_eq!(every.len(), 1 << 17);
        let (paired, exhaustive, count) = cases(&[16, 16, 1], 0);
        assert!(!exhaustive);
        let values = patterns(16).len();
        assert_eq!(
            (paired.len(), count),
            (values * values * 2, values as u64 * values as u64 * 2)
        );
        // All ones plus one carries the length of it.
        assert!(paired.contains(&[0xFFFF, 1, 0]));
        assert!(paired.contains(&[0xFFFF, 0, 1]));
        // Each pair of bits of A and B takes every combination.
        assert!(paired.contains(&[0x5555, 0xAAAA, 0]));
        assert!(paired.contains(&[0x3333, 0x3333, 1]));
    }

    /// A build of one wide input takes every value of each byte too, as
    /// its patterns alone are few; three wide inputs are sampled.
    #[test]
    fn one_wide_input_takes_each_byte_and_three_are_sampled() {
        let (tried, _, count) = cases(&[24], 0);
        assert_eq!(count, patterns(24).len() as u64);
        assert!(tried.contains(&[0xAB_0000, 0, 0]));
        assert!(tried.contains(&[0x00_CD00, 0, 0]));
        // An inverter's control line stays off for the bytes.
        let (tried, _, _) = cases(&[24, 1], 0);
        assert!(tried.contains(&[0x00_EF00, 0, 0]));
        let (tried, _, count) = cases(&[32, 32, 64], 0);
        assert!(tried.len() <= MOST_PAIRINGS);
        assert_eq!(count, tried.len() as u64);
        assert_eq!(tried, cases(&[32, 32, 64], 0).0);
    }
}
