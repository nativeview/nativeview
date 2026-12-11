//! Verifies `DocsShell` (`DocsNavbar` + `docs-body`) respects live `SafeAreaInsets` on iOS
//! Dynamic Island / portrait and landscape orientations without double-padding.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::{DocsApp, DocsAppState, DocsHostServices, DocsRoute, DocsViewport};
use nativeview_interop::traits::{ReactiveTraitStore, SafeAreaInsets, TraitStore};
use nativeview_tables::tables::Layout;
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, TraitProvider};

use super::common::{build_config, build_fixture_site, build_playgrounds};

#[test]
fn docs_navbar_and_body_clear_dynamic_island_and_rotate_cleanly() {
    let initial = DocsAppState::new(
        build_config(),
        build_fixture_site(),
        build_playgrounds(),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::mobile_default(),
    );

    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let traits = ReactiveTraitStore::new_root(raw);
    let traits_for_mount = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(traits_for_mount, DocsApp::new(initial))
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let nav = surface
        .store()
        .find_by_test_id("docs-navbar")
        .expect("docs-navbar mounted");
    let nav_layout = surface.store().try_row::<Layout>(nav).expect("nav layout");
    assert!(
        nav_layout.padding_top().value() >= 59.0,
        "docs-navbar must pad top >= 59pt for Dynamic Island, got {:?}",
        nav_layout.padding_top()
    );
    assert!(
        nav_layout.min_height().value() >= nativeview_docs::tokens::NAVBAR_HEIGHT + 59.0,
        "docs-navbar min_height must grow by top safe area, got {:?}",
        nav_layout.min_height()
    );

    let body = surface
        .store()
        .find_by_test_id("docs-body")
        .expect("docs-body mounted");
    let body_layout = surface.store().try_row::<Layout>(body).expect("body layout");
    assert_eq!(
        body_layout.padding_top().value(),
        0.0,
        "docs-body must not double-pad top below DocsNavbar"
    );
    assert_eq!(
        body_layout.padding_bottom().value(),
        34.0,
        "docs-body must clear bottom home indicator"
    );

    // Rotate to landscape (notch on left/right = 59pt, bottom = 21pt, top = 0pt).
    surface.in_root_scope(|| {
        assert!(traits.set::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0)));
    });
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let nav_land = surface.store().try_row::<Layout>(nav).expect("nav layout");
    assert!(nav_land.padding_top().value() < 20.0);
    assert!(nav_land.padding_left().value() >= 59.0);
    assert!(nav_land.padding_right().value() >= 59.0);

    let body_land = surface.store().try_row::<Layout>(body).expect("body layout");
    assert_eq!(body_land.padding_left().value(), 59.0);
    assert_eq!(body_land.padding_right().value(), 59.0);
    assert_eq!(body_land.padding_bottom().value(), 21.0);
}
