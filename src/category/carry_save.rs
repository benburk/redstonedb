//! Testing a carry-save adder: three operand buses of one width, A, B, and
//! C, into two outputs as wide, its sum, each bit A xor B xor C, and its
//! carry, each bit the majority of A's, B's, and C's, worth twice its
//! place, so the sum plus twice the carry is A + B + C. Each bit is a full
//! adder of its own, so copies stacked side by side add bits.

use anyhow::Result;

use crate::{
    category::{
        Test,
        test::{BySpec, Runs},
    },
    interface::Interface,
    schem::{Blocks, lines::Role},
    simulate::{
        Run, Stacker, Stacking, Step,
        bench::{Bench, Case, Kind, Spec},
        broken, budget,
        timing::Timing,
    },
};

/// A carry-save adder's cases, its sum and its carry read together, in
/// the order its outputs come.
const SUM_CARRY: &str = "A xor B xor C, maj(A, B, C)";
const CARRY_SUM: &str = "maj(A, B, C), A xor B xor C";

/// A carry-save adder's every case, or with too many, each byte's and the
/// test patterns: three operand buses of one width into two outputs as
/// wide, one each bit's sum and the other its carry, whichever way round
/// they come. No line reads inverted, as an inverted operand makes
/// another circuit of it.
pub(super) fn spec(interface: &Interface) -> Result<Spec> {
    let &[a, b, c] = (0..interface.inputs.len()).collect::<Vec<_>>().as_slice()
    else {
        broken!("Inputs: expected 3, found {}", interface.inputs.len());
    };
    let &[first, second] =
        (0..interface.outputs.len()).collect::<Vec<_>>().as_slice()
    else {
        broken!("Outputs: expected 2, found {}", interface.outputs.len());
    };
    let width = interface.inputs[a].bits.len();
    let input = |port: usize| interface.inputs[port].bits.len();
    let output = |port: usize| interface.outputs[port].bits.len();
    if input(b) != width
        || input(c) != width
        || output(first) != width
        || output(second) != width
    {
        broken!(
            "Lines: expected {width} bits each, found A {width}, B {}, C {}, \
             outputs {} and {}",
            input(b),
            input(c),
            output(first),
            output(second)
        );
    }
    let sum = |case: &Case| case[0] ^ case[1] ^ case[2];
    let carry =
        |case: &Case| case[0] & case[1] | case[0] & case[2] | case[1] & case[2];
    let mut bench = Bench::new(vec![a, b, c], vec![first, second], SUM_CARRY);
    bench.invertible = false;
    Ok(Spec {
        bench,
        kinds: vec![
            Kind::new(SUM_CARRY, move |case| sum(case) | carry(case) << width),
            Kind::new(CARRY_SUM, move |case| carry(case) | sum(case) << width),
        ],
    })
}

/// Gives `interface`'s lines a carry-save adder's roles: its inputs A, B,
/// and C, and its outputs the first and second, so neither its sum nor its
/// carry is a status line its latency leaves out. A 1-bit one's lone lines
/// read as a full adder's carry in and carry out until then. A line its
/// own sign names keeps that name.
fn as_operands(interface: &mut Interface) {
    for (place, port) in (0u8..).zip(&mut interface.inputs) {
        if port.control() {
            port.role = Some(Role::Operand(place));
            if !port.labelled {
                port.name = Role::Operand(place).key();
            }
        }
    }
    let count = interface.outputs.len();
    for (place, port) in (0u8..).zip(&mut interface.outputs) {
        if port.status() {
            port.role = Some(Role::Output(place));
            if !port.labelled {
                port.name = if count == 1 {
                    "output".to_owned()
                } else {
                    format!("output {}", place + 1)
                };
            }
        }
    }
}

/// How copies of the carry-save adder in `data` stack into a wider one,
/// each bit a full adder of its own, as a gate's copies are.
pub fn stacker(data: &[u8]) -> Option<Stacker<'_>> {
    super::stacks::bitwise(
        data,
        Test::CarrySaveAdder,
        |interface| spec(interface).map(|_| 0),
        "No pitch makes copies that together give the sum and carry",
    )
}

