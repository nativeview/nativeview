//! Native headless verification of `BlurShowcaseApp`: `BlurSurface` table state transitions,
//! `STACKING_CONTEXT` flag enforcement, and `BlurWebSystem` CSS emission across every control.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::table::table_flags;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_blur_showcase::create_blur_surface;
use nativeview_blur_showcase::state::{
    material_test_id, next_material, BlurIntensity, BlurTint, ALL_MATERIALS,
};
use nativeview_blur_web::BlurWebSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::NvTable;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

struct BlurHarness {
    surface: ReactiveSurface,
    headless: HeadlessBackend,
    web: WebBackend,
    frame: FrameId,
}

impl BlurHarness {
    fn new() -> Self {
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );
        let mut web = WebBackend::new();
        web.register_table_system(BlurWebSystem);

        let mut harness = Self {
            surface: create_blur_surface(),
            headless,
            web,
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn commit(&mut self) {
        self.frame = self.frame.next();
        self.surface
            .commit_to(self.frame, &mut self.headless)
            .expect("headless commit succeeded");
    }

    fn press(&mut self, test_id: &str) {
        let node = self
            .surface
            .store()
            .find_by_test_id(test_id)
            .expect("target test_id must exist");
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            10.0,
            10.0,
        );
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn blur_card_row(&self) -> (BlurMaterial, f32, Option<nativeview_store::Rgba>) {
        let store = self.surface.store();
        let card = store
            .find_by_test_id("blur-surface-card")
            .expect("blur-surface-card exists");
        let row = store
            .try_row::<BlurSurface>(card)
            .expect("BlurSurface row must be attached");
        (row.material(), row.intensity(), row.tint())
    }

    fn ssr_html(&self) -> String {
        self.web
            .render_ssr_document(self.surface.store(), &Default::default())
    }
}

#[test]
fn initial_blur_surface_declares_stacking_context_and_default_state() {
    let harness = BlurHarness::new();
    let store = harness.surface.store();

    assert_ne!(
        BlurSurface::DESC.flags & table_flags::STACKING_CONTEXT,
        0,
        "BlurSurface must declare table_flags::STACKING_CONTEXT"
    );
    assert!(
        store.stacking_context_tables().contains(BlurSurface::slot()),
        "NodeStore must track BlurSurface in stacking_context_tables"
    );

    let (mat, intensity, tint) = harness.blur_card_row();
    assert_eq!(mat, BlurMaterial::Regular);
    assert!((intensity - 1.0).abs() < f32::EPSILON);
    assert_eq!(tint, BlurTint::FrostedLight.rgba());

    let html = harness.ssr_html();
    assert!(
        html.contains("backdrop-filter:blur(16px)"),
        "expected Regular*1.0 backdrop-filter:blur(16px) in SSR output"
    );
    assert!(
        html.contains("background-color:rgba(241,245,249,"),
        "expected FrostedLight rgba tint in SSR output"
    );
}

#[test]
fn interactive_material_intensity_and_tint_clicks_update_table_and_css() {
    let mut harness = BlurHarness::new();

    for expected_mat in ALL_MATERIALS {
        harness.press(material_test_id(expected_mat));
        let (mat, intensity, _) = harness.blur_card_row();
        assert_eq!(mat, expected_mat);
        assert!((intensity - 1.0).abs() < f32::EPSILON);
        let expected_css = format!("backdrop-filter:blur({}px)", expected_mat.css_blur_px());
        assert!(
            harness.ssr_html().contains(&expected_css),
            "SSR must emit `{expected_css}` for {expected_mat:?}"
        );
    }

    // Cycle button wraps SystemMaterial -> UltraThin -> Thin -> ...
    let mut cur = BlurMaterial::SystemMaterial;
    for _ in 0..ALL_MATERIALS.len() {
        harness.press("action-cycle-material");
        cur = next_material(cur);
        assert_eq!(harness.blur_card_row().0, cur);
    }

    // Intensity presets scale blur radius cleanly.
    harness.press(material_test_id(BlurMaterial::Thick));
    for preset in BlurIntensity::ALL {
        harness.press(preset.test_id());
        let (mat, intensity, _) = harness.blur_card_row();
        assert_eq!(mat, BlurMaterial::Thick);
        assert!((intensity - preset.factor()).abs() < f32::EPSILON);
        let expected_px = BlurMaterial::Thick.css_blur_px() * preset.factor();
        let expected_css = format!("backdrop-filter:blur({expected_px}px)");
        assert!(
            harness.ssr_html().contains(&expected_css),
            "SSR must emit `{expected_css}` for Thick @ {preset:?}"
        );
    }

    // Tint presets attach and detach optional RGBA tint.
    for preset in BlurTint::ALL {
        harness.press(preset.test_id());
        assert_eq!(harness.blur_card_row().2, preset.rgba());
        let html = harness.ssr_html();
        match preset.rgba() {
            Some(c) => {
                let needle = format!("background-color:rgba({},{},{},", c.r(), c.g(), c.b());
                assert!(
                    html.contains(&needle),
                    "expected tint `{needle}` in SSR for {preset:?}"
                );
            }
            None => {
                assert!(
                    !html.contains("backdrop-filter:blur(24px);-webkit-backdrop-filter:blur(24px);background-color:"),
                    "TintPreset::None must omit tint background-color on the blur card"
                );
            }
        }
    }
}
