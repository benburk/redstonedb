//! Recognizing a build: the file made simulatable, inspected, and tried
//! as each standard category in turn until one holds, by matching where
//! matching reads the kind and by its probe where not, each judged by the
//! kind's own test, its signs taken out but those the test reads; and,
//! when none holds, the fault to show and the file carrying the closest
//! try's roles, its signs taken out as that kind's are.

use super::{
    Recognition,
    binary::binary,
    cleanup::{shaped, unlabelled},
    probe::Fault,
    shape::Shape,
    subject::Subject,
};
use crate::{
    category::{Kind, Probe, Test},
    interface::{
        inspect,
        problem::{Problem, Rule},
    },
    schem::{
        Blocks,
        lines::{self, Roles},
    },
    simulate,
    standard::orient,
};

/// The file in `data` inspected and, if nothing is wrong with its inputs
/// and outputs, probed as each kind probing tries in turn.
pub fn recognize(data: &[u8]) -> anyhow::Result<Recognition> {
    recognize_as(data, None)
}

/// As `recognize`, probing only as the category named `meant`, when
/// given. Probed as each and recognized as none, its fault is as
/// `fault_of` chooses. Its inputs and outputs are as
/// [`inspect::inspect`] finds them, colour playing no part.
pub fn recognize_as(
    data: &[u8],
    meant: Option<&str>,
) -> anyhow::Result<Recognition> {
    recognize_watched(data, meant, &mut |_, _| {})
}

/// The file in `data`, a stored build of the category named `category`,
/// carrying the roles probing it again finds, and whether it was found as
/// it: those of the reading found, or, found as none, of the nearest
/// reading whose test ran and got cases wrong, so its fault is told on the
/// lines it has, as an upload's is. `None` when no reading's test ran, its
/// roles best kept as they are.
pub fn reprobe(
    data: &[u8],
    category: &str,
) -> anyhow::Result<Option<(Vec<u8>, bool)>> {
    let recognition = recognize_as(data, Some(category))?;
    let found = recognition.found.is_some();
    // Found as none, its file is the nearest reading's, or else `data`.
    Ok(
        (found || recognition.file != data)
            .then_some((recognition.file, found)),
    )
}

/// As [`recognize_as`], telling `trying` each kind as it is probed, with
/// how many of the kinds probing tries came before it; see
/// [`Kind::probed`].
pub fn recognize_watched(
    data: &[u8],
    meant: Option<&str>,
    trying: &mut dyn FnMut(Kind, usize),
) -> anyhow::Result<Recognition> {
    recognize_laid(data, meant, trying, true)
}

/// The build `subject` recognized with its comparator inputs read as bits
/// rather than hex digits, see [`binary`], as the category named `meant`,
/// when given; `None` when it is none so either, or when one of `faults`, its
/// tries with them as digits, came near enough that it is a build of digits
/// gone wrong: such a one may still do something plainer with bits, as a hex
/// adder dropping a carry ORs them.
fn as_bits(
    subject: &Subject,
    meant: Option<&str>,
    faults: &[(Kind, Fault)],
    trying: &mut dyn FnMut(Kind, usize),
) -> anyhow::Result<Option<Recognition>> {
    if faults
        .iter()
        .any(|(kind, fault)| kind.digit_inputs() && fault.near().is_some())
    {
        return Ok(None);
    }
    let kind = meant.and_then(probed_kind);
    binary(&subject.blocks, &subject.report, kind, |signed| {
        laid(signed, meant, trying, true)
    })
}

/// The kind a build meant as the category named `meant` is probed as: its
/// own, or another's, as a subtractor is the adder it is, its B
/// subtracted; `None` for one never probed, a category off the list.
fn probed_kind(meant: &str) -> Option<Kind> {
    Kind::named(meant).map(Kind::probed_as)
}

