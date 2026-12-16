//! Testing an adder, a subtractor, and a carry out, which gives only an
//! adder's carry: two operand buses and an optional carry or borrow in, into
//! the sum or difference and an optional carry or borrow out above it, or
//! the carry alone.

use crate::{
    category::{Test, test::BySpec},
    interface::{Interface, Port, colour},
    schem::lines::Role,
    simulate::{
        Reading, Run, Value,
        bench::{Bench, Case, Kind, Spec},
        broken,
    },
};
use anyhow::Result;

pub(crate) use crate::simulate::AdderVariant as Variant;

/// How an adder's messages name its lone lines: the adder's test
/// reads a subtractor too, its B inverted, so its lines may go by a
/// subtractor's names as well.
pub(super) struct Arithmetic {
    /// The names its control line may be signed with, its carry or borrow
    /// in; an unsigned one goes by the first.
    line_in: &'static [&'static str],
    /// The same for its status line, its carry or borrow out.
    line_out: &'static [&'static str],
}

pub(super) const ADD: Arithmetic = Arithmetic {
    line_in: &CARRY_OR_BORROW_IN,
    line_out: &CARRY_OR_BORROW_OUT,
};

/// What an adder's lone lines may be signed: its carry in and out, or, as a
/// subtractor's, its borrows; unsigned, they go by the first.
const CARRY_OR_BORROW_IN: [&str; 4] = [
    colour::CARRY_IN[0],
    colour::CARRY_IN[1],
    colour::BORROW_IN[0],
    colour::BORROW_IN[1],
];
const CARRY_OR_BORROW_OUT: [&str; 4] = [
    colour::CARRY_OUT[0],
    colour::CARRY_OUT[1],
    colour::BORROW_OUT[0],
    colour::BORROW_OUT[1],
];

impl Variant {
    /// Every way an adder with a carry in, if it has one, may read, the
    /// plain add first, its carry out, if it has one, either way; then a
    /// subtract, its borrow out either way too; then, its sum inverted, an
    /// inverted adder's add, its carry out either way too.
    fn all(carry_in: bool, carry_out: bool) -> Vec<Variant> {
        let ins = [false, true].into_iter().take(1 + usize::from(carry_in));
        let outs = [false, true].into_iter().take(1 + usize::from(carry_out));
        let mut all = Vec::new();
        for carry_in in ins.clone() {
            for out in outs.clone() {
                all.push(Variant {
                    carry_in,
                    carry_out: out,
                    ..Variant::default()
                });
            }
        }
        for carry_in in ins.clone() {
            for out in outs.clone() {
                all.push(Variant {
                    subtract: true,
                    carry_in,
                    carry_out: out,
                    ..Variant::default()
                });
            }
        }
        for carry_in in ins {
            for out in outs.clone() {
                all.push(Variant {
                    carry_in,
                    sum: true,
                    carry_out: out,
                    ..Variant::default()
                });
            }
        }
        all
    }

    /// Its cases' name, such as `A − B − carry in` or `A + B + not carry
    /// in`, its carry in named `carry_in`.
    pub(super) fn name(self, carry_in: Option<&str>) -> String {
        let sign = if self.subtract { '−' } else { '+' };
        // A subtract's unsigned carry in is its borrow in.
        let carry_in = carry_in.map(|name| {
            if self.subtract && name == colour::CARRY_IN[0] {
                colour::BORROW_IN[0]
            } else {
                name
            }
        });
        let carry = carry_in.map_or(String::new(), |name| {
            let not = if self.carry_in { "not " } else { "" };
            format!(" {sign} {not}{name}")
        });
        let added = if self.sum {
            format!("not (A {sign} B{carry})")
        } else {
            format!("A {sign} B{carry}")
        };
        if self.carry_out {
            format!("{added}, carry out inverted")
        } else {
            added
        }
    }

