//! A build being recognized, and the ways it is read as a kind: from what
//! matching makes of what it was observed doing, or by the kind's probe,
//! each reading judged by the kind's own test.

use super::{
    Recognition,
    bus_drivable::not_bus_drivable,
    cleanup::{shaped, simulatable, unlabelled},
    matching,
    order::Order,
    probe::{
        Fault, alu, digits, floating_point, hex_adder, multiplier, one_operand,
        register, sequential, shifter, try_roles,
    },
    shape::Shape,
};
use crate::{
    category::{Kind, Probe, Probing, Test},
    interface::{
        inspect,
        problem::{Problem, Rule},
    },
    schem::{
        Blocks, Pos,
        lines::{self, Role, Roles},
    },
    simulate,
    standard::orient,
};

/// A build being probed: its file, made simulatable, its blocks, what
/// inspecting them found, and, when levers alone drive it, what it did
/// driven once, which matching reads every kind from.
pub(super) struct Subject {
    data: Vec<u8>,
    pub(super) blocks: Blocks,
    pub(super) report: inspect::Report,
    observed: Option<matching::Observation>,
    /// The operands its author's colours name, which say which of two
    /// interchangeable ones is A; see [`Order`].
    colours: Roles,
}

/// What a probe found: the build's data inputs, its file carrying the
/// roles found, and what it is, in words.
pub(super) type Found = (Vec<Pos>, Vec<u8>, String);

/// What a probe found before it is put in words: the build's data inputs,
/// its file carrying the roles found, and its test's run.
type Probed = (Vec<Pos>, Vec<u8>, simulate::Run);

impl Subject {
    /// The build in `data`, whatever roles it came with left out: its
    /// roles are what probing finds.
    pub(super) fn of(data: &[u8]) -> anyhow::Result<Subject> {
        let data = simulatable(&lines::without(data)?)?;
        let blocks = Blocks::read(&data)?;
        let report = inspect::inspect(&blocks);
        let observed = matching::observe(&blocks, &report).ok();
        let colours = crate::recognize::colours::operand_marks(&blocks);
        Ok(Subject {
            data,
            blocks,
            report,
            observed,
            colours,
        })
    }