/// As [`recognize_watched`]. With `reorient`, a build whose closest try
/// got cases wrong is probed as that kind again laid the standard way, as
/// [`orient::orient`] lays it for publishing and the guess and the
/// simulation read it: one whose lowest bits sit at its west end reads
/// its buses the wrong way round as it lies, to a kind whose probe reads
/// them only as they lie, as a hex to binary converter's does. Matching
/// tries every bus both ways round itself, and marks the order it finds.
///
/// A build that is none so, its comparator inputs taken for hex digits, is
/// tried with them as bits, see [`as_bits`].
///
/// It runs within the time the site gives a build, see
/// [`simulate::budget::limited`]: once that runs out, it is recognized as
/// none, saying so.
fn recognize_laid(
    data: &[u8],
    meant: Option<&str>,
    trying: &mut dyn FnMut(Kind, usize),
    reorient: bool,
) -> anyhow::Result<Recognition> {
    match simulate::budget::limited(|| laid(data, meant, trying, reorient)) {
        Err(err) if simulate::budget::ran_out(&err) => Ok(Recognition {
            file: shaped(&lines::without(data)?),
            found: None,
            read: false,
            problems: vec![Problem::said(Rule::TookTooLong, err.to_string())],
            lines: inspect::inspect(&Blocks::read(data)?).summary(),
        }),
        recognized => recognized,
    }
}

/// As [`recognize_laid`], however long it takes.
fn laid(
    data: &[u8],
    meant: Option<&str>,
    trying: &mut dyn FnMut(Kind, usize),
    reorient: bool,
) -> anyhow::Result<Recognition> {
    let named = meant;
    let meant: Option<Option<Kind>> = named.map(probed_kind);
    let subject = Subject::of(data)?;
    let mut problems = subject.problems()?;
    if !problems.is_empty() {
        return Ok(subject.unrecognized(problems));
    }
    // A build whose lines no kind takes is none, nothing simulated. One
    // meant as a kind is probed as it all the same, for that kind's own
    // reason it isn't one.
    let shape = Shape::of(&subject.report);
    let fits = |&(kind, how, test): &(Kind, Probe, Test)| match meant {
        Some(meant) => meant == Some(kind),
        None => shape.could_be(kind, how, test),
    };
    if meant.is_none() && !Kind::probed().iter().any(fits) {
        if reorient && let Some(found) = as_bits(&subject, None, &[], trying)? {
            return Ok(found);
        }
        problems.push(Problem::said(
            Rule::Lines,
            format!(
                "Lines: no category takes them. {}",
                subject.report.summary()
            ),
        ));
        return Ok(subject.unrecognized(problems));
    }
    // Each kind probing tries in turn whose lines fit, or only the one
    // meant, its fault kept when it isn't one.
    let mut faults: Vec<(Kind, Fault)> = Vec::new();
    for (i, probed) in Kind::probed().iter().enumerate() {
        let &(kind, how, test) = probed;
        if !fits(probed) {
            continue;
        }
        trying(kind, i);
        match subject.probe(kind, how, test, false, subject.order())? {
            Ok((_, file, _)) if leaves_digits(&subject.report, &file) => {
                faults.push((kind, Fault::Unfit(LEAVES_DIGITS.to_owned())));
            }
            Ok(found) => return Ok(subject.accept(kind, found)),
            Err(fault) => faults.push((kind, fault)),
        }
    }
    // Meant as a kind never probed, it is none read loosely either.
    let any = meant != Some(None);
    if reorient
        && any
        && let Some((kind, found)) =
            subject.loose(meant.flatten(), &mut faults)?
    {
        return Ok(subject.accept(kind, found));
    }
    // Meant as a kind never probed, nothing was, so there is no fault.
    let fault =
        fault_of(&subject.blocks, &subject.report, meant.flatten(), &faults);
    // Laid as the roles of the try that came nearest have it read.
    let nearest = faults
        .iter()
        .find(|(_, f)| fault.is_some_and(|fault| std::ptr::eq(f, fault)))
        .and_then(|(kind, fault)| Some((*kind, fault.file()?)));
    if reorient && let Some((kind, file)) = nearest {
        let (laid, turn) = orient::orient(file)?;
        if !turn.is_none() {
            let again =
                recognize_laid(&laid, Some(kind.name()), trying, false)?;
            if again.found.is_some() {
                return Ok(again);
            }
        }
    }
    if reorient
        && any
        && let Some((found, file)) = subject.unaligned(meant.flatten())?
    {
        let reading = (found.data_inputs(), file, found.found());
        return Ok(subject.accept(found.kind, reading));
    }
    if reorient
        && any
        && let Some(found) = as_bits(&subject, named, &faults, trying)?
    {
        return Ok(found);
    }
    // Its lines fitting none of the kinds whose fault would be shown, the
    // first other try that ran is, else the first other's.
    let shown = fault.or_else(|| {
        let ran = |(_, fault): &&(Kind, Fault)| fault.ran();
        faults.iter().find(ran).or(faults.first()).map(|(_, f)| f)
    });
    // A try that never got as far as a reason has nothing to say.
    problems.extend(
        shown
            .map(Fault::problem)
            .filter(|problem| !problem.message.is_empty()),
    );
    // The file with the roles of the try whose fault is shown, when it ran,
    // less its signs as a build found as that kind is, its lines read as
    // the kind's; else, as `unrecognized` gives it, those of its shape.
    let closest = faults
        .iter()
        .find(|(_, f)| shown.is_some_and(|shown| std::ptr::eq(f, shown)))
        .and_then(|(kind, fault)| Some((*kind, fault.file()?)));
    let unrecognized = subject.unrecognized(problems);
    Ok(match closest {
        Some((kind, closest)) => Recognition {
            file: unlabelled(kind, closest)?,
            read: true,
            ..unrecognized
        },
        None => unrecognized,
    })
}

