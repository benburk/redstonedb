//! The 3D view of a file, drawn by `static/viewer.js`, and the layout of a
//! page that has one.

use maud::{Markup, PreEscaped, html};

use crate::web::{
    assets::VIEWER_JS,
    ui::{SWITCH_BUTTON, SWITCHES},
};

/// The layout of a build's page and of an upload's preview: `side`, its
/// facts or form, on the left, and the 3D view of the file at `file` on
/// the right, staying in sight while the side scrolls. On a phone the view
/// comes first, or last with `side_first`, as for a form to fill in.
pub(crate) fn beside_viewer(
    file: &str,
    side: &Markup,
    side_first: bool,
) -> Markup {
    beside_viewer_under(file, &html! {}, side, side_first)
}

/// As [`beside_viewer`], with `above` over the viewer, such as a choice of
/// the colours it shows.
pub(crate) fn beside_viewer_under(
    file: &str,
    above: &Markup,
    side: &Markup,
    side_first: bool,
) -> Markup {
    beside(&html! { (above) (viewer_3d(file)) }, side, side_first)
}

/// As [`beside_viewer`], the view of the two sides of a diff, `after`
/// shown first and `before` swapped in by the buttons above it, labelled
/// `labels`, before's first.
pub(crate) fn beside_viewer_sides(
    (after, before): (&str, &str),
    labels: (&str, &str),
    side: &Markup,
    side_first: bool,
) -> Markup {
    let viewer = html! {
        div class="mb-3 flex flex-wrap items-center gap-x-3 gap-y-1" {
            div class=(SWITCHES) role="group" aria-label="File shown" {
                button type="button" class=(SWITCH_BUTTON) data-side="before" aria-pressed="false" disabled { (labels.0) }
                button type="button" class=(SWITCH_BUTTON) data-side="after" aria-pressed="true" disabled { (labels.1) }
            }
        }
        (viewer_3d_sides(after, before))
    };
    beside(&viewer, side, side_first)
}

/// `viewer` beside `side`, as [`beside_viewer`] lays them.
fn beside(viewer_box: &Markup, side: &Markup, side_first: bool) -> Markup {
    let viewer = if side_first {
        "order-last desktop:sticky desktop:top-4"
    } else {
        "desktop:sticky desktop:top-4 desktop:order-last"
    };
    html! {
        // One column on a phone, no wider than the screen, so a wide table
        // scrolls in its own box rather than widening the page.
        div class="grid grid-cols-[minmax(0,1fr)] items-start gap-8 desktop:grid-cols-[var(--container-form)_minmax(0,1fr)]" {
            div class=(viewer) { (viewer_box) }
            div class="flex flex-col gap-8" { (side) }
        }
    }
}

/// Where `static/viewer.js` finds the renderer's own imports.
pub(crate) const VIEWER_IMPORTS: &str = r#"{ "imports": {
  "three": "https://cdn.jsdelivr.net/npm/three@0.184.0/build/three.module.js",
  "nucleation": "https://cdn.jsdelivr.net/npm/nucleation@0.2.18/nucleation.js"
} }"#;

/// A 3D view of the schematic at `file`, an address the browser can fetch,
/// drawn by `static/viewer.js`.
pub(crate) fn viewer_3d(file: &str) -> Markup {
    viewer_canvas(file, None)
}

/// A 3D view of the two sides of a diff, `after` shown first and `before`
/// in its place when a `data-side` button asks, the camera kept.
pub(crate) fn viewer_3d_sides(after: &str, before: &str) -> Markup {
    viewer_canvas(after, Some(before))
}

/// The viewer's canvas, drawing `file`, and `before` too, hidden, if given,
/// with a choice of orbiting the build or flying through it.
pub(crate) fn viewer_canvas(file: &str, before: Option<&str>) -> Markup {
    html! {
        script type="importmap" { (PreEscaped(VIEWER_IMPORTS)) }
        // The renderer sizes its canvas to the parent, so the parent's height
        // must be fixed or the two grow each other without bound.
        div class="relative h-[60vh] overflow-hidden rounded-overlay border border-line bg-sidebar desktop:h-[calc(100vh-12rem)]" {
            canvas id="viewer" data-src=(file) data-before=[before] aria-label="3D view of the schematic"
                class="absolute inset-0 size-full" {}
            p id="viewer-status" class="absolute inset-0 flex items-center justify-center text-muted" {
                "Loading viewer…"
            }
            // Over the renderer's own fly overlay, which covers the canvas
            // until a click locks the pointer.
            div class={ (SWITCHES) " absolute top-2 right-2 z-[1000] shadow-sm" } role="group" aria-label="Camera" {
                button type="button" class=(SWITCH_BUTTON) data-camera="orbit" aria-pressed="true" disabled { "Orbit" }
                button type="button" class=(SWITCH_BUTTON) data-camera="fly" aria-pressed="false" disabled
                    title="Click the view to fly: WASD to move, Space up, Shift down, Q to sprint, Esc to stop" { "Fly" }
            }
        }
        script type="module" src=(VIEWER_JS.url()) {}
    }
}
