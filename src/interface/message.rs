//! The grammar every message the site shows a builder follows, so each
//! says what was expected and what went wrong, and what to do about it,
//! the same way everywhere; see `docs/messages.md`.
//!
//! A message is `Subject: expected X, found Y`, or `Subject: what
//! happened` where the two halves don't fit: the subject the thing at
//! fault as a builder names it, such as `Output` or `Lever at (3, 1, 0)`.
//! How bad it is, a [`Level`], and what to do, its fix, go beside it,
//! never in its sentence.

/// How much a message matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The build can't be recognized or tested as it stands.
    Error,
    /// It works, but something is held back, as ranking.
    Limit,
    /// Nothing is wrong; something worth knowing, as what the site did.
    Note,
}

impl Level {
    /// The word a page labels it with.
    pub fn label(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Limit => "limit",
            Level::Note => "note",
        }
    }
}

/// The longest a subject runs, past which the text before a colon is a
/// sentence of its own rather than a subject.
const LONGEST_SUBJECT: usize = 48;

/// `message` split as the grammar has it: its subject, its first letter a
/// capital, and what is said of it; `None` for a message with no subject,
/// as one from before the grammar.
pub fn split(message: &str) -> (Option<String>, &str) {
    let Some((subject, said)) = message.split_once(": ") else {
        return (None, message);
    };
    if subject.is_empty()
        || subject.len() > LONGEST_SUBJECT
        || subject.contains(". ")
    {
        return (None, message);
    }
    let mut letters = subject.chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
    let subject = first.unwrap_or_default() + letters.as_str();
    (Some(subject), said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_splits_at_its_subject() {
        assert_eq!(
            split("Output: expected 8 bits, found 9"),
            (Some("Output".to_owned()), "expected 8 bits, found 9")
        );
        assert_eq!(
            split("piston: the simulator doesn't model it"),
            (Some("Piston".to_owned()), "the simulator doesn't model it")
        );
        // A sentence before a colon is no subject.
        let long = "It ran. Then it stopped: for good";
        assert_eq!(split(long), (None, long));
        assert_eq!(split("Copies don't stack"), (None, "Copies don't stack"));
    }
}
