//! How copies of a category's builds are stacked and tested: an adder's
//! chain by their carries, as an incrementer's and a carry out's do, and a
//! gate's each work alone. The stacking itself is the simulator's; see
//! [`crate::simulate::stacking`].

use super::{
    Kind, Test,
    adder::{self, ADD, adder_ports},
};
use crate::{
    interface::{self, Interface},
    schem::Blocks,
    simulate::{
        MAX_STACKED, Report, Run, Stacker, Step, Value,
        bench::{Case, mask, sweep},
        circuit::{Circuit, input_bits},
        stacking::{bit_ways, run_stacked},
    },
    stack,
};

/// How copies of the adder in `data`, a file whose own cases came out
/// right, chain into a wider adder, each taking the carry from the one
/// before; `None` when it is no adder.
pub fn adder(data: &[u8]) -> Option<Stacker<'_>> {
    let blocks = Blocks::read(data).ok()?;
    let mut interface = interface::read(&blocks);
    let ports = adder_ports(&mut interface, &ADD).ok()?;
    let width = input_bits(&interface.inputs[ports.a]);
    // How the copy reads, as a subtractor's, B inverted, so its stack is
    // read alike.
    let variant = Test::Adder
        .check(&blocks, true)
        .map_or_else(|_| adder::Variant::default(), |run| run.adder_variant());
    let carry_in = ports.carry_in.is_some();
    let works = move |step: Step, copies: usize, _| {
        if !carry_in {
            return Err("Missing carry in".to_owned());
        }
        if width * copies > MAX_STACKED {
            return Err(format!("Too wide to simulate: {copies} copies"));
        }
        stacked(data, step, copies, width, variant)
    };
    let not = "No pitch makes copies that add right";
    let ways = (width, bit_ways(&interface, width));
    // A hex adder's copies add digits, its pitch the blocks a digit.
    let place = if interface.inputs[ports.a].signal_strength {
        4
    } else {
        1
    };
    Some(
        Stacker::new(data, Kind::Adder.copying(), ways, works, not)
            .placed(place),
    )
}

/// Stacks `copies` copies every `step` and tests them, cheapest first; the
/// number of cases the stack ran, or why it fails.
fn stacked(
    data: &[u8],
    step: Step,
    copies: usize,
    width: usize,
    variant: adder::Variant,
) -> Result<u64, String> {
    let (stacked, _) =
        stack::stack(data, &[(step.direction(), copies)], stack::Buses::own())
            .map_err(|err| format!("Copies don't fit together: {err:#}"))?;
    let blocks = Blocks::read(&stacked).map_err(|err| err.to_string())?;
    let mut interface = interface::read(&blocks);
    let carries_in = interface
        .inputs
        .iter()
        .filter(|port| port.control())
        .count();
    if carries_in > 1 {
        return Err("Carry doesn't pass between copies".to_owned());
    }
    let bench = adder::adder(&mut interface)
        .map_err(|err| format!("{copies} copies don't make one adder: {err}"))?
        .bench;
    // Its seams read as the copy does, as a subtractor's, B inverted.
    let bits = copies * width;
    let widths = bench.widths(&interface);
    if widths[..2] != [bits, bits] {
        return Err(format!(
            "Stacked copies: expected A and B of {bits} bits from {copies} \
             copies, found {} and {}",
            widths[0], widths[1]
        ));
    }
    // Loading it settles it, so one that never settles stops here.
    Circuit::new(&blocks, &interface).map_err(|err| err.to_string())?;
    let seams = seam_cases(bits, width, widths.len() == 3);
    let sum = |case: &Case| variant.apply(case, bits);
    let seam = sweep(&blocks, &interface, &bench, &seams, None, sum)
        .map_err(|err| err.to_string())?;
    if let Some(wrong) = seam.examples.first() {
        return Err(format!(
            "Stacked copies: expected the carry to pass between them, found \
             A={} B={} carry in={} → {}, expected {}",
            wrong.inputs[0],
            wrong.inputs[1],
            wrong.inputs.get(2).copied().unwrap_or(0),
            joined(&wrong.got, bits),
            joined(&wrong.expected, bits),
        ));
    }
    let run = Test::Adder
        .check(&blocks, false)
        .map_err(|err| err.to_string())?;
    if run.wrong > 0 {
        return Err(format!(
            "{} of {} cases wrong with {copies} copies{}",
            run.wrong,
            run.cases,
            wrong_copies(&run, copies)
                .map(|which| format!(": {which}"))
                .unwrap_or_default()
        ));
    }
    Ok(run.cases)
}

