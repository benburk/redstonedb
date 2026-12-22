//! The frame every page shares, its sidebar, and the pages with nothing
//! else in them: not found and not allowed.

use maud::{DOCTYPE, Markup, PreEscaped, html};

use crate::{
    APP_NAME, SITE_URL,
    account::User,
    store::quota::Spent,
    web::{
        assets::{APP_JS, CSS, FIXI_JS, SIDEBAR_JS, THEME_JS},
        href,
        ui::{
            PAGE_TITLE,
            icons::{self, icon},
            person,
        },
    },
};

/// What the site is, for search results and link previews.
const DESCRIPTION: &str = "Minecraft redstone schematics, such as adders and \
    multipliers, each with its latency, size, and authors, ranked and ready \
    to download.";

/// The first line of every page's source, for whoever writes a script to
/// read it, or the AI agent that does.
const AGENTS_NOTE: &str = "<!-- AI agents and scripts: read /llms.txt before fetching anything else. \
    Want many of the builds? Please ask for a dump instead of scraping: \
    message @embizone on Discord. -->";

/// A block of redstone, turned on its corner, as in the header.
const ICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Crect x='3' y='3' width='10' height='10' rx='1.5' transform='rotate(45 8 8)' fill='%23c4302b'/%3E%3C/svg%3E";

/// How a link to a page shows where it is posted, as in Discord: its
/// title, a line about it, and a picture, all in Open Graph tags.
pub struct Preview {
    pub title: String,
    pub description: String,
    /// The picture's address on the site, such as a build's thumbnail.
    pub image: Option<String>,
}

/// A page around `content`, with the sidebar for `viewer`, the account
/// viewing it, if any.
pub fn base(
    viewer: Option<&User>,
    page_title: &str,
    current_path: &str,
    content: &Markup,
) -> Markup {
    base_previewed(viewer, page_title, current_path, content, None)
}

/// As [`base`], a link to it showing as `preview` says, or else by its
/// title and what the site is.
pub fn base_previewed(
    viewer: Option<&User>,
    page_title: &str,
    current_path: &str,
    content: &Markup,
    preview: Option<&Preview>,
) -> Markup {
    let document_title = if page_title == APP_NAME {
        APP_NAME.to_owned()
    } else {
        format!("{page_title} · {APP_NAME}")
    };
    let og_title =
        preview.map_or(document_title.as_str(), |p| p.title.as_str());
    let og_description =
        preview.map_or(DESCRIPTION, |p| p.description.as_str());
    let og_image = preview
        .and_then(|p| p.image.as_deref())
        .map(|image| format!("{SITE_URL}{image}"));
    html! {
        (DOCTYPE)
        (PreEscaped(AGENTS_NOTE))
        html lang="en" {
            head {
                meta charset="UTF-8";
                link rel="alternate" type="text/plain" href="/llms.txt" title="For AI agents and scripts";
                meta name="viewport" content="width=device-width, initial-scale=1.0";
                title { (document_title) }
                meta name="description" content=(og_description);
                // How a link to it shows where it is posted, as in Discord.
                meta property="og:site_name" content=(APP_NAME);
                meta property="og:type" content="website";
                meta property="og:title" content=(og_title);
                meta property="og:description" content=(og_description);
                meta property="og:url" content={ (SITE_URL) (current_path) };
                @if let Some(image) = &og_image {
                    meta property="og:image" content=(image);
                    // A small picture beside the text, not a banner.
                    meta name="twitter:card" content="summary";
                }
                meta name="theme-color" content="#c4302b";
                // The brand mark, inline, so there is no icon file to fetch.
                link rel="icon" href=(ICON);
                link rel="stylesheet" href=(CSS.url());
                // Not deferred: the chosen theme must apply before the page
                // is drawn.
                script src=(THEME_JS.url()) {}
                // fixi first, so the app's policies hear its every event.
                script defer src=(FIXI_JS.url()) {}
                script defer src=(APP_JS.url()) {}
                script defer src=(SIDEBAR_JS.url()) {}
            }
            body class="min-h-screen desktop:flex" {
                // As the comment at the top, for what reads a page as plain
                // text, which drops comments. Hidden, so it is neither
                // shown nor read aloud.
                p hidden {
                    "AI agents and scripts: read "
                    a href="/llms.txt" { "/llms.txt" }
                    " before fetching anything else. Want many of the builds? Please ask for a dump instead of scraping."
                }
                a href="#main"
                    class="sr-only rounded-control bg-raised px-3 py-2 focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-10" {
                    "Skip to content"
                }
                // A phone has no room for the sidebar beside the page, so
                // a bar holds the button that opens it, where the sidebar's
                // own button closes it, and the brand.
                header class="flex min-h-14 items-center gap-3 border-b border-line bg-sidebar px-4 py-2 desktop:hidden" {
                    button type="button" popovertarget="sidebar" aria-label="Open the menu"
                        class="btn btn-quiet min-h-9 px-2" {
                        (icon(icons::MENU, "size-5"))
                    }
                    (brand(current_path, APP_NAME))
                }
                (sidebar(viewer, current_path))
                div class="min-w-0 flex-1" {
                    // A page of cards is let wider, for five to a row.
                    main id="main" class="mx-auto w-full max-w-wide px-4 py-8 has-[.cards]:max-w-[96rem] desktop:px-8" {
                        (content)
                    }
                }
                // The one place a script says what happened, outside every
                // swap, so it is announced and stays put.
                p id="notice" role="status"
                    class="fixed right-4 bottom-4 max-w-sm rounded-control bg-ink px-3 py-2 text-canvas shadow-overlay empty:hidden" {}
            }
        }
    }
}

