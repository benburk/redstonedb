//! A message to a builder as every page shows it, in the grammar of
//! [`crate::interface::message`]: its level, its subject in bold, what was
//! expected and what went wrong, where, and what to do.

use maud::{Markup, html};

use crate::interface::message::{Level, split};

/// The tone a level is shown in; see the `tone-` classes.
fn tone(level: Level) -> &'static str {
    match level {
        Level::Error => "tone-bad",
        Level::Limit => "tone-warn",
        Level::Note => "tone-plain",
    }
}

/// `text`, a message at `level`, with the places it is, `at`, and what to
/// do, `fix`, each on a line of its own when there is one.
pub(crate) fn message(
    level: Level,
    text: &str,
    at: &[String],
    fix: Option<Markup>,
) -> Markup {
    let (subject, said) = split(text);
    html! {
        div class="message flex flex-col gap-0.5" {
            p {
                span class={ "mr-1.5 rounded-full px-1.5 py-px text-meta font-medium " (tone(level)) } {
                    (level.label())
                }
                @if let Some(subject) = subject {
                    strong { (subject) ": " }
                }
                (said)
            }
            @if !at.is_empty() {
                p class="font-mono text-meta text-muted" { "at: " (at.join(", ")) }
            }
            @if let Some(fix) = fix {
                p class="text-meta text-muted" { "fix: " (fix) }
            }
        }
    }
}
