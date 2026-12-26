//! Binary16 addition, subtraction and multiplication, including the four exception flags.
//! An adder has FSUB before the rounding controls R1 through R3. The result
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    Add,
    Multiply,
}

impl Operation {
    pub(crate) fn controls(self) -> &'static [&'static str] {
        match self {
            Self::Add => &["fsub", "r1", "r2", "r3"],
            Self::Multiply => &["r1", "r2", "r3"],
        }
    }

    fn settings(self) -> usize {
        match self {
            Self::Add => 10,
            Self::Multiply => 5,
        }
    }

    fn operands(self) -> &'static [Value] {
        match self {
            Self::Add => ADD_VALUES,
            Self::Multiply => MULTIPLY_VALUES,
        }
    }
}

pub(crate) const FLAGS: [&str; 4] =
    ["inexact", "underflow", "overflow", "invalid operation"];

const ADD_VALUES: &[Value] = &[
    0, 0x8000, 1, 0x8001, 0x03ff, 0x0400, 0x1000, 0x3555, 0x3c00, 0x3c01,
    0xbc00, 0x4000, 0x7bff, 0xfbff, 0x7c00, 0xfc00, 0x7c01, 0x7e01,
];

// ±1.5 produces ties between normals, 0.5 between subnormals, so
// timing can observe R3 switching from ties-to-even to ties-away.
// ±0x3bff times the smallest normal tests tininess at the boundary.
const MULTIPLY_VALUES: &[Value] = &[
    0, 0x8000, 1, 0x8001, 0x03ff, 0x0400, 0x1000, 0x3800, 0x3bff, 0xbbff,
    0x3c00, 0x3c01, 0xbc03, 0x3e00, 0xbe00, 0x7bff, 0xfbff, 0x7c00, 0x7c01,
    0x7e01,
];

const SIGN: Value = 0x8000;
const INF: Value = 0x7c00;
const QUIET: Value = 0x7e00;
const INEXACT: Value = 1 << 16;
const UNDERFLOW: Value = 1 << 17;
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