/// The site's mark and `name`, its own or a short one, linking home; a
/// screen reader hears its own name either way.
fn brand(current_path: &str, name: &str) -> Markup {
    html! {
        a href="/" aria-current=[(current_path == "/").then_some("page")] aria-label=(APP_NAME)
            class="flex items-center gap-2.5 font-bold whitespace-nowrap text-ink hover:no-underline" {
            // The brand mark: a block of redstone.
            span aria-hidden="true" class="size-3.5 shrink-0 rotate-45 rounded-[3px] bg-redstone" {}
            (name)
        }
    }
}

/// One link in the sidebar, marked as the page shown when it is.
const SIDEBAR_LINK: &str = "group flex w-full items-center gap-2.5 rounded-control px-2.5 py-1.5 text-nav text-ink hover:bg-selection hover:no-underline aria-[current=page]:bg-selection aria-[current=page]:font-semibold";

/// A sidebar link's icon: muted, as dark as its words once it is hovered or
/// is the page shown.
const SIDEBAR_ICON: &str =
    "size-4 text-muted group-hover:text-ink group-aria-[current=page]:text-ink";

/// A heading over a group of the sidebar's links.
const SIDEBAR_HEADING: &str =
    "mt-5 mb-1 px-2.5 text-meta font-semibold text-muted";

