//! How a build stands against its category's test, and how its operands
//! lie.

use std::{fmt, ops::Deref};

use crate::build::tag;

/// Why a build isn't verified as its category: a short sentence about it,
/// in the shape `docs/errors.md` gives, such as `Expected levers, found
/// signal-strength inputs`, and whether its test ran and found it wrong, which makes it
/// failing rather than untested. It reads as its sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    pub why: String,
    pub wrong: bool,
    /// How many of its test's cases it got wrong, and of how many, when its
    /// test just ran; not kept, so `None` for a reason read back.
    pub share: Option<(u64, u64)>,
}

impl Reason {
    /// A reason its test couldn't run, or wasn't.
    pub fn untested(why: impl Into<String>) -> Reason {
        Reason {
            why: why.into(),
            wrong: false,
            share: None,
        }
    }

    /// A reason its test gave, running and finding it wrong.
    pub fn failing(why: impl Into<String>) -> Reason {
        Reason {
            why: why.into(),
            wrong: true,
            share: None,
        }
    }

    /// A reason its test gave, running and getting `wrong` of its `cases`
    /// wrong.
    pub fn failing_in(
        why: impl Into<String>,
        wrong: u64,
        cases: u64,
    ) -> Reason {
        Reason {
            share: Some((wrong, cases)),
            ..Reason::failing(why)
        }
    }

    /// Whether its test ran and got at least a quarter of its cases right:
    /// its lines, which fit its category's in number and width or the test
    /// would not run, read surely enough as its category's that the build
    /// is that, only broken, as a build of another category filed under it
    /// gets nearly every case wrong.
    pub fn mostly_right(&self) -> bool {
        self.share
            .is_some_and(|(wrong, cases)| cases > 0 && wrong * 4 <= cases * 3)
    }
}

impl Deref for Reason {
    type Target = str;

    fn deref(&self) -> &str {
        &self.why
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.why)
    }
}

/// Why a build of a kind that takes hex digits, such as a hex adder, whose
/// inputs are levers is not verified as one.
pub const NO_HEX_INPUTS: &str = "Inputs: expected hex digits, found none";

/// Why an adder whose B is subtracted is not verified as an adder.
pub const SUBTRACTS: &str = "Result: expected A + B, found A − B";

/// Why an adder that adds is not verified as a subtractor.
pub const ADDS: &str = "Result: expected A − B, found A + B";

/// Why an inverted adder is not verified as an adder.
pub const INVERTS_SUM: &str = "Sum: expected as is, found inverted";

/// Why an adder is not verified as an inverted adder.
pub const KEEPS_SUM: &str = "Sum: expected inverted, found as is";

/// Why a build whose inputs take a signal strength, rather than a lever's
/// on or off, is not recognized.
pub const WITHOUT_LEVERS: &str =
    "Inputs: expected levers, found signal-strength inputs";

/// How a build stands against its category's test, which says whether it
/// works: passing, failing, not tested though its category has a test, or
/// of a category with none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    /// Its test got every case right.
    Passing,
    /// Its test ran and got cases wrong.
    Failing,
    /// Its test couldn't run on it, as when its inputs and outputs don't
    /// fit its category's, or never has; `unverified` says why.
    NotTested,
    /// Its category has no test, so nothing says it doesn't work.
    #[default]
    NoTest,
}

impl Status {
    /// How a build stands whose current file's stored result is `outcome`,
    /// as a report's `outcome` names it, `failed` or not, and which is
    /// stored as unverified for `reason`: its result, when it ran or broke,
    /// whatever reason was stored before; else the reason, one its test
    /// found it wrong for failing and any other not tested; else no test.
    /// A result skipped says no more than the reason, as an unverified
    /// build is only tested to say what keeps it from being recognized.
    pub fn of(
        outcome: Option<&str>,
        failed: bool,
        reason: Option<&Reason>,
    ) -> Status {
        match (outcome, reason) {
            (Some("ran"), _) if failed => Status::Failing,
            (Some("ran"), _) => Status::Passing,
            (Some("broken"), _) => Status::NotTested,
            (_, Some(reason)) if reason.wrong => Status::Failing,
            (_, Some(_)) => Status::NotTested,
            (_, None) => Status::NoTest,
        }
    }

    /// Its tag, if it isn't verified.
    pub fn unverified(self) -> Option<tag::Unverified> {
        match self {
            Status::Failing => Some(tag::Unverified::Failing),
            Status::NotTested => Some(tag::Unverified::Untested),
            Status::Passing | Status::NoTest => None,
        }
    }

    /// Its badge, such as `Passing`.
    pub fn label(self) -> &'static str {
        match self {
            Status::Passing => "Passing",
            Status::Failing => "Failing",
            Status::NotTested => "Not tested",
            Status::NoTest => "No test",
        }
    }
}

/// How a build's operands' bits lie, A's and B's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Operands {
    /// Each operand's bits together, as one bus above the other, as most
    /// builds' are, or no two operands.
    #[default]
    Split,
    /// Alternating along one row; see `Kept::interleaved`.
    Interleaved,
}