    /// What it gives for a case of A, B, and the carry in, A and B of
    /// `width` bits, as an output that may hold the carry as its top bit,
    /// and a carry out above it if it has one; its sum's bits inverted for
    /// an inverted adder, and its carry with them if it reads so.
    pub(super) fn apply(self, case: &Case, width: usize) -> Value {
        let (a, b) = (case[0], case[1]);
        let carry = case[2] ^ Value::from(self.carry_in);
        let total = if self.subtract {
            a.wrapping_sub(b).wrapping_sub(carry)
        } else {
            a + b + carry
        };
        let sum = total & crate::simulate::mask(width);
        let sum = if self.sum {
            !sum & crate::simulate::mask(width)
        } else {
            sum
        };
        let carried = (total >> width) ^ Value::from(self.carry_out);
        sum | carried << width
    }

    /// The lines of `run`, an adder's, that it reads inverted, by name: its
    /// carry in, if so. A subtract's B is read as it is, subtracting being
    /// its function.
    pub fn lines(self, run: &Run) -> Vec<String> {
        run.inputs
            .get(2)
            .filter(|_| self.carry_in)
            .map(|signal| signal.name.clone())
            .into_iter()
            .collect()
    }

    /// Its flags, by name: `subtract`, `inverted_carry_in`, and
    /// `inverted_carry_out`.
    pub fn flags(self) -> Vec<&'static str> {
        [
            ("subtract", self.subtract),
            ("inverted_carry_in", self.carry_in),
            ("inverted_carry_out", self.carry_out),
        ]
        .into_iter()
        .filter(|&(_, on)| on)
        .map(|(flag, _)| flag)
        .collect()
    }
}

/// An adder's every sum: A + B, plus its carry in when it has one, into its
/// output and its carry out, its carry in perhaps read inverted, and B
/// read inverted, so a subtractor's every difference too: a kind for each
/// way its lines may read. A hex build, slower to run, takes each digit's
/// every case when there are too many to try every one, and a binary one
/// each byte's.
pub(super) fn adder(interface: &mut Interface) -> Result<Spec> {
    let mut ports = adder_ports(interface, &ADD)?;
    // Binary buses are least significant first. Give an extra high bit
    // the same checks and diagnostics as a separately marked carry out.
    // A hex bus's extra block holds a whole digit.
    let operand = &interface.inputs[ports.a];
    let sum = &mut interface.outputs[ports.sum];
    if ports.carry_out.is_none()
        && !operand.signal_strength
        && !sum.signal_strength
        && sum.bits.len() == operand.bits.len() + 1
    {
        let carry = Port {
            name: ADD.line_out[0].to_owned(),
            role: Some(Role::Status),
            labelled: false,
            bits: sum.bits.split_off(operand.bits.len()),
            strength: sum.strength,
            words: Vec::new(),
            signal_strength: false,
        };
        ports.carry_out = Some(interface.outputs.len());
        interface.outputs.push(carry);
    }
    let mut inputs = vec![ports.a, ports.b];
    inputs.extend(ports.carry_in);
    let mut outputs = vec![ports.sum];
    outputs.extend(ports.carry_out);
    let line = ports
        .carry_in
        .map(|port| interface.inputs[port].name.clone());
    let pattern = match &line {
        Some(name) => format!("A + B + {name}"),
        None => "A + B".to_owned(),
    };
    let mut bench = Bench::new(inputs, outputs, &pattern);
    // Its kinds name each way its carry in may read, so judging tries no
    // other.
    bench.invertible = false;
    let width = bench.widths(interface)[0];
    let carry_in = ports.carry_in.is_some();
    let kinds = Variant::all(carry_in, ports.carry_out.is_some())
        .into_iter()
        .map(|variant| {
            Kind::new(&variant.name(line.as_deref()), move |case| {
                variant.apply(case, width)
            })
            .reading(Reading::Adder(variant))
        })
        .collect();
    Ok(Spec { bench, kinds })
}

