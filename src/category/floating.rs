//! Binary16 addition and subtraction, including the four exception flags.
//! FSUB is the low control bit, followed by R1 through R3. The result
//! occupies the low 16 bits of an answer and the flags follow in FLAGS order.

use std::sync::atomic::AtomicBool;

use anyhow::Result;

use crate::{
    interface::{self, Interface, Port},
    schem::Blocks,
    simulate::{
        Run, Timing, Value,
        bench::{self, Bench, Case},
        broken,
        rng::Rng,
        throughput, timing,
    },
};

pub(crate) const CONTROLS: [&str; 4] = ["fsub", "r1", "r2", "r3"];
pub(crate) const FLAGS: [&str; 4] =
    ["inexact", "underflow", "overflow", "invalid operation"];

const VALUES: &[Value] = &[
    0, 0x8000, 1, 0x8001, 0x03ff, 0x0400, 0x1000, 0x3555, 0x3c00, 0x3c01,
    0xbc00, 0x4000, 0x7bff, 0xfbff, 0x7c00, 0xfc00, 0x7c01, 0x7e01,
];

const SIGN: Value = 0x8000;
const INF: Value = 0x7c00;
const QUIET: Value = 0x7e00;
const INEXACT: Value = 1 << 16;
const OVERFLOW: Value = 1 << 18;
const INVALID: Value = 1 << 19;

/// Every finite binary16 value is an integer multiple of 2^-24. Addition
/// in those units is exact, even on cancellation. A tiny sum is therefore
/// always representable and cannot signal underflow.
fn units(magnitude: Value) -> Value {
    let exponent = magnitude >> 10;
    if exponent == 0 {
        magnitude
    } else {
        (1024 + (magnitude & 1023)) << (exponent - 1)
    }
}

fn expected(&[a, b, control]: &Case) -> Value {
    let mode = control >> 1;
    let b = b ^ ((control & 1) * SIGN);
    let (x, y) = (a & !SIGN, b & !SIGN);
    if x > INF || y > INF {
        let signaling = |m| m > INF && m < QUIET;
        return QUIET
            | if signaling(x) || signaling(y) {
                INVALID
            } else {
                0
            };
    }
    if x == INF && y == INF && a != b {
        return QUIET | INVALID;
    }
    // Put the larger magnitude first. Its sign wins unless opposites cancel.
    let (large, small) = if x >= y { (a, b) } else { (b, a) };
    if large & !SIGN == INF {
        return large;
    }
    let sign = large & SIGN;
    let (larger_units, smaller_units) =
        (units(large & !SIGN), units(small & !SIGN));
    let sum = if (large ^ small) & SIGN == 0 {
        larger_units + smaller_units
    } else if larger_units == smaller_units {
        return if mode == 1 { SIGN } else { 0 };
    } else {
        larger_units - smaller_units
    };
    // Keep eleven significant bits, counting the implicit one.
    let shift = (Value::BITS - sum.leading_zeros()).saturating_sub(11);
    let step = 1 << shift;
    let kept = sum >> shift;
    let lost = sum % step;
    let up = match mode {
        0 => 2 * lost > step || (2 * lost == step && kept & 1 != 0),
        1 => sign != 0,
        2 => sign == 0,
        3 => false,
        4 => 2 * lost >= step,
        _ => unreachable!(),
    };
    // The hidden bit supplies the first exponent unit. A carry out of
    // the rounded significand increments the exponent automatically.
    let rounded =
        (Value::from(shift) << 10) + kept + Value::from(lost != 0 && up);
    if rounded >= INF {
        let infinite = matches!(mode, 0 | 4) || up;
        return sign
            | OVERFLOW
            | INEXACT
            | if infinite { INF } else { INF - 1 };
    }
    sign | rounded | if lost == 0 { 0 } else { INEXACT }
}

fn order(ports: &mut [Port], names: &[&str]) -> Result<()> {
    let index = |p: &Port| names.iter().position(|&n| n == p.name);
    ports.sort_by_key(index);
    if ports.len() != names.len()
        || ports.iter().enumerate().any(|(i, p)| {
            index(p) != Some(i) || p.bits.len() != 1 || !p.labelled
        })
    {
        broken!("Lines: expected one each of {}", names.join(", "));
    }
    Ok(())
}

fn lines(blocks: &Blocks) -> Result<Interface> {
    let mut io = interface::read(blocks);
    if io.inputs.len() != 6
        || io.outputs.len() != 5
        || io.inputs[..2]
            .iter()
            .chain(&io.outputs[..1])
            .any(|p| p.bits.len() != 16)
        || io
            .inputs
            .iter()
            .chain(&io.outputs)
            .any(|p| p.signal_strength)
    {
        broken!(
            "Binary16: expected two 16-bit operands, a 16-bit result, four controls and four flags"
        );
    }
    order(&mut io.inputs[2..], &CONTROLS)?;
    for (flag, name) in io.outputs[1..].iter_mut().zip(FLAGS) {
        if flag.bits.len() != 1 {
            broken!("Outputs: expected a single bit for {name}");
        }
        name.clone_into(&mut flag.name);
        flag.role = Some(crate::schem::lines::Role::Status);
        flag.labelled = true;
    }
    Ok(io)
}