/// A stack's result from its outputs' values, the sum below its carry out.
fn joined(values: &[Value], bits: usize) -> Value {
    values[0] | values.get(1).copied().unwrap_or(0) << bits
}

/// Sums whose carry crosses each seam between copies, `width` bits apart:
/// all ones below it plus one, and its lowest bits each doubled, with
/// carry in each way; and none and all ones plus one across the whole.
fn seam_cases(bits: usize, width: usize, carry_in: bool) -> Vec<Case> {
    let carries: &[Value] = if carry_in { &[0, 1] } else { &[0] };
    let mut cases = vec![[0, 0, 0], [mask(bits), 1, 0]];
    for seam in (width..bits).step_by(width) {
        let below = 1 << (seam - 1);
        for &carry in carries {
            cases.push([mask(seam), 1 - carry, carry]);
            cases.push([below, below, carry]);
        }
    }
    cases
}

/// How copies of the incrementer, decrementer, or carry out in `data`
/// chain into a wider one under `test`: each copy's carry out, landing on
/// the next's control line, takes its place, as an adder's carry does. One
/// with no carry out keeps every copy's own line, so none does.
pub(super) fn chained(data: &[u8], test: Test) -> Option<Stacker<'_>> {
    let blocks = Blocks::read(data).ok()?;
    let interface = interface::read(&blocks);
    let width = interface.inputs.first().map_or(0, |a| a.bits.len());
    let works = move |step: Step, copies: usize, buses| {
        run_stacked(data, (step, copies), buses, |blocks| {
            // Copies that overlap may read as a bus wider than any test, so
            // only a stack of the bits its copies add is run.
            let stacked = interface::read(blocks);
            let wide = |port: &interface::Port| port.bits.len() > MAX_STACKED;
            let a = stacked.inputs.first().map_or(0, |a| a.bits.len());
            if a != width * copies || stacked.inputs.iter().any(wide) {
                return Err(format!(
                    "Expected A width {} from {copies} copies, found {a}",
                    width * copies
                ));
            }
            match test.run(blocks) {
                Report::Ran(run) if run.wrong == 0 => Ok(run.cases),
                Report::Ran(run) => Err(format!(
                    "{} of {} cases wrong with {copies} copies{}",
                    run.wrong,
                    run.cases,
                    wrong_copies(&run, copies)
                        .map(|which| format!(": {which}"))
                        .unwrap_or_default()
                )),
                Report::Skipped { reason } | Report::Broken { reason } => {
                    Err(reason)
                }
            }
        })
    };
    let not = "No pitch makes copies whose carries chain";
    let ways = (width, bit_ways(&interface, width));
    Some(Stacker::new(data, test.kind().copying(), ways, works, not))
}

/// How copies of the build in `data`, a gate or another whose bits each
/// work alone, stack into more bits: a stack works when every case of
/// `test`, the wider build's, comes out right and its A, the input `a`
/// finds, has every copy's bits, no more than [`MAX_STACKED`] of them.
/// Copies of an inverter share its control line, as its category's group
/// says. `None` when `a` finds no A in the build itself, else why not,
/// which a stack whose lines `a` can't read says; `not` says why
/// none stacks.
pub(super) fn bitwise<'a>(
    data: &'a [u8],
    test: Test,
    a: impl Fn(&Interface) -> anyhow::Result<usize> + Copy + 'a,
    not: &str,
) -> Option<Stacker<'a>> {
    let blocks = Blocks::read(data).ok()?;
    let interface = interface::read(&blocks);
    let width = interface.inputs[a(&interface).ok()?].bits.len();
    let works = move |step: Step, copies: usize, buses| {
        run_stacked(data, (step, copies), buses, |blocks| {
            if width * copies > MAX_STACKED {
                return Err(format!("Too wide to simulate: {copies} copies"));
            }
            let interface = interface::read(blocks);
            let a = a(&interface)
                .map_err(|why| format!("{why}, from {copies} copies"))?;
            match test.run(blocks) {
                Report::Ran(run)
                    if run.wrong == 0
                        && interface.inputs[a].bits.len() == width * copies =>
                {
                    Ok(run.cases)
                }
                Report::Ran(run) if run.wrong > 0 => Err(format!(
                    "{} of {} cases wrong with {copies} copies{}",
                    run.wrong,
                    run.cases,
                    wrong_copies(&run, copies)
                        .map(|which| format!(": {which}"))
                        .unwrap_or_default()
                )),
                Report::Ran(_) => Err(format!(
                    "Expected A width {} from {copies} copies",
                    width * copies
                )),
                Report::Skipped { reason } | Report::Broken { reason } => {
                    Err(reason)
                }
            }
        })
    };
    let ways = (width, bit_ways(&interface, width));
    Some(Stacker::new(data, test.kind().copying(), ways, works, not))
}

