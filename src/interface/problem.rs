//! Why a build isn't verified, one problem at a time: the rule it breaks,
//! what is wrong in a sentence, and where. The rule says how to fix it, as
//! a good compiler error does, and which section of the Build Analysis
//! page pictures it, so nothing reads a sentence to tell what it means.

use serde::{Deserialize, Serialize};

use crate::schem::Pos;

/// A rule a build breaks, or a way it falls short of its category.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    NoInputs,
    NoOutputs,
    /// A signal-strength input with nothing under it in the file.
    InputAtBottom,
    ConflictingInputStrength,
    /// An output with nothing under it in the file.
    OutputAtBottom,
    /// A lever or button on the top or bottom of its block that also
    /// powers what an input's lever may not, so it is read as no input.
    SwitchOnTopOrBottom,
    /// A lever or button on the top or bottom of its block, where no
    /// repeater fits to let a bus drive it: fine on a control line, but
    /// not on a data input; no fault until its line's role is known.
    DataSwitchOnTopOrBottom,
    InputBlockNotSolid,
    SwitchTouchesRedstone,
    InputBlockWiring,
    SharedInputOutput,
    InputDrivesNothing,
    /// A repeater with air behind it, which nothing can power: an input
    /// missing its lever and the block it hangs on.
    RepeaterWithoutInput,
    /// A block under a lever, where a repeater would stand to let a bus
    /// drive the input.
    NoRoomForRepeater,
    /// A block behind a lever, where a bus's driver would feed the
    /// repeater put in its place: fine on a control line, which a lever
    /// or button drives, but not on a data input, which a bus may drive;
    /// no fault until its line's role is known.
    BlockBehindLever,
    NotBusDrivable,
    /// Lines that aren't those of a kind that takes hex digits, such as a
    /// hex adder's.
    HexLines,
    /// No line of levers as wide as the build, for an operand.
    Buses,
    /// An input that takes a signal strength where its category takes
    /// levers.
    WithoutLevers,
    /// A register's cells without a lever writing each and a lever
    /// reading it.
    RegisterControls,
    /// A buffer with read levers.
    BufferControls,
    /// Cells without a lever writing each, as when its writes are
    /// buttons.
    WriteControls,
    TooManyControlLines,
    /// Its test ran and got cases wrong.
    WrongCases,
    /// A block the simulator does not model.
    NotSimulated,
    /// It never comes to rest.
    StillChanging,
    /// Simulating it ran past the time the site gives a build; see
    /// `simulate::budget`.
    TookTooLong,
    /// Its lines don't fit its category's, in a way with no more to say
    /// than the sentence does.
    Lines,
    /// Anything else, as a file that can't be read.
    Other,
}

/// How to fix a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Advice {
    /// What to change, in a sentence or two.
    pub fix: &'static str,
    /// The section of the Build Analysis page that pictures the rule, by
    /// its id, such as `data-inputs`.
    pub section: Option<&'static str>,
}