/// A carry out's every case: the carry out of A + B, plus its carry in
/// when it has one, without the sum. Its lone control line and its one
/// output need no signs, as an adder's do.
pub(super) fn carry_out(interface: &mut Interface) -> Result<Spec> {
    let carry_in =
        adder_line(&mut interface.inputs, Role::Control, &ADD, true)?;
    let operands: Vec<usize> = (0..interface.inputs.len())
        .filter(|&i| Some(i) != carry_in)
        .collect();
    let (a, b, out) = one_line(interface, &operands)?;
    if !interface.outputs[out].labelled {
        colour::CARRY_OUT[0].clone_into(&mut interface.outputs[out].name);
    }
    let mut inputs = vec![a, b];
    inputs.extend(carry_in);
    let pattern = match carry_in {
        Some(port) => {
            format!("carry of A + B + {}", interface.inputs[port].name)
        }
        None => "carry of A + B".to_owned(),
    };
    let width = interface.inputs[a].bits.len();
    Ok(Spec {
        bench: Bench::new(inputs, vec![out], &pattern),
        kinds: vec![Kind::new(&pattern, move |case| {
            (case[0] + case[1] + case[2]) >> width & 1
        })],
    })
}

/// The cases of a comparison that reads its operands in two's complement.
pub(super) const SIGNED_GREATER_THAN: &str = "A > B, signed";

/// A greater-than comparator's every case: whether A is greater than B,
/// both unsigned or both in two's complement, whichever it gets more
/// right, unsigned for a tie, on its one output line. The two differ only
/// in each operand's top bit being inverted. It has no control line.
pub(super) fn greater_than(interface: &mut Interface) -> Result<Spec> {
    let (a, b, out) = comparison(interface, "A > B")?;
    let width = interface.inputs[a].bits.len();
    Ok(Spec {
        bench: Bench::new(vec![a, b], vec![out], "A > B"),
        kinds: vec![
            Kind::new("A > B", |case| Value::from(case[0] > case[1]))
                .reading(Reading::GreaterThan { signed: false }),
            Kind::new(SIGNED_GREATER_THAN, move |case| {
                Value::from(
                    sign_extended(case[0], width)
                        > sign_extended(case[1], width),
                )
            })
            .reading(Reading::GreaterThan { signed: true }),
        ],
    })
}

/// An equality comparator's every case: whether A equals B, on its one
/// output line. It has no control line.
pub(super) fn equality(interface: &mut Interface) -> Result<Spec> {
    let (a, b, out) = comparison(interface, "A = B")?;
    Ok(Spec {
        bench: Bench::new(vec![a, b], vec![out], "A = B"),
        kinds: vec![Kind::new("A = B", |case| Value::from(case[0] == case[1]))],
    })
}

/// A comparison's operands and one output, which an unsigned output shows
/// as `result`, such as `A > B`, named so.
fn comparison(
    interface: &mut Interface,
    result: &str,
) -> Result<(usize, usize, usize)> {
    let operands: Vec<usize> = (0..interface.inputs.len()).collect();
    let (a, b, out) = one_line(interface, &operands)?;
    if !interface.outputs[out].labelled {
        result.clone_into(&mut interface.outputs[out].name);
    }
    Ok((a, b, out))
}

/// `n`, of `width` bits, read in two's complement.
pub(super) fn sign_extended(n: Value, width: usize) -> i128 {
    let unused = Value::BITS as usize - width;
    (n << unused).cast_signed() >> unused
}

/// The ports of a build of two operands, `operands` by their place in its
/// interface, of one width, and one output of one line: A, B, and that
/// output. A build of another shape is broken.
fn one_line(
    interface: &Interface,
    operands: &[usize],
) -> Result<(usize, usize, usize)> {
    let &[a, b] = operands else {
        broken!("Operands: expected 2, found {}", operands.len());
    };
    let (a_bits, b_bits) = (
        interface.inputs[a].bits.len(),
        interface.inputs[b].bits.len(),
    );
    if a_bits != b_bits {
        broken!(
            "Operands: expected A and B the same width, found {a_bits} and {b_bits} bits"
        );
    }
    let &[out] = (0..interface.outputs.len()).collect::<Vec<_>>().as_slice()
    else {
        broken!("Outputs: expected 1, found {}", interface.outputs.len());
    };
    if interface.outputs[out].bits.len() != 1 {
        broken!(
            "Output: expected 1 bit, found {}",
            interface.outputs[out].bits.len()
        );
    }
    Ok((a, b, out))
}

