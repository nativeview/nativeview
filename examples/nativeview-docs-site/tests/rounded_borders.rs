//! The `rounded-borders` demo and the border snippets of `docs/content/guides/styling.mdx`: they
//! mount, hydrate without a mismatch, react to every control and paint the edges they promise.
#![cfg(test)]

#[path = "../snippets/styling.rs"]
#[allow(dead_code, reason = "`tests/snippets.rs` mounts the other regions")]
mod styling;
mod support;

use std::cell::OnceCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_docs::DocsViewport;
use nativeview_docs_site::playgrounds::rounded_borders::RoundedBordersDemo;
use nativeview_docs_site::{
    create_nv_docs_surface, playground_registry, register_web_systems, render_nv_docs_ssr,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::PlatformOs;
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{
    Accessibility, AriaTriState, BorderCornerJoin, BoxBorders, CornerCurve, DebugId, Direction,
    EdgeStripe, EdgeStripeSide, Layout, Visual,
};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ReactiveSurface, view};

use support::InteractiveHarness;

fn stripe_of(store: &NodeStore, id: NodeId) -> Option<EdgeStripe> {
    let visual = store.try_row::<Visual>(id)?;
    store.resource::<BoxBorders>(visual.box_borders())?.stripe()
}

fn visible_stripes(store: &NodeStore) -> usize {
    store
        .live_nodes()
        .filter(|&id| stripe_of(store, id).is_some_and(|s| s.width > 0.0 && s.side == EdgeStripeSide::Start))
        .count()
}

#[test]
fn border_snippets_mount_and_the_builder_stripe_follows_its_signal() {
    let signal = Rc::new(OnceCell::new());
    let created = Rc::clone(&signal);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let overdue = *created.get_or_init(|| LocalSignal::new(true));
        view! {
            UiProvider {
                Col(gap: 12.0) {
                    styling::DeploymentNotices()
                    styling::InvoiceNotices(overdue: overdue)
                    styling::WorkspaceNotices()
                }
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 800.0, height: 800.0, scale_factor: 1.0 },
    );
    surface.commit_to(FrameId(1), &mut backend).expect("mount styling snippets");

    let store = surface.store();
    assert_eq!(visible_stripes(store), 3, "two invoice cards and the workspace card");
    let curved = store
        .live_nodes()
        .filter(|&id| {
            store
                .try_row::<Visual>(id)
                .is_some_and(|v| v.border_corner_join() == BorderCornerJoin::FollowCurve)
        })
        .count();
    assert_eq!(curved, 1, "only the card with `border-follow-curve`");

    {
        let _runtime = surface.runtime().enter();
        signal.get().expect("created on mount").set(false);
    }
    surface.commit_to(FrameId(2), &mut backend).expect("clear the stripe");
    assert_eq!(visible_stripes(surface.store()), 2, "`stripe_none` clears the builder stripe");
}

#[test]
fn styling_page_hydrates_the_demo_without_a_mismatch() {
    let registry = playground_registry();
    let entry = registry.get("rounded-borders").expect("registered demo");
    let code = &entry.meta.source_code;
    assert!(code.contains("stripe-s-4") && code.contains("border-s-4"), "Code tab: {code}");

    let ssr = render_nv_docs_ssr("/docs/guides/styling", "", DocsViewport::desktop_default())
        .expect("styling SSR");
    for text in ["Flat borders on rounded boxes", "Accent stripes", "pg-rounded-borders-root"] {
        assert!(ssr.html.contains(text), "styling SSR lacks `{text}`");
    }

    for viewport in [
        DocsViewport::desktop_default(),
        DocsViewport::new(1024.0, 768.0),
        DocsViewport::new(390.0, 844.0),
    ] {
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
        assert_eq!(report.replaced_nodes, 0);
    }
}

