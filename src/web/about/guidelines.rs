//! The public submission guidelines and how to report a build.

use maud::{Markup, html};

use crate::{
    account::User,
    web::ui::{PAGE_TITLE, SECTION_TITLE, layout::base},
};

pub(super) fn page(viewer: Option<&User>) -> Markup {
    base(
        viewer,
        "Community submission guidelines",
        "/about/guidelines",
        &html! {
            div class="max-w-prose leading-prose" {
                h1 class={ (PAGE_TITLE) " mb-4" } { "Community submission guidelines" }

                h2 class={ (SECTION_TITLE) " mt-8 mb-2" } { "Test and describe your build" }
                p class="mb-4" {
                    "Test the schematic you plan to upload in Minecraft. Describe what it does, how to use its inputs and outputs, and any known limitations. Choose an accurate category and tags, and give measured values for any specs you fill in yourself. "
                    a href="/about/recognized" { "How builds are recognized" } " explains what RedstoneDB tests automatically."
                }

                h2 class={ (SECTION_TITLE) " mt-8 mb-2" } { "Credit the original work" }
                p class="mb-4" {
                    "List the circuit’s designers under Authors and credit other people who helped under Contributors. If you adapted an existing design, link to the source when you can and explain what you changed. If you’re archiving someone else’s build, give the original designers credit and identify where it came from."
                }

                h2 class={ (SECTION_TITLE) " mt-8 mb-2" } { "Disclose generated or tool-assisted work" }
                p class="mb-4" {
                    "If you used AI, a generator, or a synthesis tool to make the build, name the tool in the description. Explain what it produced and what you designed or improved, and test the finished build yourself. Raw generated output, untested variations, and batches of near-identical builds are not allowed."
                }

                h2 class={ (SECTION_TITLE) " mt-8 mb-2" } { "Avoid duplicate entries" }
                p class="mb-4" {
                    "Search for the build before uploading. Pick one representative example when several variants do essentially the same thing. When you share a distinct variant, describe the design change or trade-off that makes it worth a separate entry. Use a new version for fixes to your existing build."
                }

                h2 class={ (SECTION_TITLE) " mt-8 mb-2" } { "Report a problem" }
                p class="mb-4" {
                    "To flag missing or incorrect credit, misleading build information, spam, inappropriate content, or another problem, sign in, open the build’s More menu, and choose Report build. Select a reason, explain what needs review, and include an evidence link if you have one. For example, name the incorrect field and give the correct value, or link to the original design or duplicate entry."
                }
                p class="mb-4" {
                    "Moderators may hide or remove builds that break these guidelines and restrict an account’s access to uploads."
                }
            }
        },
    )
}