/// An adder's or subtractor's ports, by their place in its interface: its
/// carry in and carry out are a subtractor's borrow in and borrow out.
pub(super) struct AdderPorts {
    pub a: usize,
    pub b: usize,
    pub carry_in: Option<usize>,
    pub sum: usize,
    pub carry_out: Option<usize>,
}

/// An adder's or subtractor's ports, as `op` says. Its one control
/// line, if any, is its carry or borrow in and its one status line its
/// carry or borrow out, signed or not; a sign on either must say so. An
/// unsigned one is named for its role here.
pub(super) fn adder_ports(
    interface: &mut Interface,
    op: &Arithmetic,
) -> Result<AdderPorts> {
    let carry_in = adder_line(&mut interface.inputs, Role::Control, op, true)?;
    let carry_out =
        adder_line(&mut interface.outputs, Role::Status, op, false)?;
    let operands: Vec<usize> = (0..interface.inputs.len())
        .filter(|&i| Some(i) != carry_in)
        .collect();
    let &[a, b] = operands.as_slice() else {
        broken!("Operands: expected 2, found {}", operands.len());
    };
    let buses: Vec<usize> = (0..interface.outputs.len())
        .filter(|&i| Some(i) != carry_out)
        .collect();
    let &[sum] = buses.as_slice() else {
        broken!("Outputs: expected 1 bus, found {}", buses.len());
    };
    // The output may hold the carry or borrow as its top bit when there is
    // no line for it.
    let bits = |port: &Port| port.bits.len();
    let (a_bits, b_bits) =
        (bits(&interface.inputs[a]), bits(&interface.inputs[b]));
    // One bit is a slice of a wider build, which its carry in chains;
    // without it, its one output bit is A xor B, an XOR gate's. Its carry
    // out, as a wider build's, may be left out. One hex digit is four bits,
    // a whole adder without it.
    let digits = interface.inputs[a].signal_strength;
    if a_bits == 1 && !digits && carry_in.is_none() {
        broken!("{}: expected on a 1-bit slice, found none", op.line_in[0]);
    }
    let sum_bits = bits(&interface.outputs[sum]);
    let carry_bit = usize::from(carry_out.is_none());
    if a_bits != b_bits {
        broken!(
            "Operands: expected A and B the same width, found {a_bits} and {b_bits} bits"
        );
    }
    if !(a_bits..=a_bits + carry_bit).contains(&sum_bits) {
        if carry_bit == 1 {
            broken!(
                "Output: expected {a_bits} or {} bits, found {sum_bits}",
                a_bits + 1
            );
        }
        broken!("Output: expected {a_bits} bits, found {sum_bits}");
    }
    Ok(AdderPorts {
        a,
        b,
        carry_in,
        sum,
        carry_out,
    })
}

/// The one line of `role` among `ports`, if there is one, `op`'s line in
/// when `into` holds, else its line out: unsigned, when it takes its role's
/// first name, or signed with one of its names. More than one, or a sign
/// naming something else, is broken.
fn adder_line(
    ports: &mut [Port],
    line_role: Role,
    op: &Arithmetic,
    into: bool,
) -> Result<Option<usize>> {
    let (names, what) = if into {
        (op.line_in, "control")
    } else {
        (op.line_out, "status")
    };
    let name = names[0];
    let lines: Vec<usize> = (0..ports.len())
        .filter(|&i| ports[i].role == Some(line_role))
        .collect();
    let count: usize = lines.iter().map(|&i| ports[i].bits.len()).sum();
    if count > 1 {
        broken!("{name}: expected 1, found {count} {what} lines");
    }
    let Some(&line) = lines.first() else {
        return Ok(None);
    };
    let port = &mut ports[line];
    // A sign may name it inverted, as `!cin` does, which the test reads it
    // either way round to find; it goes by its role's first name.
    let plain = unnegated(&port.name);
    if !port.labelled || names.contains(&plain) && plain != port.name {
        names[0].clone_into(&mut port.name);
    } else if !names.contains(&plain) {
        let either = names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(" or ");
        broken!(
            "Sign on the {what} line: expected {either}, found \"{}\"",
            port.name
        );
    }
    Ok(Some(line))
}

