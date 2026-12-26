//! Separate controls and flags labelled by signs from adjacent data
//! bits, then test the assigned operands and exception flags.

use super::{Fault, Role, Roles, try_roles};
use crate::{
    category::{Test, floating::FLAGS},
    interface::{inspect, lsb_first, sign_name},
    recognize::order::Order,
    schem::{Blocks, Pos},
    simulate,
};

pub(in crate::recognize) fn floating_point(
    data: &[u8],
    blocks: &Blocks,
    report: &inspect::Report,
    test: Test,
    order: Order,
) -> Result<(Vec<Pos>, Vec<u8>, simulate::Run), Fault> {
    let controls = test.floating().expect("binary16 probe").controls();
    let signs = blocks.sign_texts();
    let named = |p: &Pos, names: &[&str]| {
        signs
            .get(p)
            .and_then(|s| sign_name(s))
            .is_some_and(|s| names.contains(&s.as_str()))
    };
    let mut roles = Roles::default();
    let mut operands = Vec::new();
    for run in &report.inputs {
        let (controls, bits): (Vec<_>, Vec<_>) =
            run.bits.iter().copied().partition(|p| named(p, controls));
        roles.mark(Role::Control, &controls);
        if !bits.is_empty() {
            operands.push(bits);
        }
    }
    let [first, second] = operands.as_slice() else {
        return Err(Fault::Unfit(
            "Operands: expected two binary16 buses".into(),
        ));
    };
    // Signs attached behind the outputs are notes, removed on
    // standardization. Keep each flag's place in the output roles.
    let mut sum: Vec<_> = report
        .outputs
        .iter()
        .flat_map(|r| r.bits.iter().copied())
        .collect();
    if sum.len() != 20 {
        return Err(Fault::Unfit(
            "Outputs: expected a binary16 result and four flags".into(),
        ));
    }
    lsb_first(blocks, &mut sum);
    let flags = if sum.iter().any(|p| named(p, &FLAGS)) {
        let mut flags = Vec::new();
        for name in FLAGS {
            let i = sum.iter().position(|p| named(p, &[name])).ok_or_else(
                || Fault::Unfit(format!("Outputs: expected {name}")),
            )?;
            flags.push(sum.remove(i));
        }
        flags
    } else {
        // A packed bus starts with invalid, overflow, underflow,
        // inexact, then the low bit of the result.
        sum.drain(..4).rev().collect()
    };
    for (n, p) in (1..).zip(&flags) {
        roles.mark(Role::Output(n), [p]);
    }
    roles.mark(Role::Output(0), &sum);
    let mut why = Fault::Unfit(String::new());
    let (first, second) = order.of(first, second);
    for (a, b) in [(first, second), (second, first)] {
        roles.mark(Role::Operand(0), a);
        roles.mark(Role::Operand(1), b);
        match try_roles(data, &roles, test, true)? {
            Ok((file, run)) => {
                return Ok(([a.as_slice(), b.as_slice()].concat(), file, run));
            }
            Err(fault) if test == Test::FloatingPointMultiplier => {
                return Err(fault);
            }
            Err(fault) => why = why.nearer(fault),
        }
    }
    Err(why)
}
