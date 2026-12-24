//! The moderation log: what happened on the site, newest first, a day at a
//! time.

use std::collections::HashMap;

use maud::{Markup, html};
use uuid::Uuid;

use crate::{
    account::User,
    build::{self, Build, Change},
    store::activity::{Event, Filter, Kind, Page, Search},
    web::{
        build::report::reason_label,
        href,
        ui::{
            Segment, Tone,
            icons::{self, icon},
            layout::base,
            page_header, segmented_with_target,
            text::{self, long_date},
        },
    },
};

/// What the log page shows.
pub struct ActivityLog<'a> {
    pub viewer: &'a User,
    pub filter: Filter,
    pub search: &'a Search,
    /// The newest time the page shows, when it is an older page.
    pub before: Option<&'a str>,
    /// Why a revert was refused; empty for none.
    pub message: &'a str,
    pub page: &'a Page,
    /// The accounts its events name, by id.
    pub users: &'a HashMap<Uuid, User>,
    /// The builds its events name, by id.
    pub builds: &'a HashMap<String, Build>,
}

fn fields(search: &Search) -> [(&'static str, &str); 4] {
    [
        ("user", &search.user),
        ("uploader", &search.uploader),
        ("from", &search.from),
        ("to", &search.to),
    ]
}

/// Keep the other filters when switching event kind or paging back.
pub fn activity_href(
    search: &Search,
    filter: Filter,
    before: Option<&str>,
) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    for (name, value) in fields(search) {
        if !value.is_empty() {
            query.append_pair(name, value);
        }
    }
    if filter != Filter::All {
        query.append_pair("show", filter.name());
    }
    if let Some(before) = before {
        query.append_pair("before", before);
    }
    let query = query.finish();
    if query.is_empty() {
        "/log".to_owned()
    } else {
        format!("/log?{query}")
    }
}

pub(crate) fn by_user(search: &Search, filter: Filter, user: &User) -> String {
    let search = Search {
        user: user.username.clone(),
        ..search.clone()
    };
    activity_href(&search, filter, None)
}

const PANEL: &str = "#activity";

fn search_form(log: &ActivityLog) -> Markup {
    let s = log.search;
    html! {
        div class="mb-4 flex flex-wrap items-end gap-3" {
            form method="get" action="/log" class="contents" fx-action="/log" fx-target=(PANEL) {
                input type="hidden" name="show" value=(log.filter.name());
                label class="field" {
                    span { "Actions by" }
                    input type="search" class="input" name="user" value=(s.user) placeholder="Username";
                }
                label class="field" {
                    span { "Builds uploaded by" }
                    input type="search" class="input" name="uploader" value=(s.uploader) placeholder="Username";
                }
                label class="field" {
                    span { "From (UTC)" }
                    input type="date" class="input" name="from" value=(s.from);
                }
                label class="field" {
                    span { "Through (UTC)" }
                    input type="date" class="input" name="to" value=(s.to);
                }
                button type="submit" class="btn btn-primary" { "Filter" }
            }
            a href="/log" fx-action="/log" fx-target=(PANEL) class="btn btn-quiet" { "Clear filters" }
        }
        p class="mb-4 text-muted" role="status" {
            (text::count(log.page.total, "matching event"))
        }
    }
}

/// The moderation log, with a button for each kind of event it can show
/// alone.
pub fn activity(log: &ActivityLog) -> Markup {
    base(Some(log.viewer), "Moderation log", "/log", &panel(log))
}

pub fn panel(log: &ActivityLog) -> Markup {
    // The events in runs of one day each.
    let mut days: Vec<(&str, Vec<&Event>)> = Vec::new();
    for event in &log.page.events {
        let day = text::day(&event.at);
        match days.last_mut() {
            Some((last, events)) if *last == day => events.push(event),
            _ => days.push((day, vec![event])),
        }
    }
    let filters: Vec<Segment> = Filter::ALL
        .into_iter()
        .map(|filter| Segment {
            label: filter.label(),
            href: activity_href(log.search, filter, None),
            chosen: filter == log.filter,
            count: None,
        })
        .collect();
    html! {
        div id="activity" {
            (page_header(
                "Moderation log",
                "Account sign-ups, build activity, reports, and upload restrictions, newest first. Times are UTC.",
                log.message,
            ))
            nav aria-label="Events" class="mb-6" { (segmented_with_target(&filters, Some(PANEL))) }
            (search_form(log))
            div class="flex max-w-calm flex-col gap-8" {
                @for (day, events) in &days {
                    section {
                        h2 class="mb-2 text-meta font-semibold text-muted" { (long_date(day)) }
                        ol class="flex flex-col" {
                            @for event in events {
                                (row(log, event))
                            }
                        }
                    }
                }
            }
            @if let Some(older) = &log.page.older {
                @let url = activity_href(log.search, log.filter, Some(older));
                a href=(url) fx-action=(url) fx-target=(PANEL) class="btn btn-quiet mt-8" { "Older" }
            }
        }
    }
}

