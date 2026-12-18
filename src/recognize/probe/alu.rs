//! Probing for an ALU: its widest output line its output and each lone one
//! a status line, two input lines as wide its operands, either way round,
//! and every other lever a control line, each way given those roles and run
//! through the ALU test.

use super::{Fault, Order, Role, Roles, lengths, try_roles};
use crate::{
    category::Test,
    interface::inspect::{self, Run},
    schem::{Blocks, Pos},
    simulate,
};

/// An ALU as probing found it: its operands A and B, its control lines, its
/// output and status lines, the file carrying their roles, as the ALU test
/// reads them, and that test's run.
pub struct AluProbed {
    pub a: Vec<Pos>,
    pub b: Vec<Pos>,
    pub controls: Vec<Pos>,
    pub output: Vec<Pos>,
    pub status: Vec<Pos>,
    pub file: Vec<u8>,
    pub run: simulate::Run,
}

/// The ALU the file in `data` is, from `report`'s levers and outputs: its
/// widest output line its output and each lone output a status line, named
/// by its sign; two input lines as wide its operands, A first either way
/// round, as `order` prefers first; and every other lever a control line,
/// each given those roles and run through the ALU test, quick cases first.
/// Or why none holds.
pub fn alu(
    data: &[u8],
    report: &inspect::Report,
    order: Order,
) -> Result<AluProbed, Fault> {
    let blocks =
        Blocks::read(data).map_err(|err| Fault::Unfit(err.to_string()))?;
    let signs = crate::interface::line_signs(&blocks);
    let (out, status) = output_lines(&report.outputs, |pos| {
        signs
            .get(pos)
            .and_then(|lines| crate::interface::sign_name(lines))
            .is_some_and(|name| crate::interface::colour::is_status_name(&name))
    })?;
    let width = out.len();
    let operands: Vec<&Run> = report
        .inputs
        .iter()
        .filter(|run| run.bits.len() == width)
        .collect();
    let [first, second] = operands.as_slice() else {
        return Err(Fault::Unfit(format!(
            "Operands: expected 2 of {width} bits, found {}",
            operands.len()
        )));
    };
    let controls: Vec<Pos> = report
        .inputs
        .iter()
        .filter(|run| run.bits.len() != width)
        .flat_map(|run| run.bits.clone())
        .collect();
    let mut why = Fault::Unfit(String::new());
    let (first, second) = order.of(&first.bits, &second.bits);
    for (a, b) in [(first, second), (second, first)] {
        let mut roles = Roles::default();
        roles.mark(Role::Operand(0), a);
        roles.mark(Role::Operand(1), b);
        roles.mark(Role::Control, &controls);
        roles.mark(Role::Output(0), &out);
        roles.mark(Role::Status, &status);
        match try_roles(data, &roles, Test::Alu, true)? {
            Ok((file, run)) => {
                return Ok(AluProbed {
                    a: a.clone(),
                    b: b.clone(),
                    controls,
                    output: out,
                    status,
                    file,
                    run,
                });
            }
            Err(fault) => why = why.nearer(fault),
        }
    }
    Err(why)
}

/// A signed flag stays a single pin even when it lines up with other
/// flags or the data bus. Unlabelled lone outputs are flags as before.
fn output_lines(
    runs: &[Run],
    flag: impl Fn(&Pos) -> bool,
) -> Result<(Vec<Pos>, Vec<Pos>), Fault> {
    let mut status = Vec::new();
    let mut buses = Vec::new();
    for run in runs {
        let mut bits = Vec::new();
        for &pos in &run.bits {
            if flag(&pos) {
                status.push(pos);
            } else {
                bits.push(pos);
            }
        }
        if !bits.is_empty() {
            buses.push(bits);
        }
    }
    let Some((index, _)) =
        buses.iter().enumerate().max_by_key(|(_, bits)| bits.len())
    else {
        return Err(Fault::Unfit(
            "Outputs: expected a data bus, found none".to_owned(),
        ));
    };
    let out = buses.remove(index);
    for bits in buses {
        if bits.len() != 1 {
            return Err(Fault::Unfit(format!(
                "Outputs: expected 1 bus, found lines of {} bits",
                lengths(runs)
            )));
        }
        status.extend(bits);
    }
    Ok((out, status))
}

#[cfg(test)]
mod tests {
    use crate::recognize::probe::{recognize, tests::uncoloured};

    #[test]
    fn flags_can_line_up_with_each_other_or_the_result() {
        let run = |xs: &[i32]| super::Run {
            bits: xs.iter().map(|&x| [x, 0, 0]).collect(),
            step: [1, 0, 0],
        };
        for runs in [vec![run(&[0, 1, 2, 3])], vec![run(&[0, 1]), run(&[2, 3])]]
        {
            let (out, status) =
                super::output_lines(&runs, |pos| pos[0] >= 2).unwrap();
            assert_eq!(out, run(&[0, 1]).bits);
            assert_eq!(status, run(&[2, 3]).bits);
        }
    }

    #[test]
    fn an_alu_is_found_from_its_levers_and_control_lines() {
        let data = uncoloured("alu-8-and-xor");
        let found = recognize(&data).unwrap();
        assert!(
            found
                .found
                .as_deref()
                .is_some_and(|f| f.starts_with("an ALU")),
            "{:?} {:?}",
            found.found,
            found.problems
        );
    }
}