    /// Which of two interchangeable operands is A; see [`Order`].
    pub(super) fn order(&self) -> Order<'_> {
        Order::coloured(&self.colours)
    }

    /// What is wrong with its inputs and outputs, which keeps it from
    /// being probed at all.
    pub(super) fn problems(&self) -> anyhow::Result<Vec<Problem>> {
        let mut problems: Vec<Problem> =
            self.report.faults().cloned().collect();
        if problems.is_empty() {
            problems.extend(not_bus_drivable(&self.data)?.into_iter().map(
                |lever| {
                    Problem::new(
                        Rule::NotBusDrivable,
                        vec![lever],
                        "Lever at {}: expected room for a repeater in its place, found none",
                        &[lever],
                    )
                },
            ));
        }
        Ok(problems)
    }

    /// It recognized as nothing, for `problems`, its file carrying the
    /// roles its shape gives it.
    pub(super) fn unrecognized(&self, problems: Vec<Problem>) -> Recognition {
        Recognition {
            file: shaped(&self.data),
            found: None,
            read: false,
            problems,
            lines: self.report.summary(),
        }
    }

    /// It recognized as a `kind`, as `found` has it, unless a data input
    /// found has a block behind its lever, which only a control line's
    /// may.
    pub(super) fn accept(&self, kind: Kind, found: Found) -> Recognition {
        let (data_inputs, file, found) = found;
        let file = carry_on_top(kind, &file).unwrap_or(file);
        let faults = self.report.data_faults(&data_inputs);
        if !faults.is_empty() {
            return self.unrecognized(faults);
        }
        Recognition {
            file,
            found: Some(found),
            read: true,
            problems: Vec::new(),
            lines: self.report.summary(),
        }
    }

    /// It read as a kind matching reads, or a register, its buses bent
    /// too, as operands split in two or outputs unevenly spaced, every case
    /// right: the first such kind, of those probing tries, or only the kind
    /// `meant`, and what was found, its I/O unaligned. Each reading whose
    /// test ran and got cases wrong, a failing one, has its fault take the
    /// place among `faults` of its kind's strict reading's that couldn't
    /// run, so it is shown as the kind it is; as does a register's, whose
    /// loose reading gets as far as its strict one and further.
    pub(super) fn loose(
        &self,
        meant: Option<Kind>,
        faults: &mut Vec<(Kind, Fault)>,
    ) -> anyhow::Result<Option<(Kind, Found)>> {
        let shape = Shape::of(&self.report);
        for &(kind, how, test) in &Kind::probed() {
            let bends = matches!(how, Probe::Matched | Probe::Register);
            let fits = match meant {
                Some(meant) => meant == kind,
                None => shape.could_be(kind, how, test),
            };
            if !bends || !fits {
                continue;
            }
            match self.probe(kind, how, test, true, self.order())? {
                Ok(found) => return Ok(Some((kind, found))),
                Err(fault) if fault.ran() || how == Probe::Register => {
                    match faults.iter().position(|(k, _)| *k == kind) {
                        Some(i) if !faults[i].1.ran() => faults[i].1 = fault,
                        Some(_) => {}
                        None => faults.push((kind, fault)),
                    }
                }
                Err(_) => {}
            }
        }
        Ok(None)
    }

    /// It as matching reads it where no kind's own test judges that
    /// reading, as an ALU's, whose test reads its operations from signs:
    /// as the kind `meant`, if one is, or else any, its lines read as the
    /// conventions don't lay them, every case observed right; what it
    /// found, and the file carrying its roles, its signs taken out as
    /// probing's are. `None` when there is no such reading, or it keeps
    /// the conventions, which probing would have found, or it is of a
    /// kind matching is probed by, which [`Subject::loose`] has judged.
    pub(super) fn unaligned(
        &self,
        meant: Option<Kind>,
    ) -> anyhow::Result<Option<(matching::Match, Vec<u8>)>> {
        let Some(found) = self.observed.as_ref().and_then(|observed| {
            matching::read_as(None, &self.blocks, observed, true, self.order())
        }) else {
            return Ok(None);
        };
        let kind = found.kind.probed_as();
        let judged = matches!(
            kind.facts().probe,
            Probing::Tried {
                how: Probe::Matched,
                ..
            }
        );
        let fits = meant.is_none_or(|meant| meant == kind);
        if found.wrong > 0 || found.conventional || !fits || judged {
            return Ok(None);
        }
        let file = lines::with(&self.data, Some(&found.roles()))?;
        let file = unlabelled(found.kind, &file)?;
        Ok(Some((found, file)))
    }

    /// It probed as a `kind`, `how` its row says, by its `test`: what was
    /// found, its signs taken out but those its test reads, or why it is
    /// not one. With `loose`, its lines may bend the conventions; of two
    /// operands its test passes either way round, A is as `order`
    /// prefers.
    pub(super) fn probe(
        &self,
        kind: Kind,
        how: Probe,
        test: Test,
        loose: bool,
        order: Order,
    ) -> anyhow::Result<Result<Found, Fault>> {
        let probed = match how {
            Probe::Matched => self.matched(kind, test, loose, order),
            _ => self.probed(how, test, loose, order),
        };
        let (inputs, file, run) = match probed {
            Ok(probed) => probed,
            Err(fault) => return Ok(Err(fault)),
        };
        // An adder is one or a subtractor, and a hex adder adds or
        // subtracts digits.
        let named = match kind {
            Kind::Adder => run.adder_category(false),
            Kind::HexAdder => run.adder_category(true),
            _ => kind,
        };
        let found = format!(
            "{}: all {} cases right, {}",
            named.a(),
            run.cases,
            run.pattern
        );
        let file = unlabelled(kind, &file)?;
        if named == Kind::Adder
            && !run.adder_variant().carry_in
            && let &[a, b] = inputs.as_slice()
            && run.inputs.len() == 3
            && run.outputs.len() == 2
            && let Some((operands, stacked)) =
                self.stacking_carry(&file, [a, b], order)?
        {
            return Ok(Ok((operands, stacked, found)));
        }
        Ok(Ok((inputs, file, found)))
    }

    /// A one-bit full adder gives the same sum and carry for every
    /// permutation of its three inputs. Keep the matched reading if it
    /// stacks, otherwise try each operand as the incoming carry. Test in
    /// the orientation publishing will use, but keep the uploaded positions.
    fn stacking_carry(
        &self,
        file: &[u8],
        [first, second]: [Pos; 2],
        order: Order,
    ) -> anyhow::Result<Option<(Vec<Pos>, Vec<u8>)>> {
        let Some(mut roles) = lines::of(file)? else {
            return Ok(None);
        };
        let Some((&carry, _)) =
            roles.0.iter().find(|(_, role)| **role == Role::Control)
        else {
            return Ok(None);
        };
        let stacks = |data: &[u8]| -> anyhow::Result<bool> {
            let (laid, _) = orient::orient(data)?;
            Ok(Test::Adder
                .stacking(&laid)
                .is_some_and(|s| !s.directions().is_empty()))
        };
        if stacks(file)? {
            return Ok(None);
        }
        for (next, other) in [(first, second), (second, first)] {
            let ([a], [b]) = order.of([carry], [other]);
            if !self.report.data_faults(&[a, b]).is_empty() {
                continue;
            }
            roles.mark(Role::Operand(0), [&a]);
            roles.mark(Role::Operand(1), [&b]);
            roles.mark(Role::Control, [&next]);
            let candidate = lines::with(file, Some(&roles))?;
            if stacks(&candidate)? {
                return Ok(Some((vec![a, b], candidate)));
            }
        }
        Ok(None)
    }

    /// It read as a `kind` the way matching reads it from what it was
    /// observed doing, bent buses too with `loose`, and judged by the
    /// kind's `test`. Where no reading's test runs, it is read plainly,
    /// see [`plain_roles`], so its test says what is wrong with its lines
    /// in its own words.
    fn matched(
        &self,
        kind: Kind,
        test: Test,
        loose: bool,
        order: Order,
    ) -> Result<Probed, Fault> {
        let found = self.observed.as_ref().and_then(|observed| {
            matching::read_as(Some(kind), &self.blocks, observed, loose, order)
        });
        let read = match &found {
            Some(found) => self
                .judged(test, found)?
                .map(|(file, run)| (found.data_inputs(), file, run)),
            None => Err(Fault::Unfit(String::new())),
        };
        match read {
            Ok(found) => Ok(found),
            Err(fault) if fault.ran() => Err(fault),
            Err(fault) => {
                let (roles, operands) = plain_roles(kind, &self.report, order);
                match try_roles(&self.data, &roles, test, true)? {
                    Ok((file, run)) => Ok((operands, file, run)),
                    Err(plain) => Err(fault.nearer(plain)),
                }
            }
        }
    }

    /// What `test` makes of it read as `found` reads it, each bus in the
    /// order matching found it in: the file carrying its roles and the
    /// run, every case right; else the test's fault, from a quick look
    /// when that gets a case wrong, so a wide build read as what it isn't
    /// is never run through every case. A file that can't be given its
    /// roles fails the outer result.
    fn judged(
        &self,
        test: Test,
        found: &matching::Match,
    ) -> Result<Result<(Vec<u8>, simulate::Run), Fault>, Fault> {
        // Written only for a try that ran, as writing a large build's file
        // takes longer than most tries do.
        let file = || {
            lines::with(&self.data, Some(&found.roles()))
                .map_err(|err| Fault::Unfit(err.to_string()))
        };
        let quick = found.interface(&self.blocks);
        match test.check_with(&self.blocks, quick, true) {
            Ok(run) if run.wrong == 0 => {}
            Ok(run) => return Ok(Err(Fault::wrong(&run, &file()?))),
            Err(err) => return Ok(Err(Fault::not_run(&err))),
        }
        let interface = found.interface(&self.blocks);
        Ok(match test.check_with(&self.blocks, interface, false) {
            Ok(run) if run.wrong == 0 => Ok((file()?, run)),
            Ok(run) => Err(Fault::wrong(&run, &file()?)),
            Err(err) => Err(Fault::not_run(&err)),
        })
    }

    /// It probed `how` a kind matching does not read is probed, by its
    /// `test`, its operands in `order`; a register's bent output lines read
    /// as one bus with `loose`.
    fn probed(
        &self,
        how: Probe,
        test: Test,
        loose: bool,
        order: Order,
    ) -> Result<Probed, Fault> {
        let (data, blocks, report) = (&self.data, &self.blocks, &self.report);
        match how {
            Probe::Matched => unreachable!("see `Subject::matched`"),
            Probe::HexAdder => hex_adder(data, blocks, report, test, order)
                .map(|probed| (probed.digits, probed.file, probed.run)),
            Probe::Digits => digits(data, blocks, report, test)
                .map(|probed| (probed.digits, probed.file, probed.run)),
            Probe::Register => register(data, report, test, loose)
                .map(|probed| (probed.data_in, probed.file, probed.run)),
            Probe::Shifter => shifter(data, report)
                .map(|probed| (probed.a, probed.file, probed.run)),
            Probe::Alu => alu(data, report, order).map(|probed| {
                ([probed.a, probed.b].concat(), probed.file, probed.run)
            }),
            Probe::FloatingPoint => {
                floating_point(data, blocks, report, test, order)
            }
            Probe::Multiplier => {
                multiplier(data, report, order).map(|probed| {
                    let inputs = [probed.a, probed.b, probed.c].concat();
                    (inputs, probed.file, probed.run)
                })
            }
            Probe::OneOperand(line) => one_operand(data, report, test, line)
                .map(|probed| (probed.a, probed.file, probed.run)),
            Probe::Sequential => sequential(data, report, test)
                .map(|probed| (probed.data, probed.file, probed.run)),
        }
    }
}