/// The icon and its colours for an event of `kind`.
fn mark(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::SignUp => (icons::USER, "bg-found text-on-found"),
        Kind::Upload | Kind::Version => {
            (icons::UPLOAD, "bg-selection text-brand")
        }
        Kind::Edit => (icons::PENCIL, Tone::Warn.class()),
        Kind::Download => (icons::DOWNLOAD, "bg-other text-on-other"),
        Kind::Delete => (icons::TRASH, Tone::Bad.class()),
        Kind::Restore => (icons::UNDO, Tone::Good.class()),
        Kind::RestrictUploads => (icons::LOCK, Tone::Bad.class()),
        Kind::RestoreUploads => (icons::UPLOAD, Tone::Good.class()),
        Kind::ReleaseVisibility => (icons::LOCK, Tone::Good.class()),
        Kind::Report => (icons::FLAG, Tone::Warn.class()),
        Kind::ResolveReport => (icons::CHECK, Tone::Good.class()),
        Kind::DismissReport => (icons::CLOSE, "bg-other text-on-other"),
    }
}

/// One event: who did what to which build, at what time, with what it
/// changed or took under it.
fn row(log: &ActivityLog, event: &Event) -> Markup {
    let (mark_icon, colours) = mark(event.kind);
    let who = event.user.and_then(|id| log.users.get(&id));
    let target = event.account.and_then(|id| log.users.get(&id));
    let build = event.schematic.as_deref().map(|id| build_link(log, id));
    let version = event.version.unwrap_or(1);
    let time = event.at.get(11..16).unwrap_or_default();
    html! {
        li class="flex items-start gap-3 border-b border-line py-2.5" {
            span class={ "mt-0.5 inline-flex size-7 shrink-0 items-center justify-center rounded-full " (colours) } {
                (icon(mark_icon, "size-4"))
            }
            div class="min-w-0 flex-1" {
                p {
                    @match event.kind {
                        Kind::SignUp => { (account(who)) " signed up" }
                        Kind::Upload => {
                            @if who.is_some() {
                                (account(who)) " uploaded " (build.unwrap_or_default())
                                @if let Some(user) = who {
                                    " "
                                    a class="text-meta" href=(href::search(&format!("uploader:{}", user.username))) { "Find uploads" }
                                }
                            } @else {
                                (build.unwrap_or_default()) " was imported"
                            }
                        }
                        Kind::Version => {
                            (account(who))
                            @if let Some(restored) = event.restores {
                                " restored version " (restored) " of "
                            } @else {
                                " added version " (version) " of "
                            }
                            (build.unwrap_or_default())
                        }
                        Kind::Edit => { (account(who)) " edited " (build.unwrap_or_default()) }
                        Kind::Download => { (account(who)) " downloaded " (build.unwrap_or_default()) }
                        Kind::Delete => {
                            (account(who)) " deleted " (build.unwrap_or_default())
                            (restore_button(log, event))
                        }
                        Kind::Restore => { (account(who)) " restored " (build.unwrap_or_default()) }
                        Kind::RestrictUploads => { (account(who)) " restricted uploads for " (account(target)) }
                        Kind::RestoreUploads => { (account(who)) " restored uploads for " (account(target)) }
                        Kind::ReleaseVisibility => { (account(who)) " released the visibility hold on " (build.unwrap_or_default()) }
                        Kind::Report => { (account(who)) " reported " (build.unwrap_or_default()) }
                        Kind::ResolveReport => { (account(who)) " resolved a report on " (build.unwrap_or_default()) }
                        Kind::DismissReport => { (account(who)) " dismissed a report on " (build.unwrap_or_default()) }
                    }
                }
                @if let Some(actor) = who
                    && !actor.username.eq_ignore_ascii_case(log.search.user.trim()) {
                    @let url = by_user(log.search, log.filter, actor);
                    a class="text-meta" href=(url) fx-action=(url) fx-target=(PANEL) {
                        "Filter by " (actor.username)
                    }
                }
                @if let Some(note) = note(event, version) {
                    p class="text-meta text-muted" { (note) }
                }
                @if !event.changes.is_empty() {
                    ul class="mt-1 flex flex-col gap-1 text-meta" {
                        @for change in &event.changes {
                            li { (change_row(log, event, change)) }
                        }
                    }
                }
            }
            time datetime=(event.at) class="shrink-0 pt-0.5 text-meta text-muted tabular-nums" { (time) }
        }
    }
}

/// What an event says under it: what an edit changed, a version's note,
/// what a download took, or a report's reason or the message closing it.
fn note(event: &Event, version: i64) -> Option<String> {
    match event.kind {
        Kind::SignUp | Kind::Upload | Kind::RestoreUploads => None,
        Kind::Version
        | Kind::Edit
        | Kind::Delete
        | Kind::Restore
        | Kind::ReleaseVisibility
        | Kind::RestrictUploads
        | Kind::ResolveReport
        | Kind::DismissReport => event.detail.clone(),
        Kind::Report => {
            event.detail.as_deref().map(|r| reason_label(r).to_owned())
        }
        Kind::Download => Some(match event.detail.as_deref() {
            Some("part") => format!("A stacking part, version {version}"),
            Some("version") => format!("Earlier version {version}"),
            Some("schemati") => format!("Sent to Schemati, version {version}"),
            Some("diff") => format!("Side of a diff, version {version}"),
            _ => format!("Version {version}"),
        }),
    }
}

