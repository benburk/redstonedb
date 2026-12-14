//! The report form on a build's page and its answers.

use maud::{Markup, html};

use crate::{
    account::User,
    web::{
        build::report::{DETAILS_LIMIT, EVIDENCE_LIMIT, Fields, REASONS},
        ui::{PAGE_TITLE, SECTION_TITLE, dialog, layout},
    },
};

pub(super) fn dialog(path: &str) -> Markup {
    html! {
        dialog id="report-build" aria-labelledby="report-build-heading" class="dialog w-full max-w-form" {
            h2 id="report-build-heading" class={ (SECTION_TITLE) " mb-4" } { "Report build" }
            (form(path, &Fields::default(), true))
        }
    }
}

fn form(path: &str, fields: &Fields, in_dialog: bool) -> Markup {
    let action = format!("{path}/report");
    html! {
        form action=(action) method="post" class="flex flex-col gap-4"
            fx-action=[in_dialog.then_some(&action)] fx-method=[in_dialog.then_some("post")]
            fx-target=[in_dialog.then_some("#report-feedback")] fx-swap=[in_dialog.then_some("innerHTML")]
            data-close-when-done[in_dialog] {
            label class="field" {
                span { "Reason" }
                select name="reason" required autofocus[in_dialog] class="input" {
                    option value="" disabled selected[fields.reason.is_empty()] { "Choose a reason" }
                    @for (value, label) in REASONS {
                        option value=(value) selected[fields.reason == *value] { (label) }
                    }
                }
            }
            label class="field" {
                span { "Explanation" }
                textarea name="details" rows="4" maxlength=(DETAILS_LIMIT) required class="input py-2 leading-prose" { (fields.details) }
            }
            label class="field" {
                span { "Evidence URL " span class="text-muted" { "(optional)" } }
                input name="evidence" type="url" maxlength=(EVIDENCE_LIMIT) value=(fields.evidence)
                    placeholder="https://" class="input";
            }
            div {
                @if in_dialog {
                    div id="report-feedback" role="alert" {}
                }
                div class="flex items-center gap-4" {
                    button type="submit" class="btn btn-primary" { "Submit report" }
                    @if in_dialog {
                        (dialog::close("report-build", "Cancel"))
                    } @else {
                        a href=(path) class="btn btn-quiet" { "Back to build" }
                    }
                }
            }
        }
    }
}

pub(super) fn error(message: &str) -> Markup {
    html! { p class="mb-3 text-danger" { (message) } }
}

pub(super) fn page(
    user: &User,
    path: &str,
    message: &str,
    retry: Option<&Fields>,
) -> Markup {
    layout::base(
        Some(user),
        "Report build",
        path,
        &html! {
            section class="max-w-form" {
                h1 class={ (PAGE_TITLE) " mb-4" } { "Report build" }
                @if let Some(fields) = retry {
                    (error(message))
                    (form(path, fields, false))
                } @else {
                    p class="mb-4" { (message) }
                    a href=(path) class="btn btn-quiet" { "Back to build" }
                }
            }
        },
    )
}
