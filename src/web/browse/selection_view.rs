//! The controls for taking action on the builds shown in a listing.

use maud::{Markup, html};

use crate::{
    account::User,
    build::{Build, Visibility},
    web::{
        browse::{bulk::MAX_EDITS, list_view::Listing, query::HomeQuery},
        build::bulk_download::MAX_BUILDS,
        moderation::notices::reason_field,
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
    let staff_actions = listing.shown.iter().any(|s| viewer.moderates(s));
    let deletes = listing.shown.iter().any(|s| viewer.may_delete(s));
    html! {
        div {
            ul class={ (CARDS) " group/selection peer" } {
                @for s in listing.shown {
                    (card_with_control(s, &stacked_note(s, listing.noted), listing.viewing, &checkbox(s, viewer)))
                }
            }
            form id="build-selection" action="/builds/edit" method="post"
                class="sticky bottom-3 z-20 mx-auto mt-4 hidden w-fit flex-wrap items-center justify-center gap-2 rounded-overlay border border-line bg-raised p-2 shadow-overlay peer-has-checked:flex max-sm:text-nav max-sm:[&>.btn]:px-2" data-edit-max=(MAX_EDITS) {
                span class="px-2 font-semibold tabular-nums" role="status" data-selection-status {}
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
            }
            @if edits { (visibility_dialog(staff_actions)) }
            @if deletes { (delete_dialog(staff_actions)) }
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
        label class="absolute top-2 left-0 z-10 ml-2 flex size-8 cursor-pointer items-center justify-center rounded-full bg-raised/90 opacity-0 shadow-sm transition-opacity duration-150 ease-calm group-hover:opacity-100 group-focus-within:opacity-100 group-has-checked/selection:opacity-100 [@media(hover:none)]:opacity-100 [@media(any-pointer:coarse)]:opacity-100" {
            input type="checkbox" form="build-selection" name="id" value=(s.id)
                aria-label={ "Select " (s.name()) } class="size-4 appearance-auto"
                data-visibility=(s.entry.visibility.name()) data-allowed-visibility=(allowed_visibility) data-can-delete[viewer.may_delete(s)];
        }
    }
}

fn visibility_dialog(staff: bool) -> Markup {
    html! {
        dialog id="bulk-visibility" aria-labelledby="bulk-visibility-title"
            class="dialog w-full max-w-form" {
            div class="flex flex-col gap-4" {
                h2 id="bulk-visibility-title" class=(SECTION_TITLE) { "Change visibility of selected builds" }
                fieldset class="grid gap-2" {
                    legend class="sr-only" { "Visibility" }
                    @for visibility in Visibility::ALL {
                        label class="flex cursor-pointer items-center gap-3 rounded-control border border-line p-3 has-checked:border-brand has-checked:bg-selection has-disabled:cursor-not-allowed has-disabled:opacity-60" {
                            input type="radio" class="size-4 shrink-0 appearance-auto" name="visibility" form="build-selection" value=(visibility.name());
                            span {
                                strong { (visibility.label()) }
                                span class="block text-nav text-muted" {
                                    @match visibility {
                                        Visibility::Public => "Listed for everyone.",
                                        Visibility::Unlisted => "Anyone with the link can view.",
                                        Visibility::Private => "Only the uploader and admins can view.",
                                    }
                                }
                            }
                        }
                    }
                }
                @if staff {
                    (reason_field("visibility_reason", Some("build-selection"), ""))
                }
                div class="flex items-center gap-4" {
                    button type="submit" form="build-selection" name="action" value="visibility"
                        fx-action="/builds/edit" fx-method="post" fx-target="#listing"
                        class="btn btn-primary" { "Save visibility" }
                    (dialog::close("bulk-visibility", "Cancel"))
                }
            }
        }
    }
}

fn delete_dialog(staff: bool) -> Markup {
    html! {
        dialog id="bulk-delete" aria-labelledby="bulk-delete-title"
            class="dialog w-full max-w-form" {
            div class="flex flex-col gap-4" {
                h2 id="bulk-delete-title" class=(SECTION_TITLE) { "Delete selected builds?" }
                p { "They are taken off the site. An admin can restore them." }
                @if staff {
                    (reason_field("delete_reason", Some("build-selection"), ""))
                }
                div class="flex items-center gap-4" {
                    button type="submit" form="build-selection" name="action" value="delete"
                        class="btn btn-danger" { "Delete builds" }
                    (dialog::close("bulk-delete", "Cancel"))
                }
            }
        }
    }
}