impl Rule {
    /// A short name for the rule, to count problems by.
    pub fn name(self) -> &'static str {
        match self {
            Rule::NoInputs => "no inputs",
            Rule::NoOutputs => "no outputs",
            Rule::InputAtBottom => "input at the bottom",
            Rule::ConflictingInputStrength => "conflicting input strengths",
            Rule::OutputAtBottom => "output at the bottom",
            Rule::SwitchOnTopOrBottom => "switch on top or bottom",
            Rule::DataSwitchOnTopOrBottom => "data input on top or bottom",
            Rule::InputBlockNotSolid => "input block not solid",
            Rule::SwitchTouchesRedstone => "switch touches redstone",
            Rule::InputBlockWiring => "input block wiring",
            Rule::SharedInputOutput => "shared input and output block",
            Rule::InputDrivesNothing => "input drives nothing",
            Rule::RepeaterWithoutInput => "repeater with nothing behind",
            Rule::NoRoomForRepeater => "no room for a repeater",
            Rule::BlockBehindLever => "block behind a lever",
            Rule::NotBusDrivable => "lever not bus-drivable",
            Rule::HexLines => "hex lines",
            Rule::Buses => "buses",
            Rule::WithoutLevers => "inputs without levers",
            Rule::RegisterControls => "register controls",
            Rule::BufferControls => "buffer controls",
            Rule::WriteControls => "write controls",
            Rule::TooManyControlLines => "too many control lines",
            Rule::WrongCases => "wrong cases",
            Rule::NotSimulated => "not simulated",
            Rule::StillChanging => "still changing",
            Rule::TookTooLong => "took too long",
            Rule::Lines => "lines",
            Rule::Other => "other",
        }
    }

    /// Whether it is a fault only on a data input, which a bus may drive.
    pub fn data_only(self) -> bool {
        matches!(self, Rule::BlockBehindLever | Rule::DataSwitchOnTopOrBottom)
    }

    /// How to fix a problem that breaks it; `None` for a rule with
    /// nothing more to say than its problem's sentence.
    pub fn advice(self) -> Option<Advice> {
        self.fix().map(|fix| Advice {
            fix,
            section: self.section(),
        })
    }

    /// The section of the Build Analysis page that pictures it, by its
    /// id, if one does.
    fn section(self) -> Option<&'static str> {
        match self {
            Rule::NoOutputs | Rule::InputAtBottom | Rule::OutputAtBottom => {
                Some("outputs")
            }
            Rule::NoInputs
            | Rule::SwitchOnTopOrBottom
            | Rule::DataSwitchOnTopOrBottom
            | Rule::InputBlockNotSolid
            | Rule::SwitchTouchesRedstone
            | Rule::SharedInputOutput
            | Rule::InputBlockWiring
            | Rule::InputDrivesNothing
            | Rule::RepeaterWithoutInput
            | Rule::NoRoomForRepeater
            | Rule::BlockBehindLever
            | Rule::NotBusDrivable
            | Rule::WithoutLevers
            | Rule::ConflictingInputStrength => Some("data-inputs"),
            Rule::Buses => Some("buses"),
            Rule::HexLines
            | Rule::RegisterControls
            | Rule::BufferControls
            | Rule::WriteControls
            | Rule::TooManyControlLines => Some("per-category"),
            Rule::WrongCases
            | Rule::NotSimulated
            | Rule::StillChanging
            | Rule::TookTooLong
            | Rule::Lines
            | Rule::Other => None,
        }
    }

    /// What to do about it, in one short imperative sentence; or, where
    /// the fault is the site's and not the build's, that there is nothing
    /// to fix. See `docs/messages.md`.
    fn fix(self) -> Option<&'static str> {
        Some(match self {
            Rule::NoInputs => {
                "Put a lever on the side of each input bit's block."
            }
            Rule::NoOutputs => {
                "Put a repeater or comparator facing air on each output \
                 bit's block."
            }
            Rule::InputAtBottom | Rule::OutputAtBottom => {
                "Save the build again with the block under it included."
            }
            Rule::SwitchOnTopOrBottom | Rule::DataSwitchOnTopOrBottom => {
                "Move the lever to the side of its block."
            }
            Rule::InputBlockNotSolid => {
                "Put the lever on a full solid block, such as concrete."
            }
            Rule::SwitchTouchesRedstone => {
                "Move the lever so it touches only its own block."
            }
            Rule::SharedInputOutput => {
                "Move the lever or button to a separate input block."
            }
            Rule::InputBlockWiring => {
                "Wire the input's block in from the side, with no redstone \
                 above or below it."
            }
            Rule::InputDrivesNothing => {
                "Wire the input's block into the circuit, or remove the \
                 input."
            }
            Rule::RepeaterWithoutInput => {
                "Put a block with a lever behind the repeater, or remove \
                 the repeater."
            }
            Rule::NoRoomForRepeater | Rule::BlockBehindLever => {
                "Clear that block so a repeater could replace the lever."
            }
            Rule::NotBusDrivable => {
                "Leave room for a repeater where the lever is."
            }
            Rule::ConflictingInputStrength => {
                "Use one strength for all signs on the same comparator input bus."
            }
            Rule::HexLines => {
                "Give each hex digit a comparator with air behind it, and \
                 the sum a bus of repeaters or comparators facing air."
            }
            Rule::Buses => {
                "Put each input's levers in one evenly spaced line, every \
                 input as wide as A."
            }
            Rule::WithoutLevers => {
                "Put a lever on each input bit's block, or upload it as a \
                 Hex Adder if it takes hex digits."
            }
            Rule::RegisterControls => {
                "Give each cell a write lever and a read lever, or upload \
                 it as a Buffer if it shows its cells all the time."
            }
            Rule::BufferControls => {
                "Remove the read levers, or upload it as a Register."
            }
            Rule::WriteControls => "Replace each write button with a lever.",
            Rule::TooManyControlLines => {
                "Remove every control line but the one its category takes."
            }
            Rule::WrongCases => {
                "Fix the cases listed under Test and upload a new version."
            }
            Rule::NotSimulated => {
                "Nothing to fix in the build: the simulator doesn't model \
                 that block yet. Rebuild without it to have it tested."
            }
            Rule::StillChanging => {
                "Remove any clock or loop that keeps it changing once its \
                 inputs stop."
            }
            Rule::TookTooLong => {
                "Nothing to fix in the build: it is larger than the site \
                 can simulate in its time limit."
            }
            Rule::Lines | Rule::Other => return None,
        })
    }
}