/// A line's name `name` without what says it reads inverted, as a sign
/// writes it: a leading `!`, `~`, `/`, or `not `, or a trailing `'`.
fn unnegated(name: &str) -> &str {
    let name = name.trim();
    ["!", "~", "/", "not "]
        .iter()
        .find_map(|not| name.strip_prefix(not))
        .or_else(|| name.strip_suffix('\''))
        .map_or(name, str::trim)
}

/// The adder's test, which a hex adder's, a subtractor's, and an inverted
/// adder's builds get too: its kinds name the lines it reads inverted.
pub(super) const ADDER: BySpec =
    BySpec::stacked(|_, interface| adder(interface), super::stacks::adder)
        .reading(|run| run.inverted = run.adder_variant().lines(run))
        .patterned();

/// A carry out's test: its copies chain as an adder's do.
pub(super) const CARRY_OUT: BySpec = BySpec::stacked(
    |_, interface| carry_out(interface),
    |data| super::stacks::chained(data, Test::CarryOut),
);

pub(super) const GREATER_THAN: BySpec =
    BySpec::spec(|_, interface| greater_than(interface));

pub(super) const EQUALITY: BySpec =
    BySpec::spec(|_, interface| equality(interface));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interface;

    /// A subtractor's borrow out may read inverted too, as an adder's carry
    /// out may: each subtract is tried with it either way.
    #[test]
    fn a_borrow_out_may_read_inverted() {
        let subtracts: Vec<(bool, bool)> = Variant::all(true, true)
            .into_iter()
            .filter(|v| v.subtract)
            .map(|v| (v.carry_in, v.carry_out))
            .collect();
        assert_eq!(
            subtracts,
            [(false, false), (false, true), (true, false), (true, true)]
        );
        let inverted = Variant {
            subtract: true,
            carry_out: true,
            ..Variant::default()
        };
        // 3 − 5 borrows, so its borrow out, inverted, reads off.
        assert_eq!(inverted.apply(&[3, 5, 0], 4) >> 4 & 1, 0);
        assert_eq!(inverted.name(None), "A − B, carry out inverted");
    }

    /// An adder's carry out may read inverted, its sum as it is, as a
    /// carry-cancel adder's gives it a tick sooner; an inverted adder's
    /// sum reads inverted, its carry out either way.
    #[test]
    fn a_carry_out_may_read_inverted() {
        let add = |carry_out, sum| Variant {
            sum,
            carry_out,
            ..Variant::default()
        };
        // 200 + 100 is 300: 44 and a carry, 256, in 8 bits; 44 inverted
        // is 211.
        let case: Case = [200, 100, 0];
        assert_eq!(add(false, false).apply(&case, 8), 300);
        assert_eq!(add(true, false).apply(&case, 8), 44);
        assert_eq!(add(false, true).apply(&case, 8), 467);
        assert_eq!(add(true, true).apply(&case, 8), 211);
        assert!(Variant::all(false, true).contains(&add(true, false)));
        assert!(!Variant::all(false, false).contains(&add(true, false)));
    }

    /// A sign may name a line inverted, as `!cin` does, and still name it.
    #[test]
    fn a_sign_may_name_a_line_inverted() {
        for sign in ["!cin", "~cin", "/cin", "not cin", "cin'", "cin"] {
            assert_eq!(unnegated(sign), "cin", "{sign}");
        }
        assert_eq!(unnegated("carry in"), "carry in");
    }

    /// A port of `bits` bits named `name`, of `role`.
    fn port(name: &str, role: Role, labelled: bool, bits: usize) -> Port {
        Port {
            name: name.to_owned(),
            role: Some(role),
            labelled,
            bits: (0..bits)
                .map(|_| interface::Bit {
                    pos: [0, 0, 0],
                    entry: Some(crate::schem::Direction::South),
                    hard: false,
                    inverted: false,
                })
                .collect(),
            strength: 1,
            words: Vec::new(),
            signal_strength: false,
        }
    }

    fn adder(a: usize, b: usize, output: usize, carry_out: bool) -> Interface {
        let mut outputs = vec![port("output", Role::Output(0), false, output)];
        if carry_out {
            outputs.push(port("carry out", Role::Status, true, 1));
        }
        Interface {
            inputs: vec![
                port("A", Role::Operand(0), false, a),
                port("B", Role::Operand(1), false, b),
            ],
            outputs,
            binary_outputs: false,
        }
    }

    #[test]
    fn only_an_extra_high_bit_becomes_a_carry_out() {
        for width in [2, 4, 8, 16] {
            for (bits, separate) in
                [(width, false), (width, true), (width + 1, false)]
            {
                let mut bus = adder(width, width, bits, separate);
                bus.outputs[0].bits.last_mut().unwrap().pos = [7, 16, 3];
                super::adder(&mut bus).unwrap();
                assert_eq!(bus.outputs[0].bits.len(), width);
                if separate || bits > width {
                    assert_eq!(bus.outputs.len(), 2);
                    let carry = &bus.outputs[1];
                    assert!(carry.status());
                    assert_eq!(carry.name, "carry out");
                    assert_eq!(carry.bits.len(), 1);
                    if !separate {
                        assert_eq!(carry.bits[0].pos, [7, 16, 3]);
                    }
                } else {
                    assert_eq!(bus.outputs.len(), 1);
                }
            }
        }
    }

    #[test]
    fn an_adder_whose_operands_and_output_differ_in_width_is_broken() {
        let broken = |mut interface: Interface| {
            adder_ports(&mut interface, &ADD).err().is_some_and(|err| {
                err.downcast_ref::<crate::simulate::Broken>().is_some()
            })
        };
        assert!(!broken(adder(8, 8, 8, true)));
        assert!(broken(adder(8, 7, 8, true)));
        assert!(broken(adder(8, 8, 9, true)));
        // Without a carry out line, the output holds the carry on top.
        assert!(!broken(adder(8, 8, 9, false)));
    }

    #[test]
    fn an_adders_lone_lines_are_its_carries_signed_or_not() {
        let ports = |mut interface: Interface| {
            let ports = adder_ports(&mut interface, &ADD)?;
            let names = (
                ports.carry_in.map(|i| interface.inputs[i].name.clone()),
                ports.carry_out.map(|o| interface.outputs[o].name.clone()),
            );
            anyhow::Ok(names)
        };
        let carries = |carry_in: Port, carry_out: Port| {
            let mut interface = adder(8, 8, 8, false);
            interface.inputs.push(carry_in);
            interface.outputs.push(carry_out);
            interface
        };
        let unsigned = carries(
            port("unnamed control", Role::Control, false, 1),
            port("unnamed status", Role::Status, false, 1),
        );
        assert_eq!(
            ports(unsigned).unwrap(),
            (Some("carry in".to_owned()), Some("carry out".to_owned()))
        );
        let signed = carries(
            port("cin", Role::Control, true, 1),
            port("cout", Role::Status, true, 1),
        );
        assert_eq!(
            ports(signed).unwrap(),
            (Some("cin".to_owned()), Some("cout".to_owned()))
        );
        let subtract = carries(
            port("subtract", Role::Control, true, 1),
            port("cout", Role::Status, true, 1),
        );
        assert!(ports(subtract).is_err());
        // A subtractor's are its borrows, signed so or not.
        let mut borrows = carries(
            port("unnamed control", Role::Control, false, 1),
            port("bout", Role::Status, true, 1),
        );
        let found = adder_ports(&mut borrows, &ADD).unwrap();
        assert_eq!(
            (
                borrows.inputs[found.carry_in.unwrap()].name.as_str(),
                borrows.outputs[found.carry_out.unwrap()].name.as_str()
            ),
            ("carry in", "bout")
        );
        let two = carries(
            port("unnamed control", Role::Control, false, 2),
            port("cout", Role::Status, true, 1),
        );
        assert!(ports(two).is_err());
    }
}