/// `file`, a reading of a build of `kind`, with the top bit of an adder's
/// output marked its carry out where the output is one bit wider than A
/// and it has no carry out line: a sum is as wide as its operands, and the
/// bit beyond them the carry, as a 10-bit adder's eleventh output is.
fn carry_on_top(kind: Kind, file: &[u8]) -> anyhow::Result<Vec<u8>> {
    let adds = matches!(
        kind,
        Kind::Adder | Kind::HexAdder | Kind::Subtractor | Kind::InvertedAdder
    );
    let blocks = Blocks::read(file)?;
    let (true, Some(roles)) = (adds, blocks.roles.as_ref()) else {
        return Ok(file.to_vec());
    };
    let found = crate::interface::read(&blocks);
    let role = |port: &&crate::interface::Port, role| port.role == Some(role);
    let a = found.inputs.iter().find(|p| role(p, Role::Operand(0)));
    let sums: Vec<_> = found
        .outputs
        .iter()
        .filter(|p| role(p, Role::Output(0)))
        .collect();
    let status = found.outputs.iter().any(|p| role(&p, Role::Status));
    match (a, sums.as_slice()) {
        (Some(a), [sum])
            if !status
                && !a.signal_strength
                && sum.bits.len() == a.bits.len() + 1 =>
        {
            let mut roles = roles.clone();
            if let Some(top) = sum.bits.last() {
                roles.mark(Role::Status, [&top.pos]);
            }
            lines::with(file, Some(&roles))
        }
        _ => Ok(file.to_vec()),
    }
}