/// Something only a build's author can put right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub rule: Rule,
    /// The blocks at fault, an input's own block first.
    pub at: Vec<Pos>,
    /// What is wrong, in a sentence, naming `places`.
    pub message: String,
    /// The places its sentence names, in the order it names them.
    pub places: Vec<Pos>,
}

/// Where a block is, for a message: x, y, z from the file's corner.
pub fn place(pos: Pos) -> String {
    format!("({}, {}, {})", pos[0], pos[1], pos[2])
}

impl Problem {
    /// A problem that breaks `rule`, at blocks `at`. Each `{}` in
    /// `sentence` stands for one of `places`, in order.
    pub fn new(
        rule: Rule,
        at: Vec<Pos>,
        sentence: &str,
        places: &[Pos],
    ) -> Self {
        let mut message = sentence.to_owned();
        for &pos in places {
            message = message.replacen("{}", &place(pos), 1);
        }
        Problem {
            rule,
            at,
            message,
            places: places.to_vec(),
        }
    }

    /// A problem that breaks `rule`, as `message` says, at no place.
    pub fn said(rule: Rule, message: impl Into<String>) -> Self {
        Problem {
            rule,
            at: Vec::new(),
            message: message.into(),
            places: Vec::new(),
        }
    }

    /// What is wrong, with each place its sentence names left out, as `…`,
    /// so the same fault at five places reads as one kind of problem.
    pub fn kind(&self) -> String {
        let mut kind = self.message.clone();
        for &pos in &self.places {
            kind = kind.replacen(&place(pos), "…", 1);
        }
        kind
    }
}

/// Each kind of problem among `problems` once, with the rule it breaks:
/// as said, at its one place, or as its kind, its places left out, with
/// each place it is, as `Lever at …: expected on the side of its block,
/// found on the bottom` at 16 places.
pub fn grouped<'a>(
    problems: impl IntoIterator<Item = &'a Problem>,
) -> Vec<(String, Rule, Vec<String>)> {
    let mut kinds: Vec<(String, &Problem, Vec<String>)> = Vec::new();
    for problem in problems {
        let kind = problem.kind();
        let places: Vec<String> =
            problem.places.iter().copied().map(place).collect();
        let at = places.join(" → ");
        match kinds.iter_mut().find(|(k, _, _)| *k == kind) {
            Some((_, _, all)) => all.push(at),
            None => kinds.push((kind, problem, vec![at])),
        }
    }
    kinds
        .into_iter()
        .map(|(kind, first, places)| match places.len() {
            1 => (first.message.clone(), first.rule, Vec::new()),
            _ => (kind, first.rule, places),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A problem's sentence names its places, and its kind leaves them out.
    #[test]
    fn a_problem_names_its_places() {
        let problem = Problem::new(
            Rule::SwitchTouchesRedstone,
            vec![[5, 2, 3], [4, 2, 3]],
            "Lever at {}: expected to touch only its block, found a repeater at {}",
            &[[5, 2, 3], [4, 2, 3]],
        );
        assert_eq!(
            problem.message,
            "Lever at (5, 2, 3): expected to touch only its block, found a repeater at (4, 2, 3)"
        );
        assert_eq!(
            problem.kind(),
            "Lever at …: expected to touch only its block, found a repeater at …"
        );
        let plain =
            Problem::said(Rule::Lines, "Outputs: expected some, found none");
        assert_eq!(plain.kind(), "Outputs: expected some, found none");
    }

    /// Every rule a problem can break, but those with nothing more to say,
    /// has advice.
    #[test]
    fn each_rule_has_advice() {
        assert!(Rule::NotBusDrivable.advice().is_some());
        assert!(
            Rule::WrongCases
                .advice()
                .is_some_and(|a| a.section.is_none())
        );
        assert_eq!(Rule::Lines.advice(), None);
        assert_eq!(Rule::Other.advice(), None);
    }
}