/// Which of `copies` gave a wrong bit in `run`, numbered from its lowest
/// bits, as `copies 2 to 5 wrong`: one whose copies are wrong past the
/// first points at each copy upsetting the next. A line no copy has its
/// own share of, as a chain's carry out, counts for none. `None` when no
/// copy's bit is counted wrong.
fn wrong_copies(run: &Run, copies: usize) -> Option<String> {
    let mut wrong = vec![false; copies];
    let mut counts = run.bit_counts.iter();
    for output in &run.outputs {
        // A line no copy has its own share of, as a chain's carry out,
        // says nothing of which copy went wrong.
        let shared = output.bits % copies != 0;
        let each = (output.bits / copies).max(1);
        for bit in 0..output.bits {
            if counts.next()?.wrong > 0 && !shared {
                wrong[bit / each] = true;
            }
        }
    }
    let which: Vec<usize> = (1..=copies).filter(|&c| wrong[c - 1]).collect();
    match which.as_slice() {
        [] => None,
        all if all.len() == copies => Some("every copy wrong".to_owned()),
        [one] => {
            Some(format!("copy {one} wrong, counting from the lowest bits"))
        }
        [first, .., last] if last - first + 1 == which.len() => Some(format!(
            "copies {first} to {last} wrong, counting from the lowest bits"
        )),
        some => {
            let (last, rest) = some.split_last()?;
            let rest: Vec<String> = rest.iter().map(usize::to_string).collect();
            Some(format!(
                "copies {} and {last} wrong, counting from the lowest bits",
                rest.join(", ")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulate::{BitCount, Signal};

    /// A run of `outputs`, each its name and width, whose bits, lowest
    /// first, output by output, were wrong where `wrong` is set.
    fn run_of(outputs: &[(&str, usize)], wrong: &[bool]) -> Run {
        let mut run: Run = serde_json::from_value(serde_json::json!({
            "pattern": "", "cases": 8, "exhaustive": true, "patterns": 0,
            "wrong": 1, "inputs": [], "outputs": [], "wrong_bits": [],
            "examples": [], "hint": null
        }))
        .expect("a run");
        run.outputs = outputs
            .iter()
            .map(|&(name, bits)| Signal {
                name: name.to_owned(),
                bits,
            })
            .collect();
        run.bit_counts = wrong
            .iter()
            .map(|&w| BitCount {
                name: String::new(),
                wrong: u64::from(w),
                got_on: 0,
                expected_on: 0,
            })
            .collect();
        run
    }

    #[test]
    fn wrong_copies_names_them_from_the_lowest_bits() {
        // Five 1-bit copies, two outputs each a bit a copy: copy 1 right,
        // the rest wrong in the sum.
        let sum = [false, true, true, true, true];
        let run =
            run_of(&[("sum", 5), ("carry", 5)], &[sum, [false; 5]].concat());
        assert_eq!(
            wrong_copies(&run, 5).as_deref(),
            Some("copies 2 to 5 wrong, counting from the lowest bits")
        );
        let run = run_of(&[("sum", 4)], &[false, false, true, false]);
        assert_eq!(
            wrong_copies(&run, 2).as_deref(),
            Some("copy 2 wrong, counting from the lowest bits")
        );
        let run = run_of(&[("sum", 3)], &[true, false, true]);
        assert_eq!(
            wrong_copies(&run, 3).as_deref(),
            Some("copies 1 and 3 wrong, counting from the lowest bits")
        );
        let run = run_of(&[("sum", 2)], &[true, true]);
        assert_eq!(wrong_copies(&run, 2).as_deref(), Some("every copy wrong"));
    }

    #[test]
    fn a_chains_carry_out_names_no_copy() {
        // Two 2-bit copies chained: a 4-bit sum and one carry out, wrong
        // only in the carry out.
        let run = run_of(
            &[("sum", 4), ("carry out", 1)],
            &[false, false, false, false, true],
        );
        assert_eq!(wrong_copies(&run, 2), None);
        let run = run_of(
            &[("sum", 4), ("carry out", 1)],
            &[false, false, true, false, true],
        );
        assert_eq!(
            wrong_copies(&run, 2).as_deref(),
            Some("copy 2 wrong, counting from the lowest bits")
        );
    }
    use crate::{
        ingest::{
            prepare::{self, Purpose},
            publish,
        },
        simulate::stacking::Way,
        stack::PITCHES,
    };

    /// The 1-wide inverted monostable, as an upload standardizes it.
    fn one_wide() -> Vec<u8> {
        let raw = std::fs::read("tests/fixtures/monostable-3-inverted.schem")
            .unwrap();
        let raw = crate::recognize::colours::with_colour_roles(&raw).unwrap();
        prepare::prepare_for(&raw, Purpose::Standard { keep_paste: false })
            .unwrap()
            .data
    }

    /// Copies of a build 1 wide, 2 apart, a block of air between each,
    /// are tested as its group asks: as cells, they cannot meet, so they
    /// are taken to stack with no stack built or run; chained, as an
    /// adder's, or sharing lines, as an inverter's, they must reach across
    /// the air, so they are tested as any copies are. Farther apart, cells
    /// still stack untested, and a chain's copies are separate builds.
    #[test]
    fn only_cells_with_air_between_stack_untested() {
        let data = one_wide();
        let tested = std::cell::Cell::new(0);
        let stacker = |kind| {
            let works = |_: Step, _: usize, _| {
                tested.set(tested.get() + 1);
                Err("tested".to_owned())
            };
            Stacker::new(
                &data,
                Kind::copying(kind),
                (1, vec![Way::West]),
                works,
                "none",
            )
        };
        let two = Step::new(2, 0);
        let found = stacker(Kind::Monostable).at(two, 9);
        assert_eq!(found.map(|(step, cases)| (step.west, cases)), Ok((2, 0)));
        assert_eq!(tested.get(), 0);
        for kind in [Kind::Adder, Kind::Inverter] {
            let found = stacker(kind).at(two, 9);
            assert_eq!(found, Err("tested".to_owned()), "{kind:?}");
        }
        assert!(tested.get() > 0);
        // Copies 1 apart touch, so cells are tested as ever.
        tested.set(0);
        let one = stacker(Kind::Monostable).at(Step::new(1, 0), 9);
        assert!(one.is_err() && tested.get() > 0, "{one:?}");
        // Cells farther apart stack untested; a chain's are no stack.
        tested.set(0);
        let four = Step::new(4, 0);
        let found = stacker(Kind::Monostable).at(four, 9);
        assert_eq!(found.map(|(_, cases)| cases), Ok(0));
        let chain = stacker(Kind::Adder).at(four, 9);
        assert!(chain.is_err_and(|why| why.contains("air")));
        assert_eq!(tested.get(), 0);
    }

    /// Only the adder test's builds' copies are tried end to end, from the
    /// narrowest the box rule's box cuts the core to: the 1-bit ripple
    /// adder's core is 6 wide, but copies 5 west repeat its east layer
    /// over the copy before's west one, so it is tried 5 to 9 west, its
    /// whole width, after the classes; a gate the same shape only at the
    /// classes.
    #[test]
    fn only_adders_are_tried_end_to_end() {
        let raw = std::fs::read("tests/fixtures/rca-1-5-wide.schem").unwrap();
        let data = publish::with_roles(&raw, "adder").unwrap();
        let works = |_: Step, _: usize, _| Err("untried".to_owned());
        let steps = |kind| {
            Stacker::new(
                &data,
                Kind::copying(kind),
                (1, vec![Way::West]),
                works,
                "none",
            )
            .steps(Way::West)
        };
        for kind in [Kind::Adder, Kind::Subtractor, Kind::HexAdder] {
            assert_eq!(steps(kind), [1, 2, 4, 5, 6, 7, 8, 9], "{kind:?}");
        }
        for kind in [Kind::XorGate, Kind::Incrementer, Kind::Monostable] {
            assert_eq!(steps(kind), PITCHES, "{kind:?}");
        }
    }
}
