//! Testing a multiplier: A times B, plus C for a fused multiply-add,
//! stateless, or sequential with one control line, its calculate, pressed
//! once its operands are set.

use super::adder::sign_extended;
use crate::simulate::{Reading, Rule, untested};
use anyhow::Result;

use crate::{
    category::test::BySpec,
    interface::{self, Interface},
    simulate::{
        bench::{Bench, Case, Kind, Spec},
        broken,
    },
};

/// A multiplier's every product, A × B, plus C when there is one, checked
/// on as many low bits as its outputs hold together, the first holding the
/// lowest; status lines are left out. A sequential one has one control
/// line, its calculate, pressed once the operands are set, whatever its
/// sign says; one with more, such as a reset, isn't tested.
pub(super) fn spec(interface: &Interface) -> Result<Spec> {
    let control = |i: &usize| interface.inputs[*i].control();
    let lines: Vec<usize> =
        (0..interface.inputs.len()).filter(control).collect();
    let calculate = match lines.as_slice() {
        [] => None,
        [line] if interface.inputs[*line].bits.len() == 1 => Some(*line),
        _ => untested!(
            Rule::TooManyControlLines;
            "Control lines: expected at most 1, found {}",
            lines
                .iter()
                .map(|&i| interface.inputs[i].name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    let inputs: Vec<usize> = (0..interface.inputs.len())
        .filter(|i| !control(i))
        .collect();
    let outputs: Vec<usize> = (0..interface.outputs.len())
        .filter(|&i| !interface.outputs[i].status())
        .collect();
    let widths: Vec<usize> = inputs
        .iter()
        .map(|&i| interface.inputs[i].bits.len())
        .collect();
    let pattern = match widths.len() {
        2 => "A × B",
        3 => "A × B + C",
        n => broken!("Operands: expected 2 or 3, found {n}"),
    };
    let result: usize = outputs
        .iter()
        .map(|&i| interface.outputs[i].bits.len())
        .sum();
    let (a, b) = (widths[0], widths[1]);
    if result == 0 || result < a.max(b) || result > a + b {
        broken!(
            "Output: expected {} to {} bits, found {result}",
            a.max(b),
            a + b
        );
    }
    // Exact for operands of up to 64 bits each, and the low bits are all
    // that is compared.
    let product =
        |case: &Case| case[0].wrapping_mul(case[1]).wrapping_add(case[2]);
    let mut bench = Bench::new(inputs, outputs, pattern);
    bench.press = calculate;
    // Judge the same observations twice. Unsigned wins ties, including
    // low-half products where the sign extension cannot reach the output.
    let mut kinds = vec![Kind::new(pattern, product)];
    if result > a.min(b) || widths.get(2).is_some_and(|&c| result > c) {
        kinds.push(
            Kind::new(&format!("{pattern}, signed"), move |case| {
                let signed = |i: usize| sign_extended(case[i], widths[i]);
                let c = if widths.len() == 3 { signed(2) } else { 0 };
                (signed(0) * signed(1) + c).cast_unsigned()
            })
            .reading(Reading::SignedMultiplier),
        );
    }
    Ok(Spec { bench, kinds })
}

/// A multiplier's test: its lone control line is named for its role,
/// calculate.
pub(super) const MULTIPLIER: BySpec = BySpec::spec(|_, interface| {
    interface::name_lines(super::Kind::Multiplier.lines(), interface);
    spec(interface)
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{interface::Bit, schem::Blocks};

    #[test]
    fn products_extend_each_operand_and_addend_at_its_own_width() {
        let raw =
            include_bytes!("../../tests/fixtures/mult-8-signed-booth.schem");
        let mut ports = interface::read(&Blocks::read(raw).unwrap());
        let full = spec(&ports).unwrap();
        let case = [1, 128, 0];
        assert_eq!((full.kinds[0].expected)(&case), 128);
        let product = &full.kinds[1].expected;
        assert_eq!(product(&case) & 0xffff, 0xff80);
        assert_eq!(product(&[128, 128, 0]), 16384);
        assert_eq!(product(&[255, 255, 0]), 1);
        ports.outputs[0].bits.truncate(8);
        assert_eq!(spec(&ports).unwrap().kinds.len(), 1);

        ports.outputs[0].bits.resize(16, Bit::at([0; 3]));
        let mut addend = ports.inputs[0].clone();
        addend.bits.truncate(4);
        ports.inputs.push(addend);
        let fma = spec(&ports).unwrap();
        // -2 × -3 + -1 = 5
        assert_eq!((fma.kinds[1].expected)(&[254, 253, 15]), 5);
    }
}
