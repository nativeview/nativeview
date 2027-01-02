//! The `underlines` demo and its snippet: they mount, hydrate without a mismatch, and every control
//! changes the line under the link.
#![cfg(test)]

#[path = "../../snippets/styling.rs"]
#[allow(dead_code, reason = "`tests/snippets.rs` mounts the other regions")]
mod styling;
#[path = "../support/mod.rs"]
mod support;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_docs::DocsViewport;
use nativeview_docs_site::{create_nv_docs_surface, register_web_systems, render_nv_docs_ssr};
use nativeview_interop::traits::PlatformOs;
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_store::{Length, NodeStore};
use nativeview_tables::tables::{TextDecoration, TextDecorationStyle, Typography};
use nativeview_ui::prelude::*;
use nativeview_view::{ReactiveSurface, view};

use support::InteractiveHarness;

fn lines(store: &NodeStore) -> Vec<(TextDecoration, bool, Length, Length)> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<Typography>(id))
        .filter(|t| !t.text_decoration().is_empty())
        .map(|t| {
            let color = t.text_decoration_color().is_some();
            (t.text_decoration(), color, t.text_decoration_thickness(), t.text_underline_offset())
        })
        .collect()
}

#[test]
fn the_snippet_has_a_colored_underline_and_a_colored_strike() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || view! { UiProvider { styling::TravelNotes() } });
    let mut backend = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("mount the snippet");
    let two = Length::points(2.0);
    assert_eq!(
        lines(surface.store()),
        [
            (TextDecoration::UNDERLINE, true, two, Length::points(4.0)),
            (TextDecoration::LINE_THROUGH, true, two, Length::AUTO),
        ]
    );
}

#[test]
fn every_control_changes_the_line() {
    let mut h = InteractiveHarness::mount("/docs/guides/styling");
    let line = |h: &InteractiveHarness| {
        let t = h.surface.store().try_row::<Typography>(h.find("pg-underlines-link")).expect("text style");
        (
            t.text_decoration_color().is_some(),
            t.text_decoration_style(),
            t.text_decoration_thickness(),
            t.text_underline_offset(),
        )
    };
    let solid = TextDecorationStyle::Solid;
    assert_eq!(line(&h), (true, solid, Length::points(2.0), Length::points(4.0)));
    h.press("pg-underlines-color-option-text");
    h.press("pg-underlines-thickness-option-auto");
    h.press("pg-underlines-offset-option-auto");
    assert_eq!(line(&h), (false, solid, Length::AUTO, Length::AUTO));
    h.press("pg-underlines-style-option-wavy");
    h.press("pg-underlines-thickness-option-4");
    h.press("pg-underlines-offset-option-8");
    assert_eq!(line(&h), (false, TextDecorationStyle::Wavy, Length::points(4.0), Length::points(8.0)));
}

#[test]
fn the_page_hydrates_the_demo_without_a_mismatch() {
    let ssr = render_nv_docs_ssr("/docs/guides/styling", "", DocsViewport::desktop_default()).expect("styling SSR");
    for text in ["pg-underlines-root", "underline-offset-4", "text_underline_offset"] {
        assert!(ssr.html.contains(text), "styling SSR lacks `{text}`");
    }
    for viewport in [DocsViewport::desktop_default(), DocsViewport::new(390.0, 844.0)] {
        let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
        register_web_systems(hydrated.table_registry_mut());
        let mut surface = create_nv_docs_surface("/docs/guides/styling", "", viewport);
        {
            let _enter = surface.runtime().enter();
            provide_root_host_traits(PlatformOs::Web, &hydrated.host_environment_batch());
        }
        surface.commit_to(FrameId(1), &mut hydrated).expect("hydrate /docs/guides/styling");
        let report = hydrated.hydration_report();
        assert!(report.is_clean(), "{}: {:?}", viewport.mode_label(), report.mismatches);
    }
}
