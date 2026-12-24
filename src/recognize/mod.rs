//! Telling what a build is: its inputs and outputs, what each part is for,
//! which category it belongs to, why it isn't verified, and the colours it
//! is shown in.
//!
//! [`recognize`] is the way in. It tries a build as each kind in turn, see
//! `recognition`, reading its lines one of two ways, see `subject`: a
//! stateless build driven by levers by [`matching`], from what it does
//! driven once, and any other kind by a probe of its own, in [`probe`].
//! Neither of those two uses the other, or anything of how the kinds are
//! tried.

mod binary;
pub mod bus_drivable;
mod cleanup;
pub mod colouring;
pub mod colours;
#[cfg(test)]
mod fixtures;
pub mod guide;
pub mod matching;
pub mod order;
pub mod palette;
pub mod probe;
mod recognition;
pub mod roles;
mod shape;
mod subject;

pub use recognition::{
    kept_roles, recognize, recognize_as, recognize_watched, reprobe,
};

use crate::interface::problem::Problem;

/// What the check by function makes of an uploaded file: the file carrying
/// its roles, see [`crate::schem::lines`], always: those of the category
/// it is recognized as; when none, the closest try's, when that try ran
/// and got cases wrong, so its test shows which, its signs taken out as
/// a build found as that kind has them; else those its shape gives it. So
/// every step after reads its lines from the roles, however the file is
/// turned, and none guesses them again. Then what was found, and what only
/// its author can put right. Its blocks keep their colours.
pub struct Recognition {
    pub file: Vec<u8>,
    pub found: Option<String>,
    /// Whether its roles are a category's reading: the one it was
    /// recognized as, or the closest try, which ran and got cases wrong.
    /// Else they are only those its shape gives it, a guess the site
    /// shows in no colours of its own.
    pub read: bool,
    pub problems: Vec<Problem>,
    /// Its inputs and outputs as the check found them, in short; see
    /// [`crate::interface::inspect::Report::summary`].
    pub lines: String,
}