/// Whether `value` reads on one line beside its detail's name.
fn short(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.chars().count() <= 80 && !v.contains('\n'))
}

/// A detail's value before or after an edit, or none.
fn value(value: Option<&str>, colours: &str) -> Markup {
    html! {
        @match value {
            Some(v) => span class={ "rounded-[3px] px-1 " (colours) } { (v) },
            None => span class="text-muted italic" { "none" },
        }
    }
}

/// A button putting back `change` of edit `event`, when its build still
/// has the detail as the edit left it; nothing otherwise.
fn revert_button(log: &ActivityLog, event: &Event, change: &Change) -> Markup {
    let build = event.schematic.as_ref().and_then(|id| log.builds.get(id));
    let (Some(edit), Some(s)) = (event.edit, build) else {
        return html! {};
    };
    if s.entry.deleted || !build::revertible(s, change) {
        return html! {};
    }
    undo_button(
        log,
        &format!("/log/edits/{edit}/revert"),
        Some(&change.detail),
        "Revert",
        "Put this back as it was before this edit",
    )
}

/// A button that posts to `action` to undo something the log lists,
/// naming the `detail` to put back when it is one of an edit's, and
/// coming back to the page of the log it is on.
fn undo_button(
    log: &ActivityLog,
    action: &str,
    detail: Option<&str>,
    label: &str,
    title: &str,
) -> Markup {
    if !log.viewer.is_admin() {
        return html! {};
    }
    html! {
        form action=(action) method="post" class="inline" {
            @if let Some(detail) = detail {
                input type="hidden" name="detail" value=(detail);
            }
            input type="hidden" name="show" value=(log.filter.name());
            @for (name, value) in fields(log.search) {
                @if !value.is_empty() {
                    input type="hidden" name=(name) value=(value);
                }
            }
            @if let Some(before) = log.before {
                input type="hidden" name="before" value=(before);
            }
            button type="submit" class="ml-1 rounded-control px-1.5 text-brand hover:bg-selection"
                title=(title) {
                (label)
            }
        }
    }
}

/// A button restoring the build deleted in `event`, while it is still
/// deleted; nothing otherwise.
fn restore_button(log: &ActivityLog, event: &Event) -> Markup {
    let build = event.schematic.as_ref().and_then(|id| log.builds.get(id));
    let Some(s) = build.filter(|s| s.entry.deleted) else {
        return html! {};
    };
    undo_button(
        log,
        &format!("/log/deletions/{}/restore", s.id),
        None,
        "Restore",
        "Put this build back on the site",
    )
}

/// One detail an edit changed: on one line, before and after, when both
/// are short; else folded, each in full, as a description is. One that can
/// be put back has a button to.
fn change_row(log: &ActivityLog, event: &Event, change: &Change) -> Markup {
    let (from, to) = (change.from.as_deref(), change.to.as_deref());
    let (removed, added) = (
        "bg-danger/10 text-danger line-through",
        "bg-success/10 text-success",
    );
    html! {
        @if short(from) && short(to) {
            span class="text-muted" { (change.detail) ": " }
            (value(from, removed)) " → " (value(to, added))
            (revert_button(log, event, change))
        } @else {
            details {
                summary class="cursor-pointer text-muted" {
                    (change.detail) " changed"
                    (revert_button(log, event, change))
                }
                div class="mt-1 grid gap-2 sm:grid-cols-2" {
                    @for (label, text, colours) in [("Before", from, "border-danger/40"), ("After", to, "border-success/40")] {
                        div class={ "rounded-control border p-2 " (colours) } {
                            p class="mb-1 font-semibold text-muted" { (label) }
                            @match text {
                                Some(text) => p class="whitespace-pre-wrap break-words text-ink" { (text) },
                                None => p class="text-muted italic" { "none" },
                            }
                        }
                    }
                }
            }
        }
    }
}

/// An account, linking to its page; for none, a deleted one.
fn account(user: Option<&User>) -> Markup {
    html! {
        @if let Some(user) = user {
            a href=(href::account(user)) class="font-medium" { (user.name()) }
        } @else {
            span class="text-muted" { "A deleted account" }
        }
    }
}

/// Build `id`, by its title and linking to its page; a deleted one by its
/// title alone, and one removed for good as such.
fn build_link(log: &ActivityLog, id: &str) -> Markup {
    match log.builds.get(id) {
        Some(s) if s.entry.deleted => html! {
            span class="text-muted" { (s.title()) " (deleted)" }
        },
        Some(s) => html! {
            a href=(href::build(&s.id)) { (s.title()) }
        },
        None => html! { span class="text-muted" { "a removed build" } },
    }
}