#[test]
fn every_control_changes_the_cards_it_names() {
    let mut h = InteractiveHarness::mount("/docs/guides/styling");

    let checked = |h: &InteractiveHarness, tid: &str| {
        h.surface.store().try_row::<Accessibility>(h.find(tid)).and_then(|a| a.checked())
    };
    let visual = |h: &InteractiveHarness, tid: &str| {
        let row = h.surface.store().try_row::<Visual>(h.find(tid)).expect("visual row");
        (row.border_corner_join(), row.corner_curve())
    };
    let direction = |h: &InteractiveHarness| {
        let stage = h.find("pg-rounded-borders-stage");
        h.surface.store().try_row::<Layout>(stage).expect("layout row").direction()
    };
    const EDGE_CARDS: [&str; 2] = ["pg-rounded-borders-single", "pg-rounded-borders-opposite"];
    const FULL_CARDS: [&str; 2] = ["pg-rounded-borders-stripe", "pg-rounded-borders-spinner-card"];

    for tid in EDGE_CARDS.into_iter().chain(FULL_CARDS) {
        assert_eq!(visual(&h, tid), (BorderCornerJoin::FlatClip, CornerCurve::Circular), "{tid}");
    }
    assert_eq!(direction(&h), Direction::Ltr);
    let stripe = stripe_of(h.surface.store(), h.find("pg-rounded-borders-stripe")).expect("stripe");
    assert_eq!((stripe.side, stripe.width), (EdgeStripeSide::Start, 4.0));

    h.press("pg-rounded-borders-join-option-curve");
    assert_eq!(checked(&h, "pg-rounded-borders-join-option-curve"), Some(AriaTriState::True));
    assert_eq!(checked(&h, "pg-rounded-borders-join-option-flat"), Some(AriaTriState::False));
    for tid in EDGE_CARDS {
        assert_eq!(visual(&h, tid).0, BorderCornerJoin::FollowCurve, "{tid}");
    }

    h.press("pg-rounded-borders-corner-option-squircle");
    for tid in EDGE_CARDS.into_iter().chain(FULL_CARDS) {
        assert_eq!(visual(&h, tid).1, CornerCurve::Continuous, "{tid}");
    }

    h.press("pg-rounded-borders-dir-option-rtl");
    assert_eq!(direction(&h), Direction::Rtl);

    h.press("pg-rounded-borders-join-option-flat");
    h.press("pg-rounded-borders-corner-option-round");
    h.press("pg-rounded-borders-dir-option-ltr");
    for tid in EDGE_CARDS.into_iter().chain(FULL_CARDS) {
        assert_eq!(visual(&h, tid), (BorderCornerJoin::FlatClip, CornerCurve::Circular), "{tid}");
    }
    assert_eq!(direction(&h), Direction::Ltr);
}

const SCALE: f32 = 2.0;
const WIDTH: f32 = 680.0;
const HEIGHT: f32 = 300.0;

/// The demo on the Skia backend, at a device scale of 2.
struct SkiaDemo {
    surface: ReactiveSurface,
    skia: SkiaBackend,
    frame: u64,
    theme: Theme,
}

