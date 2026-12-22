//! End-to-end verification of `[INV:ui-focus-ring-outline]`:
//! 1. Focusing `nativeview-ui` controls (`Button`, `Input`, `Checkbox`, `Switch`, `Slider`)
//!    via keyboard (`:focus-visible`) never changes `border_width` and causes ZERO layout shift on
//!    the focused control or its siblings.
//! 2. Skia pixel rendering paints the focus outline outside the border box and clears it cleanly
//!    on blur, matching Web Option-5 SSR `:focus-visible{outline:2px solid ...;outline-offset:2px;}`.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{FocusModality, PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, ReactiveSurface, View};

#[component]
fn FocusRingApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Node(style: TypedStyle::col().padding(24.0).gap(16.0).bg(ColorRgba::WHITE)) {
                Button(test_id: "btn-primary", variant: ButtonVariant::Primary) { "Primary Action" }
                Button(test_id: "btn-sibling", variant: ButtonVariant::Secondary) { "Sibling After" }
                Input(id: "email-inp", test_id: "inp-email", placeholder: "Email")
                Checkbox(test_id: "cb-accept", checked: CheckboxState::Unchecked, label: "Accept")
                Switch(test_id: "sw-alerts", checked: false, label: "Alerts")
                Slider(test_id: "sl-vol", value: 50.0, min: 0.0, max: 100.0)
            }
        }
    }
}

#[test]
fn nativeview_ui_controls_use_layout_neutral_outline_on_focus_with_skia_web_parity() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || FocusRingApp::builder().build());

    let mut skia = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 480.0,
            height: 480.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId::ZERO.next(), &mut skia)
        .expect("skia commit");

    let store = surface.store();
    let find = |tid: &str| store.find_by_test_id(tid).unwrap_or_else(|| panic!("missing test_id {tid}"));
    let btn = find("btn-primary");
    let sib = find("btn-sibling");
    let inp = find("inp-email");
    let cb = find("cb-accept");
    let sw = find("sw-alerts");
    let sl = find("sl-vol-track");

    let controls = [btn, sib, inp, cb, sw, sl];
    let idle_rects: Vec<_> = controls
        .iter()
        .map(|&id| skia.layout_of(id).expect("idle layout rect"))
        .collect();
    let idle_border_widths: Vec<f32> = controls
        .iter()
        .map(|&id| skia.layout_tree().effective_visual(store, id).border_width)
        .collect();

    // 1. Focus each control with keyboard modality (`:focus-visible`) and verify:
    //    - ZERO layout shift across ALL controls and siblings
    //    - border_width stays IDENTICAL to idle
    //    - outline_width == 2.0 and outline_color == Theme::LIGHT.border.focus
    for (idx, &target) in [btn, inp, cb, sw, sl].iter().enumerate() {
        let ctrl_idx = controls.iter().position(|&c| c == target).unwrap();
        skia.set_focused_node_with_modality(store, Some(target), FocusModality::Keyboard);
        for (i, &c) in controls.iter().enumerate() {
            assert_eq!(
                skia.layout_of(c).expect("focused rect"),
                idle_rects[i],
                "focusing control #{idx} must never shift control #{i}"
            );
        }
        let eff = skia.layout_tree().effective_visual(store, target);
        assert_eq!(
            eff.border_width, idle_border_widths[ctrl_idx],
            "focusing control #{idx} must never change border_width ([INV:ui-focus-ring-outline])"
        );
        let resolved_bb = skia
            .layout_tree()
            .scene()
            .style_cascade()
            .effective_resolved_box_borders(store, target, &eff);
        let ring = resolved_bb
            .ring
            .unwrap_or_else(|| panic!("focused control #{idx} must resolve a decoupled focus ring"));
        assert_eq!(
            ring.width, 2.0,
            "focused control #{idx} must render a 2px layout-neutral focus ring"
        );
        assert_eq!(
            ring.offset_width, 2.0,
            "focused control #{idx} must render a 2px ring offset"
        );
        assert_eq!(
            ColorRgba::from(ring.color),
            Theme::LIGHT.border.focus,
            "focused control #{idx} ring color must match theme focus color"
        );
    }

    // 2. Skia pixel check on `btn-primary`: focusing paints the focus ring 2–4px outside the
    //    button border box and blurring restores the exact white backdrop.
    let btn_rect = idle_rects[0];
    let probe_x = (btn_rect.x - 3.0).round() as u32;
    let probe_y = (btn_rect.y + btn_rect.height * 0.5).round() as u32;
    let mut buf = PixelBuffer::new(480, 480);

    skia.set_focused_node_with_modality(store, None, FocusModality::Programmatic);
    skia.rasterize(&mut buf, ColorRgba::WHITE);
    assert_eq!(
        buf.get_rgb(probe_x, probe_y),
        Some((255, 255, 255)),
        "blurred button must have clean white backdrop outside border box"
    );

    skia.set_focused_node_with_modality(store, Some(btn), FocusModality::Keyboard);
    skia.rasterize(&mut buf, ColorRgba::WHITE);
    let focus_c = Theme::LIGHT.border.focus;
    assert_eq!(
        buf.get_rgb(probe_x, probe_y),
        Some((focus_c.r, focus_c.g, focus_c.b)),
        "focused button must paint focus ring pixels outside border box at ({probe_x}, {probe_y})"
    );

    skia.set_focused_node_with_modality(store, None, FocusModality::Programmatic);
    skia.rasterize(&mut buf, ColorRgba::WHITE);
    assert_eq!(
        buf.get_rgb(probe_x, probe_y),
        Some((255, 255, 255)),
        "blurring button must clear focus ring pixels cleanly with zero trails"
    );

    // 3. Web Option-5 SSR parity check: emitted stylesheet uses decoupled multi-layer `box-shadow`
    //    for `:focus-visible` rings (never colliding with `outline` and NEVER emitting border-width hacks).
    let web = WebBackend::new();
    let ssr = web.render_ssr(store);
    assert!(
        ssr.style_css.contains(":focus-visible){box-shadow:0 0 0 2px ")
            || ssr.style_css.contains(":focus-visible{box-shadow:0 0 0 2px "),
        "Web SSR must emit decoupled multi-layer box-shadow for :focus-visible rings, got:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(",0 0 0 4px "),
        "Web SSR must emit outer offset+width (4px) ring shadow layer, got:\n{}",
        ssr.style_css
    );
    assert!(
        !ssr.style_css.contains(":focus-visible{border:")
            && !ssr.style_css.contains(":focus{border:"),
        "Web SSR must never emit border-width hacks on :focus/:focus-visible, got:\n{}",
        ssr.style_css
    );
}