/// Why a reading that leaves a digit input out is none; see
/// [`leaves_digits`].
const LEAVES_DIGITS: &str = "Digit inputs: unused";

/// Whether the roles `file` carries, a probe's reading, leave out a digit
/// input `report` found: one that uses none of them, as a one-bit
/// popcount reading a hex adder's carry lever as its input, is not what
/// the build is.
fn leaves_digits(report: &inspect::Report, file: &[u8]) -> bool {
    let Ok(blocks) = Blocks::read(file) else {
        return false;
    };
    let Some(roles) = blocks.roles.as_ref() else {
        return false;
    };
    report
        .digits
        .iter()
        .flat_map(|run| &run.bits)
        .any(|&pos| roles.get(pos).is_none())
}

/// The roles of the lines of the build in `data`, kept as built and meant as
/// a `kind`, as probing as that kind finds them: its inputs and outputs read
/// whatever faults the conventions find in them, and its lines laid out
/// loosely, as only its test says which is which; of a try that got cases
/// wrong, the closest. Of two operands its test passes either way round, A is
/// as [`super::order::Order`] says. `None` when no try's test ran, as for a
/// kind never probed.
pub fn kept_roles(data: &[u8], kind: Kind) -> anyhow::Result<Option<Roles>> {
    let kind = kind.probed_as();
    let probed = Kind::probed();
    let Some(&(kind, how, test)) = probed.iter().find(|(k, ..)| *k == kind)
    else {
        return Ok(None);
    };
    let subject = Subject::of(data)?;
    let probed = subject.probe(kind, how, test, true, subject.order())?;
    let file = match probed {
        Ok((_, file, _)) => file,
        Err(fault) => match fault.file() {
            Some(file) => file.to_vec(),
            None => return Ok(None),
        },
    };
    lines::of(&file)
}

