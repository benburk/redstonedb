//! The controls for taking action on the builds shown in a listing.

use maud::{Markup, html};

use crate::{
    account::User,
    build::{Build, Visibility},
    web::{
        browse::{bulk::MAX_EDITS, list_view::Listing, query::HomeQuery},
        build::bulk_download::MAX_BUILDS,
        ui::{
            SECTION_TITLE,
            cards::{CARDS, card_with_control, cards, stacked_note},
            dialog,
        },
    },
};

/// The filtered result cards, with selection for accounts that can act on them.
pub(super) fn results(listing: &Listing, here: &HomeQuery) -> Markup {
    let Some(viewer) = listing.viewer else {
        return cards(listing.shown, listing.noted, listing.viewing);
    };
    let edits = listing.shown.iter().any(|s| viewer.may_edit(s));
    let deletes = listing.shown.iter().any(|s| viewer.may_delete(s));
    html! {
        form id="build-selection" action="/builds/edit" method="post"
            class="mb-4 flex flex-wrap items-center gap-2" data-edit-max=(MAX_EDITS) {
            input type="hidden" name="next" value=(here.href());
            button type="button" class="btn btn-quiet" data-select-all hidden { "Select all shown" }
            button type="button" class="btn btn-quiet" data-clear-selection hidden { "Clear selection" }
            button type="submit" formaction="/builds/download" class="btn btn-quiet" data-download-max=(MAX_BUILDS) {
                "Download ZIP"
            }
            @if edits {
                button type="button" commandfor="bulk-visibility" command="show-modal"
                    class="btn btn-quiet" data-bulk-edit { "Change visibility" }
            }
            @if deletes {
                button type="button" commandfor="bulk-delete" command="show-modal"
                    class="btn btn-quiet text-danger" data-bulk-delete { "Delete selected" }
            }
            span class="text-meta text-muted" role="status" data-selection-status {}
        }
        @if edits { (visibility_dialog()) }
        @if deletes { (delete_dialog()) }
        ul class=(CARDS) {
            @for s in listing.shown {
                (card_with_control(s, &stacked_note(s, listing.noted), listing.viewing, &checkbox(s, viewer)))
            }
        }
    }
}

fn checkbox(s: &Build, viewer: &User) -> Markup {
    let allowed_visibility = Visibility::ALL
        .into_iter()
        .filter(|&visibility| viewer.may_set_visibility(s, visibility))
        .map(Visibility::name)
        .collect::<Vec<_>>()
        .join(" ");
    html! {
        label class="absolute top-2 left-0 z-10 ml-2 flex size-8 cursor-pointer items-center justify-center rounded-full bg-raised/90 shadow-sm" {
            input type="checkbox" form="build-selection" name="id" value=(s.id)
                aria-label={ "Select " (s.name()) } class="size-4 appearance-auto"
                data-allowed-visibility=(allowed_visibility) data-can-delete[viewer.may_delete(s)];
        }
    }
}

fn visibility_dialog() -> Markup {
    html! {
        dialog id="bulk-visibility" aria-labelledby="bulk-visibility-title"
            class="dialog w-full max-w-form" {
            div class="flex flex-col gap-4" {
                h2 id="bulk-visibility-title" class=(SECTION_TITLE) { "Change visibility of selected builds" }
                label class="field" {
                    span { "Visibility" }
                    select name="visibility" form="build-selection" class="input" {
                        option value="" { "Choose visibility" }
                        @for visibility in Visibility::ALL {
                            option value=(visibility.name()) { (visibility.label()) }
                        }
                    }
                }
                div class="flex items-center gap-4" {
                    button type="submit" form="build-selection" name="action" value="visibility"
                        class="btn btn-primary" { "Save visibility" }
                    (dialog::close("bulk-visibility", "Cancel"))
                }
            }
        }
    }
}

fn delete_dialog() -> Markup {
    html! {
        dialog id="bulk-delete" aria-labelledby="bulk-delete-title"
            class="dialog w-full max-w-form" {
            div class="flex flex-col gap-4" {
                h2 id="bulk-delete-title" class=(SECTION_TITLE) { "Delete selected builds?" }
                p { "They are taken off the site. An admin can restore them." }
                div class="flex items-center gap-4" {
                    button type="submit" form="build-selection" name="action" value="delete"
                        class="btn btn-danger" { "Delete builds" }
                    (dialog::close("bulk-delete", "Cancel"))
                }
            }
        }
    }
}