/// The roles of `report`'s lines read plainly as a `kind`, with its data
/// inputs: as many of its widest runs of levers as the kind takes operands
/// its operands, A as `order` prefers, and every other lever a control
/// line; its widest run of outputs its output, and every other a status
/// line.
fn plain_roles(
    kind: Kind,
    report: &inspect::Report,
    order: Order,
) -> (Roles, Vec<Pos>) {
    let widest = |runs: &[inspect::Run]| {
        let mut runs: Vec<inspect::Run> = runs.to_vec();
        runs.sort_by_key(|run| std::cmp::Reverse(run.bits.len()));
        runs
    };
    let inputs = widest(&report.inputs);
    let takes = matching::operands(kind).min(inputs.len());
    let (operands, controls) = inputs.split_at(takes);
    let mut roles = Roles::default();
    match operands {
        [a, b] => {
            let (a, b) = order.of(&a.bits, &b.bits);
            roles.mark(Role::Operand(0), a);
            roles.mark(Role::Operand(1), b);
        }
        _ => {
            for (n, run) in (0..).zip(operands) {
                roles.mark(Role::Operand(n), &run.bits);
            }
        }
    }
    for run in controls {
        roles.mark(Role::Control, &run.bits);
    }
    let outputs = widest(&report.outputs);
    if let Some((output, status)) = outputs.split_first() {
        roles.mark(Role::Output(0), &output.bits);
        for run in status {
            roles.mark(Role::Status, &run.bits);
        }
    }
    let data = operands.iter().flat_map(|run| run.bits.clone()).collect();
    (roles, data)
}