/// A carry-save adder's test, its lines given their roles: its copies add
/// bits, each a cell of its own. A 1-bit one passes only when its copies
/// stack into a wider one, as alone it is a full adder, which the site
/// takes for an adder.
pub(super) const CARRY_SAVE_ADDER: CarrySave = CarrySave(BySpec::stacked(
    |_, interface| {
        as_operands(interface);
        spec(interface)
    },
    stacker,
));

/// A carry-save adder's test: its spec's, and for a 1-bit one, its
/// copies stacked.
#[derive(Debug)]
pub(super) struct CarrySave(BySpec);

impl Runs for CarrySave {
    fn check(&self, blocks: &Blocks, quick: bool) -> Result<Run> {
        let run = self.0.check(blocks, quick)?;
        let one_bit = run.inputs.first().is_some_and(|a| a.bits == 1);
        if !quick && run.wrong == 0 && one_bit {
            stacks(blocks)?;
        }
        Ok(run)
    }

    fn check_with(
        &self,
        blocks: &Blocks,
        interface: Interface,
        quick: bool,
    ) -> Option<Result<Run>> {
        self.0.check_with(blocks, interface, quick)
    }

    fn remembers(&self, blocks: &Blocks) -> Result<Option<bool>> {
        self.0.remembers(blocks)
    }

    fn stacker<'a>(&self, data: &'a [u8]) -> Option<Stacker<'a>> {
        self.0.stacker(data)
    }

    fn stacking(&self, data: &[u8]) -> Option<Stacking> {
        let data = as_operands_file(data)?;
        Some(stacker(&data)?.stacking())
    }

    fn stacks_at(
        &self,
        data: &[u8],
        step: Step,
        copies: usize,
    ) -> Option<Result<(Step, u64), String>> {
        let data = as_operands_file(data)?;
        Some(stacker(&data)?.at(step, copies))
    }

    fn throughput(
        &self,
        blocks: &Blocks,
        data: &[u8],
        timing: &Timing,
    ) -> Result<Option<i32>> {
        self.0.throughput(blocks, data, timing)
    }

    fn lines(&self, blocks: &Blocks) -> Result<Interface> {
        self.0.lines(blocks)
    }

    fn time(
        &self,
        blocks: &Blocks,
        patterned: bool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Timing> {
        self.0.time(blocks, patterned, cancel)
    }
}

/// Whether copies of the 1-bit carry-save adder in `blocks` stack into a
/// wider one; broken when no pitch makes them, and taken to when the
/// search ran out of time, as how it stacks is then unknown.
fn stacks(blocks: &Blocks) -> Result<()> {
    let data = blocks.encode()?;
    let found = CARRY_SAVE_ADDER.stacking(&data);
    if matches!(found, Some(Stacking::Not { .. })) && budget::check().is_ok() {
        broken!("Copies: expected to stack, found they don't");
    }
    Ok(())
}

/// The file `data` with its lines' roles a carry-save adder's, as
/// [`as_operands`] gives them, so that its copies' C and second output
/// join into buses: a 1-bit one's lone lines may be kept as a full
/// adder's carry in and carry out. `None` for a file that can't be read.
fn as_operands_file(data: &[u8]) -> Option<Vec<u8>> {
    let mut blocks = Blocks::read(data).ok()?;
    if let Some(roles) = &mut blocks.roles {
        let has = |role| roles.0.values().any(|&r| r == role);
        let (c, second) = (has(Role::Operand(2)), has(Role::Output(1)));
        for role in roles.0.values_mut() {
            match *role {
                Role::Control if !c => *role = Role::Operand(2),
                Role::Status if !second => *role = Role::Output(1),
                _ => {}
            }
        }
    }
    blocks.encode().ok()
}
