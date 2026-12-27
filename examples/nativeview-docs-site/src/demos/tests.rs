//! Unit tests for `/demos` catalog and `/demos/<slug>` studio interactions.

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_demos::DEMOS;
use nativeview_docs::DocsViewport;
use nativeview_interop::traits::PlatformOs;
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_motion::MotionValues;
use nativeview_tables::tables::{DebugId, Display, Layout};
use nativeview_view::ReactiveSurface;

use crate::{create_nv_docs_surface, register_web_systems};

struct Harness {
    surface: ReactiveSurface,
    backend: WebBackend,
    frame: u64,
}

impl Harness {
    fn mount(route: &str) -> Self {
        let mut backend = WebBackend::new();
        register_web_systems(backend.table_registry_mut());
        let mut surface = create_nv_docs_surface(route, "", DocsViewport::desktop_default());
        {
            let _enter = surface.runtime().enter();
            provide_root_host_traits(PlatformOs::Web, &backend.host_environment_batch());
        }
        surface
            .commit_to(FrameId(1), &mut backend)
            .expect("initial commit_to");
        Self {
            surface,
            backend,
            frame: 1,
        }
    }

    fn maybe_find(&self, test_id: &str) -> Option<NodeId> {
        let store = self.surface.store();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if let Some(dbg) = store.try_row::<DebugId>(id)
                && dbg.test_id() == test_id
            {
                return Some(id);
            }
            if store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == Display::None)
            {
                continue;
            }
            for &child in store.children(id).iter().rev() {
                stack.push(child);
            }
        }
        None
    }

    fn find(&self, test_id: &str) -> NodeId {
        self.maybe_find(test_id)
            .unwrap_or_else(|| panic!("missing test_id={test_id}"))
    }

    fn press(&mut self, test_id: &str) {
        let id = self.find(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, TimestampUs(self.frame * 1000), 10.0, 10.0);
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit after press");
    }

    fn focus(&mut self, test_id: &str) {
        let id = self.find(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_focus(SurfaceId::ROOT, id, TimestampUs(self.frame * 1000));
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit after focus");
    }
}

#[test]
fn demos_catalog_filters_categories_full_apps_and_wakes_on_focus() {
    let mut h = Harness::mount("/demos");
    assert!(h.maybe_find("demos-catalog-page").is_some());
    assert!(h.maybe_find("demos-search-input").is_some());
    assert!(h.maybe_find("demos-category-rail").is_some());
    assert!(h.maybe_find("demos-full-apps-section").is_some());

    for spec in DEMOS {
        assert!(
            h.maybe_find(&format!("demo-card-{}", spec.slug)).is_some(),
            "missing card for {}",
            spec.slug
        );
    }

    // Frame 0 rests on static previews without eagerly pulling live demo split chunks.
    assert!(!h.surface.mounted_split_chunks().contains("demo_live_flight_search"));

    // Keyboard focus wakes the card immediately and mounts its lazy live split chunk.
    h.focus("demo-card-stage-flight-search");
    assert!(h.surface.mounted_split_chunks().contains("demo_live_flight_search"));

    // Filter to Shaders & Canvas category.
    h.press("demos-cat-shaders-and-canvas");
    assert!(h.maybe_find("demo-card-shader-field").is_some());
    assert!(h.maybe_find("demo-card-flight-search").is_none());
    assert!(h.maybe_find("demos-full-apps-section").is_none());

    // Filter to Full Apps.
    h.press("demos-cat-full-apps");
    assert!(h.maybe_find("demos-grid").is_none());
    assert!(h.maybe_find("demo-full-app-studio").is_some());
    assert!(h.maybe_find("demo-full-app-kitchen-sink").is_some());

    // Return to All and navigate to flight-search studio.
    h.press("demos-cat-all");
    assert!(h.maybe_find("demo-card-flight-search").is_some());
    h.press("demo-open-flight-search");
    assert!(h.maybe_find("demo-stage-page").is_some());
}

#[test]
fn demo_stage_controls_time_scale_code_qr_and_resets_on_leave_and_unmount() {
    MotionValues::global().set_time_scale(1.0);
    {
        let mut h = Harness::mount("/demos/flight-search");
        assert!(h.maybe_find("demo-stage-page").is_some());
        assert!(h.maybe_find("demo-studio-bar").is_some());
        assert!(h.maybe_find("demo-stage-frame").is_some());
        assert!(h.maybe_find("demo-code-panel-flight-search").is_none());

        // Frame switching + Reset.
        h.press("demo-frame-phone");
        h.press("demo-frame-wide");
        h.press("demo-frame-auto");
        h.press("demo-reset-btn");

        // Slow-mo toggle updates global motion time scale.
        h.press("demo-speed-025");
        assert!((MotionValues::global().time_scale() - 0.25).abs() < 0.01);

        // Reduced motion toggle + Code panel + QR handoff popover.
        h.press("demo-reduced-motion-toggle");
        h.press("demo-code-toggle");
        assert!(h.maybe_find("demo-code-panel-flight-search").is_some());

        h.press("demo-handoff-flight-search-toggle");
        assert!(h.maybe_find("demo-handoff-card-flight-search").is_some());

        // Navigating back to /demos resets global time_scale to 1.0 immediately (even under KeepAliveSwitch).
        h.press("demo-back-link");
        assert!(h.maybe_find("demos-catalog-page").is_some());
        assert!(
            (MotionValues::global().time_scale() - 1.0).abs() < 0.01,
            "leaving demo stage must reset MotionValues time_scale to 1.0"
        );
    }

    // Unmounting while slow-mo is active also resets time_scale to 1.0 via on_cleanup.
    {
        let mut h = Harness::mount("/demos/fluid-sheet");
        h.press("demo-speed-05");
        assert!((MotionValues::global().time_scale() - 0.5).abs() < 0.01);
        assert!(h.maybe_find("demo-nav-prev").is_some());
        assert!(h.maybe_find("demo-nav-next").is_some());
    }
    assert!(
        (MotionValues::global().time_scale() - 1.0).abs() < 0.01,
        "unmounting demo stage must reset MotionValues time_scale to 1.0"
    );
}

#[test]
fn custom_routes_match_nativeview_demos_catalog() {
    for spec in DEMOS {
        let meta = crate::site::custom_route_meta(spec.route)
            .unwrap_or_else(|| panic!("missing CUSTOM_ROUTES entry for {}", spec.route));
        assert!(
            meta.title.starts_with(spec.title),
            "CUSTOM_ROUTES title '{}' must start with '{}'",
            meta.title,
            spec.title
        );
        assert_eq!(meta.description, spec.tagline);
    }
}