/// Of the `faults` probing found as each kind it tried, the one to show:
/// the one it is meant as, if any; else, of any kind, the try whose test
/// ran and got the smallest share of its cases wrong, when it got at least
/// a quarter right, its lines read surely enough as that kind's, as an
/// incrementer's are by an incrementer that carries wrong, the earlier on
/// a tie, as a build so read is kept as that kind, unless it has a
/// button; else, of the kinds
/// below, one whose test ran and got cases
/// wrong, as nearest to holding, over those that could not run, but for
/// one that got nine in ten of them or more wrong, which read the build as
/// something it plainly isn't, as a multiplier's try does a register whose
/// writes are buttons. Of either
/// kind, the hex adder's or else the hex-to-binary converter's, the hex
/// input spread's, or the hex max's when it has signal-strength inputs;
/// the decoder's when it has one input line; the register's when it has
/// a button, which a sequential multiplier's lines are and a register's
/// writes were, so it is told its writes are levers; the ALU's when it has
/// more than one lone lever, its control lines; else the adder's.
fn fault_of<'f>(
    blocks: &Blocks,
    report: &inspect::Report,
    meant: Option<Kind>,
    faults: &'f [(Kind, Fault)],
) -> Option<&'f Fault> {
    let of = |kind: Kind| {
        faults
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, fault)| fault)
    };
    if let Some(kind) = meant {
        return of(kind);
    }
    let buttons = blocks.switches().iter().any(|switch| switch.button);
    let mut nearest: Option<(&Fault, (u64, u64))> = None;
    for (_, fault) in faults {
        let Some((wrong, cases)) = fault.near() else {
            continue;
        };
        let nearer = nearest.is_none_or(|(_, (w, c))| {
            u128::from(wrong) * u128::from(c)
                < u128::from(w) * u128::from(cases)
        });
        if nearer {
            nearest = Some((fault, (wrong, cases)));
        }
    }
    // A build with a button is told its writes must be levers, below.
    if let (Some((fault, _)), false) = (nearest, buttons) {
        return Some(fault);
    }
    let lone = report
        .inputs
        .iter()
        .filter(|run| run.bits.len() == 1)
        .count();
    let order: &[Kind] = match () {
        () if !report.digits.is_empty() => &[
            Kind::HexAdder,
            Kind::HexToBinary,
            Kind::HexInputSpread,
            Kind::HexMax,
            Kind::Adder,
        ],
        () if report.inputs.len() == 1 => {
            &[Kind::Decoder, Kind::Adder, Kind::Register]
        }
        () if buttons => {
            &[Kind::Register, Kind::Multiplier, Kind::Adder, Kind::Alu]
        }
        () if lone > 1 => &[Kind::Alu, Kind::Adder, Kind::Register],
        () => &[Kind::Adder, Kind::Register, Kind::Alu],
    };
    let candidates: Vec<&Fault> = order.iter().filter_map(|&k| of(k)).collect();
    let near = |fault: &&&Fault| match fault {
        Fault::Wrong { wrong, cases, .. } => {
            u128::from(*wrong) * 10 < u128::from(*cases) * 9
        }
        _ => false,
    };
    candidates.iter().find(near).or(candidates.first()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        recognize::{cleanup::SOLID, fixtures::uncoloured},
        schem::{self, Pos, lines::Role},
    };
    use std::collections::BTreeMap;

    // unnecessarymb's c76a75ab75bc3827c8f387f9985024f4 with glass
    // under the climbing dust's neighbour so the next slice leaves it open.
    #[test]
    fn stacking_distinguishes_carry_from_the_two_strength_inputs() {
        let raw = std::fs::read("tests/fixtures/rca-1-strength-inputs.schem")
            .unwrap();
        let data = crate::standard::standardize::standardize(&raw).unwrap();
        let found = recognize(&data).unwrap();
        assert!(found.found.is_some());
        let roles = lines::of(&found.file).unwrap().unwrap();
        assert_eq!(roles.get([1, 1, 1]), Some(Role::Control));
        let (laid, _) = orient::orient(&found.file).unwrap();
        let directions = Test::Adder.stacking(&laid).unwrap().directions();
        assert!(directions.iter().any(|d| d.up == 2 && d.west == 0));
    }

    #[test]
    fn a_blocked_dust_step_still_prevents_stacking() {
        let raw = std::fs::read("tests/fixtures/rca-1-strength-inputs.schem")
            .unwrap();
        let solid = BTreeMap::from([([2, 0, 6], SOLID.to_owned())]);
        let data = schem::edit(&raw, &solid).unwrap();
        let found = recognize(&data).unwrap();
        assert!(found.found.is_some());
        let (laid, _) = orient::orient(&found.file).unwrap();
        assert!(Test::Adder.stacking(&laid).unwrap().directions().is_empty());
    }

    /// A multiplier of the low byte whose A's top bit is wired wrong, its
    /// calculate a wooden button: the register's try can't run, as it has a
    /// button, but the multiplier's runs, so its fault is the one shown,
    /// with the file carrying the roles the multiplier's try gave it.
    #[test]
    fn a_try_that_ran_is_shown_over_one_that_could_not() {
        let data =
            std::fs::read("tests/fixtures/mult-8-low-byte-top-bit-wrong.schem")
                .unwrap();
        let found = recognize(&data).unwrap();
        assert_eq!(found.found, None);
        assert_eq!(
            found.problems,
            [Problem::said(
                Rule::WrongCases,
                "29 of 121 cases wrong: A=128 B=0 → output=0b11111111, \
                 expected 0b00000000"
            )]
        );
        let width = crate::ingest::results::derived_width(
            "multiplier",
            true,
            &found.file,
        );
        assert_eq!(width.unwrap(), Some(8));
    }

    /// `data` with the lever on the block at `block` moved to hang under
    /// it, as a ceiling lever, the box grown to hold it.
    fn lever_under(data: &[u8], block: Pos) -> Vec<u8> {
        let blocks = Blocks::read(data).unwrap();
        let switch = blocks
            .switches()
            .into_iter()
            .find(|s| s.block == block)
            .unwrap();
        let under = schem::step(block, schem::Direction::Down);
        assert_eq!(schem::short(blocks.get(under)), "air");
        let changes = [
            (switch.pos, "minecraft:air".to_owned()),
            (
                under,
                "minecraft:lever[face=ceiling,facing=north,powered=false]"
                    .to_owned(),
            ),
        ]
        .into_iter()
        .collect();
        schem::edit_grown(data, &changes).unwrap().0
    }

    /// A carry in whose lever hangs under its block is a carry in all the
    /// same, a control line a lever always drives, so the adder is found;
    /// an operand's lever there is a fault, as no bus could drive it.
    #[test]
    fn a_lever_under_its_block_is_a_fault_only_on_a_data_input() {
        let data =
            std::fs::read("tests/fixtures/cca-8-repeater-out.schem").unwrap();
        let report = inspect::inspect(&Blocks::read(&data).unwrap());
        let lone = |len: usize| {
            report
                .inputs
                .iter()
                .find(|run| run.bits.len() == len)
                .unwrap()
                .bits[0]
        };
        let carry_in = lever_under(&data, lone(1));
        let found = recognize(&carry_in).unwrap();
        assert!(
            found
                .found
                .as_deref()
                .is_some_and(|f| f.contains("carry in")),
            "{:?} {:?}",
            found.found,
            found.problems
        );
        let operand = recognize(&lever_under(&data, lone(8))).unwrap();
        assert_eq!(operand.found, None);
        let rules: Vec<Rule> =
            operand.problems.iter().map(|p| p.rule).collect();
        assert_eq!(
            rules,
            [Rule::DataSwitchOnTopOrBottom],
            "{:?}",
            operand.problems
        );
    }

    /// A 1-bit XNOR of wool, one input carried up through dust on its block,
    /// and a lone block holding up a repeater that powers a block: the dust
    /// is wiring, as on any input, and the block under the repeater no
    /// output, so its one output is read and it is found an XNOR.
    #[test]
    fn dust_on_an_input_and_a_repeater_powering_a_block_are_wiring() {
        let data = std::fs::read("tests/fixtures/xnor-1-wool.schem").unwrap();
        let found = recognize(&data).unwrap();
        assert!(
            found
                .found
                .as_deref()
                .is_some_and(|f| f.contains("A xnor B")),
            "{:?} {:?}",
            found.found,
            found.problems
        );
    }

    /// A 1-bit XOR gate, its two levers side by side read as one run, is
    /// found as a gate, not as a 1-bit adder without a carry.
    #[test]
    fn an_xor_gate_is_found_as_a_gate() {
        // Raw, with blocks the simulator doesn't model until they are
        // standardized.
        let raw = std::fs::read("tests/fixtures/xor-1.schem").unwrap();
        let standard = crate::standard::standardize::standardize(&raw).unwrap();
        let found = recognize(&standard).unwrap();
        assert!(
            found
                .found
                .as_deref()
                .is_some_and(|f| f.starts_with("an XOR gate")),
            "{:?} {:?}",
            found.found,
            found.problems
        );
    }

    /// A recognized build's signs are all taken out, the site naming its
    /// lines itself: one naming a role, as `carry in` does, and one saying
    /// more, as a carry out's strength.
    #[test]
    fn a_recognized_builds_signs_are_taken_out() {
        let found = recognize(&uncoloured("diag-3t-cca")).unwrap();
        assert!(found.found.is_some(), "{:?}", found.problems);
        let blocks = Blocks::read(&found.file).unwrap();
        assert!(blocks.signs.is_empty(), "{:?}", blocks.signs);
    }

    /// A sign marking a bus's least significant bit stays when the rest
    /// go, as an adder whose low bits sit at the top is read by it.
    #[test]
    fn a_sign_ordering_a_bus_stays() {
        let raw =
            std::fs::read("tests/fixtures/adder-8-lsb-top.schem").unwrap();
        let before = Blocks::read(&raw).unwrap().signs.len();
        let file = unlabelled(Kind::Adder, &raw).unwrap();
        let signs = Blocks::read(&file).unwrap().signs;
        assert!(!signs.is_empty() && signs.len() < before, "{signs:?}");
        for lines in signs.values() {
            assert!(lines.iter().any(|line| line.trim() == "lsb"), "{lines:?}");
        }
    }

    /// A trapdoor, hung on a build to show an output flipping, plays no
    /// part in it: the build is recognized with it, and preparing the file
    /// takes it out, recognized or not.
    #[test]
    fn a_trapdoor_is_taken_out() {
        let data = uncoloured("diag-3t-cca");
        let blocks = Blocks::read(&data).unwrap();
        let [x, y, z] = blocks.size;
        let spot = (0..x)
            .flat_map(|x| {
                (0..y).flat_map(move |y| (0..z).map(move |z| [x, y, z]))
            })
            .find(|&pos| blocks.get(pos) == schem::AIR)
            .expect("a build has some air");
        let changes = BTreeMap::from([(
            spot,
            "minecraft:iron_trapdoor[facing=east,half=top,open=false,powered=false,waterlogged=false]"
                .to_owned(),
        )]);
        let with = crate::schem::edit(&data, &changes).unwrap();
        let found = recognize(&with).unwrap();
        assert!(found.found.is_some(), "{:?}", found.problems);
        let kept = crate::ingest::prepare::prepare_for(
            &with,
            crate::ingest::prepare::Purpose::AS_BUILT,
        )
        .unwrap()
        .blocks;
        assert!(
            !kept.iter().any(|(_, state)| state.contains("trapdoor")),
            "its trapdoor is taken out"
        );
    }

    /// An ALU keeps the signs on its control lines, which name the
    /// operations each chooses, and loses the rest.
    #[test]
    fn an_alu_keeps_the_signs_on_its_control_lines() {
        let found = recognize(&uncoloured("alu-8-and-xor")).unwrap();
        assert!(found.found.is_some(), "{:?}", found.problems);
        let blocks = Blocks::read(&found.file).unwrap();
        assert!(!blocks.signs.is_empty(), "its operations stay named");
        let roles = blocks.roles.as_ref().unwrap();
        for &pos in blocks.signs.keys() {
            let role = blocks.sign_block(pos).and_then(|b| roles.get(b));
            assert!(
                matches!(role, Some(Role::Control | Role::Status)),
                "a sign off a control or status line stays at {pos:?}"
            );
        }
        // Its status lines keep their names, which its test finds them by.
        let interface = crate::interface::read(&blocks);
        let statuses: Vec<&str> = interface
            .outputs
            .iter()
            .filter(|port| port.role == Some(Role::Status))
            .map(|port| port.name.as_str())
            .collect();
        assert!(
            statuses.iter().all(|name| !name.starts_with("unnamed")),
            "{statuses:?}"
        );
    }

    /// The owner's 8-bit carry-cancel adder reworked to give every output
    /// out through a repeater is recognized as the adder it is with those
    /// outputs alone.
    #[test]
    #[ignore = "probes a whole build"]
    fn a_carry_cancel_adder_with_repeater_outputs_probes_as_an_adder() {
        let data =
            std::fs::read("tests/fixtures/cca-8-repeater-out.schem").unwrap();
        let recognition = recognize_as(&data, Some("adder")).unwrap();
        assert!(recognition.found.is_some(), "{:?}", recognition.problems);
    }

    /// A 24-bit multiplier whose product lights lamps, which the rule for
    /// outputs doesn't read, with a stray comparator at each end of a
    /// column: two buses of levers and a hex digit in, one bit out, lines no
    /// kind takes, so it is none before anything is simulated.
    #[test]
    fn a_build_whose_lines_no_kind_takes_is_none_at_once() {
        let data =
            std::fs::read("tests/fixtures/mult-24-lamp-outputs.schem").unwrap();
        let found = recognize(&data).unwrap();
        assert_eq!(found.found, None);
        assert_eq!(
            found.problems,
            [Problem::said(
                Rule::Lines,
                "Lines: no category takes them. Inputs: switches 24, 24; \
                 comparators 1. Outputs: 1."
            )]
        );
    }

    /// A subtractor whose output would read inverted one way round reads,
    /// with A and B swapped, as one whose borrow in is inverted, a control
    /// line an author may well invert, where an output may not be.
    #[test]
    fn a_subtractor_reads_its_borrow_in_inverted_not_its_output() {
        let data =
            std::fs::read("tests/fixtures/sub-16-torchless.schem").unwrap();
        let found = recognize(&data).unwrap().found.unwrap_or_default();
        assert!(found.contains("A − B − not borrow in"), "{found}");
    }
}
