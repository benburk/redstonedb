//! A person's page: their picture and name, their account if they have
//! one, the records they hold, and their builds, one list at a time.

use maud::{Markup, html};

use crate::{
    account::User,
    build::Build,
    leaderboard::Record,
    store::activity::{Filter, Search},
    web::{
        href,
        leaderboard::people_view,
        moderation::view::by_user,
        people::{person::Person, users_view::role_badge},
        ui::{
            MENU_ITEM, PAGE_TITLE, SECTION_TITLE, Segment,
            cards::{Viewing, cards},
            dialog,
            icons::{self, icon},
            layout::base,
            more_actions, person, segmented, text,
        },
    },
};

/// What a person's page shows.
pub struct PersonPage<'a> {
    pub who: &'a Person<'a>,
    /// Their UUID, for their head, when Mojang knows them.
    pub uuid: Option<&'a str>,
    /// The records builds crediting them hold.
    pub records: &'a [&'a Record<'a>],
    /// Each list the page can show, in order.
    pub lists: &'a [List],
    /// Which of `lists` is shown.
    pub shown: usize,
    pub viewing: &'a Viewing,
}

/// One list of a person's builds: its name in the address, its label, and
/// its builds.
pub struct List {
    pub name: &'static str,
    pub label: &'static str,
    pub builds: Vec<Build>,
}

pub fn person(viewer: Option<&User>, page: &PersonPage) -> Markup {
    let PersonPage {
        who,
        uuid,
        records,
        lists,
        shown,
        viewing,
    } = *page;
    let account = who.account();
    let own = viewer
        .zip(account)
        .is_some_and(|(viewer, account)| viewer.id == account.id);
    let path = who.path();
    let tabs: Vec<Segment> = lists
        .iter()
        .enumerate()
        .map(|(i, list)| Segment {
            label: list.label,
            href: if i == 0 {
                path.clone()
            } else {
                format!("{path}?show={}", list.name)
            },
            chosen: i == shown,
            count: Some(list.builds.len()),
        })
        .collect();
    let list = &lists[shown];
    base(
        viewer,
        who.name(),
        &path,
        &html! {
            div class="mb-8 flex items-center gap-4" {
                @if let Some(picture) = person::face(uuid, account.and_then(User::avatar_url), 64) { (picture) }
                div class="min-w-0 flex-1" {
                    h1 class=(PAGE_TITLE) { (who.name()) }
                    p class="flex flex-wrap items-center gap-x-2 text-muted" {
                        // Each its own element, so the gap parts them.
                        @match account {
                            Some(account) => {
                                span { "@" (account.username) }
                                (role_badge(account.role))
                            }
                            None => span { "Not signed up" },
                        }
                        @if !records.is_empty() {
                            span aria-hidden="true" { "·" }
                            a href="#records-heading" { (text::count(records.len(), "record")) }
                        }
                    }
                    // A name an admin has yet to confirm has a page of its
                    // own, the player's.
                    @if let Person::Account(account) = who && let Some(name) = &account.minecraft_name {
                        p {
                            "Minecraft: "
                            a href=(href::player(name)) { (name) }
                            span class="text-meta text-muted" { " · not yet confirmed" }
                        }
                    }
                }
                @if own {
                    a href="/settings" class="btn btn-quiet shrink-0 gap-2 self-start hover:no-underline" {
                        (icon(icons::SETTINGS, "size-4"))
                        "Settings"
                    }
                }
                @if let Some(account) = account && let Some(staff) = viewer.filter(|v| v.can_delete()) {
                    div class="shrink-0 self-start" {
                        (profile_actions(staff, account))
                    }
                }
            }
            @if !records.is_empty() {
                section aria-labelledby="records-heading" class="mb-10" {
                    h2 id="records-heading" class={ (SECTION_TITLE) " mb-3" } { "Records" }
                    (people_view::record_table(records, who.credited_as()))
                }
            }
            nav aria-label="Builds" class="mb-5" { (segmented(&tabs)) }
            @if list.builds.is_empty() {
                p class="text-muted" { (nothing(who, list.name, own)) }
            } @else {
                (cards(&list.builds, &[], viewing))
            }
        },
    )
}

/// Staff actions on this account. Only show the reason to staff who can
/// manage the restriction.
fn profile_actions(staff: &User, account: &User) -> Markup {
    let manage = staff.may_restrict_uploads(account);
    let reason = account.upload_restriction.as_deref();
    let label = if reason.is_some() {
        "Restore uploads"
    } else {
        "Restrict uploads"
    };
    html! {
        (more_actions(&html! {
            a class={ (MENU_ITEM) " text-ink" } href=(by_user(&Search::default(), Filter::All, account)) {
                (icon(icons::ACTIVITY, "size-4 text-muted")) "View activity"
            }
            @if manage {
                button type="button" commandfor="upload-access" command="show-modal"
                    class={ (MENU_ITEM) " cursor-pointer text-ink" } {
                    (icon(if reason.is_some() { icons::UPLOAD } else { icons::LOCK }, "size-4 text-muted"))
                    (label)
                }
            }
        }))
        @if manage {
            dialog id="upload-access" aria-labelledby="upload-access-title" class="dialog w-full max-w-form" {
                form method="post" action={ "/users/" (account.id) "/upload-restriction" } class="flex flex-col gap-4" {
                    h2 id="upload-access-title" class=(SECTION_TITLE) { (label) " for @" (account.username) "?" }
                    @if let Some(reason) = reason {
                        div {
                            p class="font-semibold" { "Reason for restriction" }
                            p class="whitespace-pre-wrap text-muted" { (reason) }
                        }
                    } @else {
                        p { "This pauses new builds and new versions. Existing builds stay available." }
                        label class="field" {
                            span { "Reason shown to this account" }
                            textarea name="reason" required maxlength="500" rows="3" class="input" {}
                        }
                    }
                    div class="flex flex-wrap items-center gap-3" {
                        @if reason.is_some() {
                            button type="submit" name="action" value="restore" class="btn btn-primary" { (label) }
                        } @else {
                            button type="submit" name="action" value="restrict" class="btn btn-danger" { (label) }
                        }
                        (dialog::close("upload-access", "Cancel"))
                    }
                }
            }
        }
    }
}

/// What an empty list named `list` says in place of its builds, on one's
/// `own` page or another's.
fn nothing(who: &Person, list: &str, own: bool) -> Markup {
    html! {
        @match (list, who.credited_as()) {
            ("all" | "built" | "contributed", None) if own => {
                "Give your Minecraft name in " a href="/settings" { "Settings" } " to list the builds credited to it."
            }
            ("built" | "contributed", None) => { "No Minecraft name given, so their builds can't be listed." }
            ("built", Some(name)) => { "No builds credit " (name) " as author yet." }
            ("favourites", _) => { "Star a build on its page to keep it here." }
            _ => { "None yet." }
        }
    }
}