fn expected(op: Operation, &[a, b, control]: &Case) -> Value {
    let (b, mode) = match op {
        Operation::Add => (b ^ ((control & 1) * SIGN), control >> 1),
        Operation::Multiply => (b, control),
    };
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
    if op == Operation::Multiply {
        let sign = (a ^ b) & SIGN;
        if x == INF || y == INF {
            return if x == 0 || y == 0 {
                QUIET | INVALID
            } else {
                sign | INF
            };
        }
        // The exact product is in units of 2^-48.
        return rounded(units(x) * units(y), 24, sign, mode);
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
    rounded(sum, 0, sign, mode)
}

/// Round once, aligning to the subnormal grid only if necessary. The
/// exact magnitude is in units of 2^(-24 - extra).
fn rounded(sum: Value, extra: u32, sign: Value, mode: Value) -> Value {
    let shift = (Value::BITS - sum.leading_zeros())
        .saturating_sub(11)
        .max(extra);
    let step = 1 << shift;
    let kept = sum >> shift;
    let lost = sum % step;
    let increment = |lost: Value, step: Value, kept: Value| {
        lost != 0
            && match mode {
                0 => 2 * lost > step || (2 * lost == step && kept & 1 != 0),
                1 => sign != 0,
                2 => sign == 0,
                3 => false,
                4 => 2 * lost >= step,
                _ => unreachable!(),
            }
    };
    let up = increment(lost, step, kept);
    // The hidden bit supplies the first exponent unit. A carry out of
    // the rounded significand increments the exponent automatically.
    let rounded = (Value::from(shift - extra) << 10) + kept + Value::from(up);
    if rounded >= INF {
        let infinite = matches!(mode, 0 | 4)
            || (mode == 1 && sign != 0)
            || (mode == 2 && sign == 0);
        return sign
            | OVERFLOW
            | INEXACT
            | if infinite { INF } else { INF - 1 };
    }
    if lost == 0 {
        return sign | rounded;
    }
    // Tininess after rounding uses an unbounded exponent. Just below the
    // smallest normal, that grid has half the subnormal spacing. A product
    // can still be tiny when its final binary16 result is 0x0400.
    let tiny = if extra > 0 && sum < (1024 << extra) {
        let half = 1 << (extra - 1);
        let significand = sum / half;
        significand + Value::from(increment(sum % half, half, significand))
            < 2048
    } else {
        false
    };
    sign | rounded | INEXACT | if tiny { UNDERFLOW } else { 0 }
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

fn lines(op: Operation, blocks: &Blocks) -> Result<Interface> {
    let mut io = interface::read(blocks);
    if io.inputs.len() != 2 + op.controls().len()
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
            "Binary16: expected two 16-bit operands, a 16-bit result, rounding controls and four flags"
        );
    }
    order(&mut io.inputs[2..], op.controls())?;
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

impl super::test::Runs for Operation {
    fn check(&self, blocks: &Blocks, quick: bool) -> Result<Run> {
        let mut io = lines(*self, blocks)?;
        // Pack the controls for the bench only. Timing measures each
        // control separately, and drives the defined settings together.
        let controls = io.inputs.split_off(2);
        let mut group = controls[0].clone();
        group.name = self.controls().join(", ");
        group.bits = controls.into_iter().flat_map(|p| p.bits).collect();
        io.inputs.push(group);
        let bench = Bench::new(
            vec![0, 1, 2],
            (0..5).collect(),
            match self {
                Self::Add => "binary16 A ± B and exception flags",
                Self::Multiply => "binary16 A × B and exception flags",
            },
        );
        // Signed zeros, subnormal limits, half an ulp at 1, exact and
        // inexact sums, cancellation, overflow, infinities and both NaNs.
        let values = if quick {
            &[0x3c00, 0x4000, 0x1000, 0x7c00]
        } else {
            self.operands()
        };
        let mut cases = Vec::new();
        for control in 0..self.settings() as Value {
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
        let mut run = bench::judge(&io, &bench, &cases, &got, |case| {
            expected(*self, case)
        })
        .covering(false, cases.len() as u64);
        // Show the operation and rounding mode in the site's examples.
        run.inputs.truncate(2);
        for wrong in &mut run.examples {
            let control = wrong.inputs.pop().unwrap();
            let (op, mode) = match self {
                Self::Add => (
                    if control & 1 == 0 { "add" } else { "subtract" },
                    control >> 1,
                ),
                Self::Multiply => ("multiply", control),
            };
            let rounding = match mode {
                0 => "nearest, ties to even",
                1 => "toward −∞",
                2 => "toward +∞",
                3 => "toward zero",
                4 => "nearest, ties away",
                _ => unreachable!(),
            };
            wrong.op = Some(format!("{op}, {rounding}"));
        }
        Ok(run)
    }

    fn lines(&self, blocks: &Blocks) -> Result<Interface> {
        lines(*self, blocks)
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
        let io = lines(*self, blocks)?;
        let settings: Vec<_> = (0..self.settings() as Value)
            .map(|c| {
                (0..self.controls().len())
                    .map(|i| (2 + i, (c >> i) & 1))
                    .collect()
            })
            .collect();
        // Time the same binary16 boundaries as the arithmetic test. The
        // integer bit patterns mostly exercise NaNs and subnormals and
        // would multiply the work across all control settings.
        let values = vec![
            self.operands().to_vec(),
            self.operands().to_vec(),
            (0..self.settings() as Value).collect(),
        ];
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
        let io = lines(*self, blocks)?;
        throughput::controlled(blocks, &io, timing, |count| {
            let mut rng = Rng::default();
            (0..count)
                .map(|_| {
                    let c = rng.below(self.settings()) as Value;
                    let mut inputs = vec![
                        Value::from(rng.draw() & 65535),
                        Value::from(rng.draw() & 65535),
                    ];
                    inputs
                        .extend((0..self.controls().len()).map(|i| c >> i & 1));
                    inputs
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
        for test in [Test::FloatingPointAdder, Test::FloatingPointMultiplier] {
            let name = test.name();
            assert_eq!(Test::of(name, Some(16)), Some(test));
            assert_eq!(Test::of(name, Some(32)), None);
            assert_eq!(Test::of(name, None), None);
        }
    }

    #[test]
    fn multiplying_at_the_normal_boundary() {
        let mul = |a, b, mode| expected(Operation::Multiply, &[a, b, mode]);
        let operands = Operation::Multiply.operands();
        assert!(operands.contains(&0x0400) && operands.contains(&0x3bff));
        // Tiny at unbounded exponent range, rounded to a normal on output.
        let flags = UNDERFLOW | INEXACT;
        for (mode, result) in
            (0..5).zip([0x0400, 0x03ff, 0x0400, 0x03ff, 0x0400])
        {
            assert_eq!(mul(0x0400, 0x3bff, mode), result | flags);
        }
        assert_eq!(mul(0xbbff, 0x0400, 1), 0x8400 | flags);
        // Tiny before rounding only. The final product is inexact.
        assert_eq!(mul(0x03ff, 0x3c01, 0), 0x0400 | INEXACT);
        assert_eq!(mul(0x0400, 0x3800, 0), 0x0200);
        assert_eq!(mul(1, 0x3800, 0), flags);
        assert_eq!(mul(1, 0x3800, 4), 1 | flags);
        assert_eq!(mul(0x03ff, 0x3e00, 0), 0x05fe | INEXACT);
        assert_eq!(mul(0x03ff, 0x3e00, 4), 0x05ff | INEXACT);
    }

    #[test]
    fn products_and_special_values() {
        let mul = |a, b| expected(Operation::Multiply, &[a, b, 0]);
        assert_eq!(mul(0x3e00, 0xc000), 0xc200);
        assert_eq!(mul(SIGN, 0x4000), SIGN);
        assert_eq!(mul(INF, SIGN), QUIET | INVALID);
        assert_eq!(mul(INF, SIGN | INF), SIGN | INF);
        assert_eq!(mul(0x7c01, 1), QUIET | INVALID);
        assert_eq!(mul(QUIET, 0), QUIET);
        assert_eq!(mul(0x7bff, 0x4000), INF | OVERFLOW | INEXACT);
    }

    #[test]
    fn rounding_and_flags() {
        // One plus half an ulp, then the next odd significand plus half.
        for (mode, result) in
            (0..5).zip([0x3c00, 0x3c00, 0x3c01, 0x3c00, 0x3c01])
        {
            assert_eq!(
                expected(Operation::Add, &[0x3c00, 0x1000, mode * 2]),
                result | INEXACT
            );
        }
        assert_eq!(
            expected(Operation::Add, &[0x3c01, 0x1000, 0]),
            0x3c02 | INEXACT
        );
        assert_eq!(expected(Operation::Add, &[0x4000, 0x3c00, 1]), 0x3c00);
        assert_eq!(expected(Operation::Add, &[0x0400, 0x03ff, 1]), 1);
        assert_eq!(
            expected(Operation::Add, &[0x7bff, 0x7bff, 0]),
            INF | OVERFLOW | INEXACT
        );
        assert_eq!(
            expected(Operation::Add, &[0xfbff, 0xfbff, 4]),
            0xfbff | OVERFLOW | INEXACT
        );
    }

    #[test]
    fn zero_infinity_and_nan() {
        assert_eq!(expected(Operation::Add, &[SIGN, SIGN, 0]), SIGN);
        assert_eq!(expected(Operation::Add, &[0x3c00, 0x3c00, 1]), 0);
        assert_eq!(expected(Operation::Add, &[0x3c00, 0x3c00, 3]), SIGN);
        assert_eq!(expected(Operation::Add, &[INF, INF, 0]), INF);
        assert_eq!(expected(Operation::Add, &[INF, INF, 1]), QUIET | INVALID);
        assert_eq!(
            expected(Operation::Add, &[0x7c01, QUIET, 0]),
            QUIET | INVALID
        );
        assert_eq!(expected(Operation::Add, &[QUIET, INF, 1]), QUIET);
    }
}