impl SkiaDemo {
    fn mount(theme: Theme) -> Self {
        let mut skia = SkiaBackend::new();
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: WIDTH, height: HEIGHT, scale_factor: SCALE },
        );
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            ThemeProvider::builder()
                .theme(theme)
                .children(AnyView::new(RoundedBordersDemo::new()))
                .build()
        });
        surface.commit_to(FrameId(1), &mut skia).expect("mount the demo");
        Self { surface, skia, frame: 1, theme }
    }

    fn find(&self, tid: &str) -> NodeId {
        let store = self.surface.store();
        store
            .live_nodes()
            .find(|&id| store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid))
            .expect(tid)
    }

    fn press(&mut self, tid: &str) {
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, self.find(tid), TimestampUs(self.frame * 1000), 4.0, 4.0);
        assert!(self.surface.dispatch_events(batch.as_validated()), "press `{tid}`");
        self.frame += 1;
        self.surface.commit_to(FrameId(self.frame), &mut self.skia).expect("commit a press");
    }

    /// Paints a frame, also as `<name>.png` in `NV_ROUNDED_BORDERS_SKIA_DIR` if that is set.
    fn paint(&mut self, name: &str) -> PixelBuffer {
        let mut pixels = PixelBuffer::new((WIDTH * SCALE) as u32, (HEIGHT * SCALE) as u32);
        self.skia.rasterize_with_store(self.surface.store(), &mut pixels, self.theme.surface.sunken);
        if let Some(dir) = std::env::var_os("NV_ROUNDED_BORDERS_SKIA_DIR") {
            std::fs::create_dir_all(&dir).expect("create the image folder");
            let png = nativeview_image::encode_rgba_png(pixels.width(), pixels.height(), &pixels.to_rgba8())
                .expect("encode the frame");
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png)
                .expect("write the frame");
        }
        pixels
    }

    /// The pixel `dx` in from the left (or right, if negative) edge of `tid` and `dy` below its top.
    fn pixel(&self, pixels: &PixelBuffer, tid: &str, dx: f32, dy: f32) -> (u8, u8, u8) {
        let r = self.skia.layout_of(self.find(tid)).expect("laid out");
        let x = if dx < 0.0 { r.x + r.width + dx } else { r.x + dx };
        pixels.get_rgb((x * SCALE) as u32, ((r.y + dy) * SCALE) as u32).expect("inside the frame")
    }
}

fn rgb(color: ColorRgba) -> (u8, u8, u8) {
    (color.r, color.g, color.b)
}

#[test]
fn skia_paints_the_edges_and_mirrors_them() {
    for (scheme, theme) in [("light", Theme::LIGHT), ("dark", Theme::DARK)] {
        let mut demo = SkiaDemo::mount(theme);
        let accent = rgb(theme.status.accent.solid);
        let card = rgb(theme.surface.base);
        let single = "pg-rounded-borders-single";
        let stripe = "pg-rounded-borders-stripe";
        let mid = 30.0;

        let flat = demo.paint(&format!("{scheme}_flat"));
        assert_eq!(demo.pixel(&flat, single, 2.0, mid), accent, "{scheme}: border at the start");
        assert_eq!(demo.pixel(&flat, single, -2.0, mid), card, "{scheme}: none at the end");
        assert_eq!(demo.pixel(&flat, stripe, 3.0, mid), accent, "{scheme}: stripe inside the border");
        assert_eq!(demo.pixel(&flat, stripe, -3.0, mid), card, "{scheme}: none at the end");
        // Right of the bar and inside the corner: card, and accent if the border bends.
        assert_eq!(demo.pixel(&flat, single, 5.5, 4.0), card, "{scheme}: straight inner edge");
        let place = demo.skia.layout_of(demo.find(single));
        let stage = demo.skia.layout_of(demo.find("pg-rounded-borders-stage")).expect("laid out");
        assert_eq!((stage.x, stage.width), (20.0, 640.0), "{scheme}: centred, at most 640 wide");

        demo.press("pg-rounded-borders-join-option-curve");
        let curved = demo.paint(&format!("{scheme}_curved"));
        assert_eq!(demo.pixel(&curved, single, 5.5, 4.0), accent, "{scheme}: bent inner edge");
        assert_eq!(demo.skia.layout_of(demo.find(single)), place, "{scheme}: no layout shift");

        demo.press("pg-rounded-borders-join-option-flat");
        demo.press("pg-rounded-borders-corner-option-squircle");
        let squircle = demo.paint(&format!("{scheme}_squircle"));
        assert_ne!(squircle.pixels(), flat.pixels(), "{scheme}: another corner contour");

        demo.press("pg-rounded-borders-dir-option-rtl");
        let rtl = demo.paint(&format!("{scheme}_squircle_rtl"));
        for (tid, inset) in [(single, 2.0), (stripe, 3.0)] {
            assert_eq!(demo.pixel(&rtl, tid, -inset, mid), accent, "{scheme}: {tid} at the right");
            assert_eq!(demo.pixel(&rtl, tid, inset, mid), card, "{scheme}: {tid} not at the left");
        }
    }
}
