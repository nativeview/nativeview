//! Native headless verification of `BlurShowcaseApp`: `BlurSurface` table state transitions,
//! `STACKING_CONTEXT` flag enforcement, badge/card text sync, and `BlurWebSystem` CSS scoped
//! strictly to the `blur-surface-card` element's `style` attribute.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::table::table_flags;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_blur_showcase::create_blur_surface;
use nativeview_blur_showcase::state::{
    effective_blur_px, material_label, material_test_id, next_material, BlurIntensity, BlurTint,
    ALL_MATERIALS,
};
use nativeview_blur_web::BlurWebSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::tables::TextContent;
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

    fn text_of(&self, test_id: &str) -> String {
        let store = self.surface.store();
        let node = store
            .find_by_test_id(test_id)
            .expect("text test_id must exist");
        collect_subtree_text(store, node)
    }

    fn blur_card_inline_style(&self) -> String {
        let html = self
            .web
            .render_ssr_document(self.surface.store(), &Default::default());
        let marker = "data-testid=\"blur-surface-card\"";
        let marker_idx = html
            .find(marker)
            .expect("SSR HTML must contain blur-surface-card");
        let tag_start = html[..marker_idx]
            .rfind('<')
            .expect("opening tag for blur-surface-card");
        let tag_end = html[marker_idx..]
            .find('>')
            .map(|off| marker_idx + off)
            .expect("closing bracket for blur-surface-card");
        let open_tag = &html[tag_start..tag_end];
        let style_key = "style=\"";
        let style_start = open_tag
            .find(style_key)
            .expect("blur-surface-card opening tag must carry inline style attribute")
            + style_key.len();
        let style_end = open_tag[style_start..]
            .find('"')
            .map(|off| style_start + off)
            .expect("closing quote for blur-surface-card style attribute");
        open_tag[style_start..style_end].to_owned()
    }
}

fn collect_subtree_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&collect_subtree_text(store, child));
    }
    out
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

    let card_style = harness.blur_card_inline_style();
    assert!(
        card_style.contains("backdrop-filter:blur(16px);-webkit-backdrop-filter:blur(16px);"),
        "expected Regular*1.0 backdrop-filter on blur-surface-card, got `{card_style}`"
    );
    let expected_alpha = f32::from(46u8) / 255.0;
    let expected_tint = format!("background-color:rgba(241,245,249,{expected_alpha});");
    assert!(
        card_style.contains(&expected_tint),
        "expected FrostedLight tint `{expected_tint}` on blur-surface-card, got `{card_style}`"
    );

    assert_eq!(harness.text_of("badge-material"), "Regular");
    assert_eq!(harness.text_of("badge-intensity"), "100% (16.0px)");
    assert_eq!(harness.text_of("badge-tint"), "Frosted Light");
    assert_eq!(harness.text_of("blur-card-title"), "Regular Material");
    assert_eq!(
        harness.text_of("blur-card-readout"),
        "Backdrop blur: 16.0px · Intensity 100% · Tint: Frosted Light"
    );
}

#[test]
fn interactive_material_intensity_and_tint_clicks_update_table_css_and_readouts() {
    let mut harness = BlurHarness::new();

    for expected_mat in ALL_MATERIALS {
        harness.press(material_test_id(expected_mat));
        let (mat, intensity, _) = harness.blur_card_row();
        assert_eq!(mat, expected_mat);
        assert!((intensity - 1.0).abs() < f32::EPSILON);
        let px = expected_mat.css_blur_px();
        let expected_css = format!("backdrop-filter:blur({px}px);-webkit-backdrop-filter:blur({px}px);");
        let card_style = harness.blur_card_inline_style();
        assert!(
            card_style.contains(&expected_css),
            "blur-surface-card style must contain `{expected_css}` for {expected_mat:?}, got `{card_style}`"
        );
        assert_eq!(harness.text_of("badge-material"), material_label(expected_mat));
        assert_eq!(
            harness.text_of("blur-card-title"),
            format!("{} Material", material_label(expected_mat))
        );
    }

    // Cycle button wraps SystemMaterial -> UltraThin -> Thin -> ...
    let mut cur = BlurMaterial::SystemMaterial;
    for _ in 0..ALL_MATERIALS.len() {
        harness.press("action-cycle-material");
        cur = next_material(cur);
        assert_eq!(harness.blur_card_row().0, cur);
    }

    // Intensity presets scale blur radius cleanly and update badges/readouts.
    harness.press(material_test_id(BlurMaterial::Thick));
    for preset in BlurIntensity::ALL {
        harness.press(preset.test_id());
        let (mat, intensity, _) = harness.blur_card_row();
        assert_eq!(mat, BlurMaterial::Thick);
        assert!((intensity - preset.factor()).abs() < f32::EPSILON);
        let expected_px = effective_blur_px(BlurMaterial::Thick, preset);
        let expected_css =
            format!("backdrop-filter:blur({expected_px}px);-webkit-backdrop-filter:blur({expected_px}px);");
        let card_style = harness.blur_card_inline_style();
        assert!(
            card_style.contains(&expected_css),
            "blur-surface-card style must contain `{expected_css}` for Thick @ {preset:?}, got `{card_style}`"
        );
        assert_eq!(
            harness.text_of("badge-intensity"),
            format!("{} ({expected_px:.1}px)", preset.label())
        );
    }

    // Tint presets attach exact RGBA + alpha and detach completely on BlurTint::None.
    for preset in BlurTint::ALL {
        harness.press(preset.test_id());
        assert_eq!(harness.blur_card_row().2, preset.rgba());
        let card_style = harness.blur_card_inline_style();
        assert!(
            card_style.contains("backdrop-filter:blur(24px);"),
            "blur-surface-card must retain backdrop-filter across tint switches, got `{card_style}`"
        );
        assert_eq!(harness.text_of("badge-tint"), preset.label());
        assert!(
            harness
                .text_of("blur-card-readout")
                .ends_with(&format!("Tint: {}", preset.label())),
            "readout must reflect active tint `{}`",
            preset.label()
        );
        match preset.rgba() {
            Some(c) => {
                let a = f32::from(c.a()) / 255.0;
                let needle = format!("background-color:rgba({},{},{},{a});", c.r(), c.g(), c.b());
                assert!(
                    card_style.contains(&needle),
                    "expected tint `{needle}` on blur-surface-card for {preset:?}, got `{card_style}`"
                );
            }
            None => {
                assert!(
                    !card_style.contains("background-color:"),
                    "BlurTint::None must omit background-color on blur-surface-card, got `{card_style}`"
                );
            }
        }
    }
}
