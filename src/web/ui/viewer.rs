//! The 3D view of a file, drawn by `static/viewer.js`, and the layout of a
//! page that has one.

use maud::{Markup, PreEscaped, html};

use crate::{
    schem::Pos,
    web::{
        assets::VIEWER_JS,
        ui::{SWITCH_BUTTON, SWITCHES, text},
    },
};

const AUTO_LOAD_VOLUME: u64 = 100_000;

/// The facts or form on the left, with the viewer on the right, staying in
/// sight while the facts scroll. On a phone the viewer comes first, or
/// last with `side_first`, as for a form to fill in.
pub(crate) fn beside(
    viewer_box: &Markup,
    side: &Markup,
    side_first: bool,
) -> Markup {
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
pub(crate) fn viewer_3d(
    file: &str,
    size: Option<Pos>,
    thumbnail: Option<&str>,
) -> Markup {
    viewer(&viewer_canvas(file, None), size, thumbnail)
}

/// A 3D view of the two sides of a diff, `after` shown first and `before`
/// in its place when a `data-side` button asks, the camera kept.
pub(crate) fn viewer_3d_sides(
    (after, before): (&str, &str),
    labels: (&str, &str),
    size: Option<Pos>,
) -> Markup {
    viewer(
        &html! {
            div class="mb-3 flex flex-wrap items-center gap-x-3 gap-y-1" {
                div class=(SWITCHES) role="group" aria-label="File shown" {
                    button type="button" class=(SWITCH_BUTTON) data-side="before" aria-pressed="false" disabled { (labels.0) }
                    button type="button" class=(SWITCH_BUTTON) data-side="after" aria-pressed="true" disabled { (labels.1) }
                }
            }
            (viewer_canvas(after, Some(before)))
        },
        size,
        None,
    )
}

/// What stands in for the 3D view for someone signed out: the build's
/// `thumbnail`, if given, and the way to sign in.
pub(crate) fn viewer_locked(thumbnail: Option<&str>) -> Markup {
    html! {
        div class="overflow-hidden rounded-overlay border border-line bg-sidebar" {
            @if let Some(thumbnail) = thumbnail {
                div class="relative flex aspect-[4/3] max-h-[50vh] items-center justify-center border-b border-line text-meta text-muted" {
                    img data-thumbnail src=(thumbnail) alt="Isometric preview of the schematic"
                        width="640" height="480" class="absolute inset-0 size-full object-contain";
                }
            }
            div class="p-4" {
                a href="/sessions/new" class="btn btn-quiet" { "Sign in to view in 3D" }
            }
        }
    }
}

fn viewer(
    contents: &Markup,
    size: Option<Pos>,
    thumbnail: Option<&str>,
) -> Markup {
    // Schematic dimensions are unsigned shorts. The box includes air,
    // unlike a block count or the site's measured size for ranking.
    let dimensions =
        size.filter(|size| size.iter().all(|&n| n > 0))
            .map(|[x, y, z]| {
                let volume = [x, y, z]
                    .into_iter()
                    .map(|n| u64::from(n.unsigned_abs()))
                    .product::<u64>();
                (text::dimensions((x.into(), y.into(), z.into())), volume)
            });
    html! {
        script type="importmap" { (PreEscaped(VIEWER_IMPORTS)) }
        @if dimensions.as_ref().is_some_and(|(_, volume)| *volume <= AUTO_LOAD_VOLUME) {
            (contents)
            script type="module" src=(VIEWER_JS.url()) {}
        } @else {
            div data-viewer-gate class="overflow-hidden rounded-overlay border border-line bg-sidebar" {
                @if let Some(thumbnail) = thumbnail {
                    div class="relative flex aspect-[4/3] max-h-[50vh] items-center justify-center border-b border-line text-meta text-muted" {
                        img data-thumbnail src=(thumbnail) alt="Isometric preview of the schematic"
                            width="640" height="480" class="absolute inset-0 size-full object-contain";
                    }
                }
                div class="flex flex-col items-start gap-2 p-4" {
                    p id="viewer-size" class="font-semibold tabular-nums" {
                        @if let Some((dimensions, volume)) = dimensions {
                            (dimensions) " H×W×D · " (text::grouped(volume)) " blocks in the bounding box"
                        } @else {
                            "Schematic dimensions unavailable"
                        }
                    }
                    p id="viewer-warning" class="text-muted" {
                        "Loading the 3D viewer may slow down or freeze your browser."
                    }
                    button type="button" data-load-viewer=(VIEWER_JS.url()) aria-describedby="viewer-size viewer-warning"
                        class="btn btn-quiet" { "Load 3D viewer" }
                }
                template { (contents) }
            }
        }
    }
}

/// The viewer's canvas, drawing `file`, and `before` too, hidden, if given,
/// with a choice of orbiting the build or flying through it.
fn viewer_canvas(file: &str, before: Option<&str>) -> Markup {
    html! {
        // The renderer sizes its canvas to the parent, so the parent's height
        // must be fixed or the two grow each other without bound.
        div class="relative h-[60vh] overflow-hidden rounded-overlay border border-line bg-sidebar desktop:h-[calc(100vh-12rem)]" {
            canvas id="viewer" data-src=(file) data-before=[before] aria-label="3D view of the schematic" tabindex="-1"
                class="absolute inset-0 size-full" {}
            p id="viewer-status" role="status" class="absolute inset-0 flex items-center justify-center p-6 text-center text-muted" {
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
    }
}

#[test]
fn the_viewer_only_pauses_above_the_volume_limit() {
    let page =
        viewer_3d("/example.schem", Some([20, 50, 100]), None).into_string();
    assert!(page.contains(r#"<script type="module" src="/viewer.js?v="#));
    assert!(!page.contains("Load 3D viewer"));

    let page =
        viewer_3d("/example.schem", Some([20, 50, 101]), None).into_string();
    assert!(!page.contains(r#"<script type="module" src="/viewer.js?v="#));
    assert!(
        page.contains("50×20×101 H×W×D · 101,000 blocks in the bounding box")
    );
}