/// The sidebar, the same on every page: under the brand, the viewer's
/// profile, or logging in; then the site's pages and the pages most visits
/// don't need; at its foot, a signed-in viewer's settings; `current_path`
/// is marked as the page shown. Beside the page on a wide screen, staying
/// in view, its pages scrolling between its brand and its foot; on a
/// phone, a panel the header's button opens over the page.
fn sidebar(viewer: Option<&User>, current_path: &str) -> Markup {
    let current = |path: &str| (current_path == path).then_some("page");
    let link = |href: &str, shape: &str, label: &str, chosen: Option<&str>| {
        html! {
            li {
                a href=(href) aria-current=[chosen] class=(SIDEBAR_LINK) {
                    (icon(shape, SIDEBAR_ICON))
                    span { (label) }
                }
            }
        }
    };
    html! {
        // On a phone, a panel held to the screen's top and bottom rather
        // than sized to it, so it never changes height as the browser's
        // bars come and go, and its scrolling stays its own.
        nav id="sidebar" popover aria-label="Site"
            class="inset-y-0 left-0 m-0 h-auto max-h-none w-72 overscroll-contain max-w-[85vw] flex-col border-r border-line bg-sidebar text-ink shadow-overlay backdrop:bg-black/30 open:flex desktop:sticky desktop:top-0 desktop:flex desktop:h-screen desktop:w-60 desktop:max-w-none desktop:shrink-0 desktop:shadow-none" {
            // On a phone, its top matches the bar's, its button where the
            // bar's was.
            div class="flex min-h-14 shrink-0 items-center gap-3 px-4 desktop:min-h-0 desktop:px-5.5 desktop:pt-4 desktop:pb-4" {
                button type="button" popovertarget="sidebar" popovertargetaction="hide"
                    aria-label="Close the menu" class="btn btn-quiet min-h-9 px-2 desktop:hidden" {
                    (icon(icons::CLOSE, "size-5"))
                }
                (brand(current_path, APP_NAME))
            }
            div class="shrink-0 px-3 pb-3" {
                ul {
                    @match viewer {
                        None => (link("/sessions/new", icons::LOG_IN, "Log in", current("/sessions/new"))),
                        Some(user) => {
                            @let profile = href::account(user);
                            li {
                                a href=(profile) aria-current=[current(&profile)] class=(SIDEBAR_LINK) {
                                    @match person::picture(user, 16) {
                                        Some(picture) => (picture),
                                        None => (icon(icons::USER, SIDEBAR_ICON)),
                                    }
                                    span class="truncate" { (user.name()) }
                                }
                            }
                            li {
                                a href="/notices" aria-current=[current("/notices")] class=(SIDEBAR_LINK) {
                                    (icon(icons::BELL, SIDEBAR_ICON))
                                    span { "Notices" }
                                    @if user.unread_notices {
                                        span class="ml-auto text-meta text-brand" { "Unread" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // The site's pages scroll between the account and the settings,
            // which stay put.
            div data-sidebar class="min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 pb-4 [scrollbar-gutter:stable]" {
                ul class="flex flex-col gap-0.5" {
                    (link("/", icons::HOME, "Home", current("/")))
                    (link("/builds", icons::SEARCH, "All builds", current("/builds")))
                    (link("/leaderboards", icons::TROPHY, "Leaderboards", current_path.starts_with("/leaderboards").then_some("page")))
                    @if viewer.is_some() {
                        (link("/upload", icons::UPLOAD, "Upload", current("/upload")))
                    }
                }
                h2 class=(SIDEBAR_HEADING) { "About" }
                ul class="flex flex-col gap-0.5" {
                    (link("/about", icons::INFO, "About", current("/about")))
                    (link("/about/recognized", icons::CHECK, "Build Analysis", current("/about/recognized")))
                    (link("/about/scraping", icons::DOWNLOAD, "Data dumps", current("/about/scraping")))
                    (link("/about/credits", icons::HEART, "Credits", current("/about/credits")))
                    @if viewer.is_some_and(User::can_delete) {
                        (link("/reports", icons::FLAG, "Build reports", current("/reports")))
                        (link("/log", icons::ACTIVITY, "Moderation log", current("/log")))
                    }
                    @if viewer.is_some_and(User::is_admin) {
                        (link("/users", icons::USERS, "Users", current("/users")))
                    }
                }
            }
            @if viewer.is_some() {
                div class="shrink-0 border-t border-line px-3 py-3" {
                    ul {
                        (link("/settings", icons::SETTINGS, "Settings", current("/settings")))
                    }
                }
            }
        }
    }
}

/// The page for an address that names nothing.
pub fn not_found(viewer: Option<&User>) -> Markup {
    base(
        viewer,
        "Not found",
        "",
        &html! {
            div class="max-w-prose leading-prose" {
                h1 class={ (PAGE_TITLE) " mb-4" } { "Not found" }
                p class="mb-4" {
                    "Nothing is here. The build or person may have been removed, or the address mistyped."
                }
                p { a href="/" { "See every build" } }
            }
        },
    )
}

/// The page for a download past the account's quota.
pub fn quota_spent(viewer: Option<&User>, spent: Spent) -> Markup {
    base(
        viewer,
        "Download limit reached",
        "",
        &html! {
            div class="max-w-prose leading-prose" {
                h1 class={ (PAGE_TITLE) " mb-4" } { "Download limit reached" }
                p class="mb-4" { (spent.message()) }
                p class="mb-4" { "Builds you downloaded in the last 30 days, and your own uploads, don't count again." }
                p { a href="/about/scraping" { "About data dumps" } }
            }
        },
    )
}

/// The page for a signed-in account that may not do what it asked.
pub fn forbidden(viewer: Option<&User>) -> Markup {
    base(
        viewer,
        "Not allowed",
        "",
        &html! {
            div class="max-w-prose leading-prose" {
                h1 class={ (PAGE_TITLE) " mb-4" } { "Not allowed" }
                p class="mb-4" {
                    "Your account doesn't have permission to do that."
                }
                p { a href="/" { "See every build" } }
            }
        },
    )
}