#[derive(Debug)]
pub(super) struct Adder;

impl super::test::Runs for Adder {
    fn check(&self, blocks: &Blocks, quick: bool) -> Result<Run> {
        let mut io = lines(blocks)?;
        // Pack the four lines for the bench only. Timing measures each
        // control separately, and only drives the ten defined settings.
        let controls = io.inputs.split_off(2);
        let mut group = controls[0].clone();
        group.name = "FSUB, R1, R2, R3".into();
        group.bits = controls.into_iter().flat_map(|p| p.bits).collect();
        io.inputs.push(group);
        let bench = Bench::new(
            vec![0, 1, 2],
            (0..5).collect(),
            "binary16 A ± B and exception flags",
        );
        // Signed zeros, subnormal limits, half an ulp at 1, exact and
        // inexact sums, cancellation, overflow, infinities and both NaNs.
        let values: &[Value] = if quick {
            &[0x3c00, 0x4000, 0x1000, 0x7c00]
        } else {
            VALUES
        };
        let mut cases = Vec::new();
        for control in 0..10 {
            for &a in values {
                for &b in values {
                    cases.push([a, b, control]);
                }
            }
        }
        let mut got = bench::observe(blocks, &io, &bench, &cases, None)?;
        // NaN sign and payload may vary. Keep the quiet bit and all flags.
        for answer in &mut got {
            if *answer & QUIET == QUIET {
                *answer = (*answer & !0xffff) | QUIET;
            }
        }
        Ok(bench::judge(&io, &bench, &cases, &got, expected)
            .covering(false, cases.len() as u64))
    }

    fn lines(&self, blocks: &Blocks) -> Result<Interface> {
        lines(blocks)
    }

    fn remembers(&self, _blocks: &Blocks) -> Result<Option<bool>> {
        Ok(None)
    }

    fn time(
        &self,
        blocks: &Blocks,
        _patterned: bool,
        cancel: &AtomicBool,
    ) -> Result<Timing> {
        let io = lines(blocks)?;
        let settings: Vec<_> = (0..10u128)
            .map(|c| (0..4).map(|i| (2 + i, (c >> i) & 1)).collect())
            .collect();
        // Time the same binary16 boundaries as the arithmetic test. The
        // integer bit patterns mostly exercise NaNs and subnormals and
        // would multiply the work across the ten control settings.
        let values = vec![VALUES.to_vec(), VALUES.to_vec(), (0..10).collect()];
        timing::measured(
            blocks,
            &io,
            (&[0, 1], Some(&settings)),
            &[],
            (values, true),
            cancel,
        )
    }

    fn throughput(
        &self,
        blocks: &Blocks,
        _data: &[u8],
        timing: &Timing,
    ) -> Result<Option<i32>> {
        let io = lines(blocks)?;
        throughput::controlled(blocks, &io, timing, |count| {
            let mut rng = Rng::default();
            (0..count)
                .map(|_| {
                    let c = rng.below(10) as Value;
                    vec![
                        Value::from(rng.draw() & 65535),
                        Value::from(rng.draw() & 65535),
                        c & 1,
                        c >> 1 & 1,
                        c >> 2 & 1,
                        c >> 3,
                    ]
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::Test;

    #[test]
    fn only_binary16_has_a_test() {
        let name = Test::FloatingPointAdder.name();
        assert_eq!(Test::of(name, Some(16)), Some(Test::FloatingPointAdder));
        assert_eq!(Test::of(name, Some(32)), None);
        assert_eq!(Test::of(name, None), None);
    }

    #[test]
    fn rounding_and_flags() {
        // One plus half an ulp, then the next odd significand plus half.
        for (mode, result) in
            (0..5).zip([0x3c00, 0x3c00, 0x3c01, 0x3c00, 0x3c01])
        {
            assert_eq!(expected(&[0x3c00, 0x1000, mode * 2]), result | INEXACT);
        }
        assert_eq!(expected(&[0x3c01, 0x1000, 0]), 0x3c02 | INEXACT);
        assert_eq!(expected(&[0x4000, 0x3c00, 1]), 0x3c00);
        assert_eq!(expected(&[0x0400, 0x03ff, 1]), 1);
        assert_eq!(expected(&[0x7bff, 0x7bff, 0]), INF | OVERFLOW | INEXACT);
        assert_eq!(expected(&[0xfbff, 0xfbff, 4]), 0xfbff | OVERFLOW | INEXACT);
    }

    #[test]
    fn zero_infinity_and_nan() {
        assert_eq!(expected(&[SIGN, SIGN, 0]), SIGN);
        assert_eq!(expected(&[0x3c00, 0x3c00, 1]), 0);
        assert_eq!(expected(&[0x3c00, 0x3c00, 3]), SIGN);
        assert_eq!(expected(&[INF, INF, 0]), INF);
        assert_eq!(expected(&[INF, INF, 1]), QUIET | INVALID);
        assert_eq!(expected(&[0x7c01, QUIET, 0]), QUIET | INVALID);
        assert_eq!(expected(&[QUIET, INF, 1]), QUIET);
    }
}
