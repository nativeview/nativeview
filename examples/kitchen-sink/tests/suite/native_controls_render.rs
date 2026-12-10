//! Web SSR semantic HTML and Skia per-control rasterization tests for all 11 native OS controls
//! in Kitchen Sink's `NativeControlsCard`.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_tables::TestIdExt;

use crate::common::{
    register_all_skia_systems, register_all_web_systems,
    register_base_skia_systems_and_measure_hooks,
};
use crate::native_controls::open_forms_headless;

/// Extracts the exact `<tag ...>...</tag>` element whose opening tag carries
/// `data-testid="{test_id}"`.
fn extract_element<'a>(html: &'a str, tag: &str, test_id: &str) -> Option<&'a str> {
    let open_prefix = format!("<{tag} ");
    let close_tag = format!("</{tag}>");
    let needle = format!("data-testid=\"{test_id}\"");
    let mut offset = 0usize;
    while let Some(rel_start) = html[offset..].find(&open_prefix) {
        let start = offset + rel_start;
        let rel_gt = html[start..].find('>')?;
        let open_end = start + rel_gt + 1;
        if html[start..open_end].contains(&needle) {
            let rel_close = html[open_end..].find(&close_tag)?;
            return Some(&html[start..open_end + rel_close + close_tag.len()]);
        }
        offset = open_end;
    }
    None
}

fn find_input_attrs<'a>(html: &'a str, test_id: &str) -> Option<&'a str> {
    let needle = format!("data-testid=\"{test_id}\"");
    html.split("<input ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains(&needle))
}

#[test]
fn native_controls_web_ssr_emits_all_eleven_semantic_html_elements() {
    let (app, _headless) = open_forms_headless(Viewport {
        width: 1280.0,
        height: 900.0,
        scale_factor: 1.0,
    });

    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);
    web.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );

    let ssr = web.render_ssr(app.surface().store());

    // 1. NativeButton -> exact <button ... data-testid="ks-native-button">Native Action (0)</button>
    let button_el =
        extract_element(&ssr.html, "button", "ks-native-button").expect("ks-native-button element");
    assert!(
        button_el.ends_with(">Native Action (0)</button>"),
        "expected NativeButton label inside its <button> element, got: {button_el}"
    );

    // 2. NativeSwitch -> <input ... type="checkbox" role="switch" ...>
    let switch_tag =
        find_input_attrs(&ssr.html, "ks-native-switch").expect("ks-native-switch <input>");
    assert!(switch_tag.contains("type=\"checkbox\""), "{switch_tag}");
    assert!(switch_tag.contains("role=\"switch\""), "{switch_tag}");
    assert!(switch_tag.contains(" checked"), "{switch_tag}");

    // 3. NativeCheckbox -> <input ... type="checkbox" ... data-nv-checkbox-state="indeterminate">
    let checkbox_tag =
        find_input_attrs(&ssr.html, "ks-native-checkbox").expect("ks-native-checkbox <input>");
    assert!(checkbox_tag.contains("type=\"checkbox\""), "{checkbox_tag}");
    assert!(
        checkbox_tag.contains("data-nv-checkbox-state=\"indeterminate\""),
        "{checkbox_tag}"
    );

    // 4. NativeSlider -> <input ... type="range" min="0" max="100" step="5" value="40">
    let slider_tag =
        find_input_attrs(&ssr.html, "ks-native-slider").expect("ks-native-slider <input>");
    assert!(slider_tag.contains("type=\"range\""), "{slider_tag}");
    assert!(
        slider_tag.contains("min=\"0\" max=\"100\" step=\"5\" value=\"40\""),
        "{slider_tag}"
    );

    // 5. NativeProgress -> <progress> (determinate + indeterminate)
    let det_prog = extract_element(&ssr.html, "progress", "ks-native-progress")
        .expect("ks-native-progress element");
    assert!(det_prog.contains("max=\"100\" value=\"40\""), "{det_prog}");
    let indet_prog = extract_element(&ssr.html, "progress", "ks-native-progress-indeterminate")
        .expect("ks-native-progress-indeterminate element");
    assert!(
        indet_prog.contains("data-nv-progress-indeterminate=\"1\""),
        "{indet_prog}"
    );

    // 6. NativeSelect -> exact <select ... data-testid="ks-native-select"> with placeholder + disabled + enabled <option>s
    let select_el =
        extract_element(&ssr.html, "select", "ks-native-select").expect("ks-native-select element");
    assert!(
        select_el.contains(
            "<option value=\"\" disabled hidden selected>Choose target platform</option>"
        ),
        "expected placeholder <option> inside ks-native-select: {select_el}"
    );
    assert!(
        select_el.contains("<option value=\"legacy\" disabled>Legacy X11 (disabled)</option>"),
        "expected disabled <option> inside ks-native-select: {select_el}"
    );
    assert!(
        select_el.contains("<option value=\"linux\">Linux (GTK4 / Qt 6)</option>"),
        "expected enabled <option> inside ks-native-select: {select_el}"
    );
    assert!(
        select_el.contains("<option value=\"windows\">Windows (Win32)</option>"),
        "expected windows <option> inside ks-native-select: {select_el}"
    );

    // 7. NativeDatePicker -> <input ... type="date" value="2026-11-25" min="2026-01-01" max="2026-12-31">
    let dp_tag = find_input_attrs(&ssr.html, "ks-native-date-picker")
        .expect("ks-native-date-picker <input>");
    assert!(dp_tag.contains("type=\"date\""), "{dp_tag}");
    assert!(
        dp_tag.contains("value=\"2026-11-25\" min=\"2026-01-01\" max=\"2026-12-31\""),
        "{dp_tag}"
    );

    // 8. NativeSegmentedControl -> element-scoped <div role="radiogroup"> without outer tabindex
    //    plus 4 inner <button type="button" role="radio"> children (active Day + disabled Year).
    let seg_el = extract_element(&ssr.html, "div", "ks-native-segmented")
        .expect("ks-native-segmented element");
    let (seg_open, seg_inner) = seg_el.split_once('>').expect("segmented opening tag");
    assert!(seg_open.contains("role=\"radiogroup\""), "{seg_open}");
    assert!(seg_open.contains("data-nv-segmented-control"), "{seg_open}");
    assert!(
        !seg_open.contains("tabindex="),
        "outer radiogroup div must not carry tabindex (single WAI-ARIA tab stop): {seg_open}"
    );
    assert!(
        seg_inner.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"0\" aria-checked=\"true\" tabindex=\"0\" data-nv-seg-selected=\"true\">Day</button>"
        ),
        "expected active Day radio button: {seg_inner}"
    );
    assert!(
        seg_inner.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"1\" aria-checked=\"false\" tabindex=\"-1\">Week</button>"
        ),
        "expected inactive Week radio button: {seg_inner}"
    );
    assert!(
        seg_inner.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"3\" aria-checked=\"false\" tabindex=\"-1\" disabled>Year (disabled)</button>"
        ),
        "expected disabled Year radio button: {seg_inner}"
    );

    // 9. NativeColorPicker -> <input ... type="color" value="<Theme::LIGHT accent>" ...>
    let cp_tag = find_input_attrs(&ssr.html, "ks-native-color-picker")
        .expect("ks-native-color-picker <input>");
    assert!(cp_tag.contains("type=\"color\""), "{cp_tag}");
    let init_hex = nativeview_ui::ColorHex::hex(nativeview_ui::Theme::LIGHT.status.accent.text);
    assert!(cp_tag.contains(&format!("value=\"{init_hex}\"")), "{cp_tag}");
    assert!(cp_tag.contains("data-nv-color-picker"), "{cp_tag}");

    // 10. NativeTimePicker -> <input ... type="time" value="09:30" min="08:00" max="18:00" step="60" ...>
    let tp_tag = find_input_attrs(&ssr.html, "ks-native-time-picker")
        .expect("ks-native-time-picker <input>");
    assert!(tp_tag.contains("type=\"time\""), "{tp_tag}");
    assert!(
        tp_tag.contains("value=\"09:30\" min=\"08:00\" max=\"18:00\" step=\"60\""),
        "{tp_tag}"
    );
    assert!(tp_tag.contains("data-nv-time-picker=\"true\""), "{tp_tag}");

    // 11. NativeStepper -> <div ... role="group" ... data-nv-stepper=""> with two inner <button>s
    let st_el = extract_element(&ssr.html, "div", "ks-native-stepper")
        .expect("ks-native-stepper element");
    let (st_open, st_inner) = st_el.split_once('>').expect("stepper opening tag");
    assert!(st_open.contains("role=\"group\""), "{st_open}");
    assert!(st_open.contains("data-nv-stepper"), "{st_open}");
    assert!(
        !st_open.contains("tabindex="),
        "outer stepper div must not carry tabindex: {st_open}"
    );
    assert!(
        st_inner.contains("data-nv-stepper-op=\"dec\""),
        "expected decrement button inside stepper: {st_inner}"
    );
    assert!(
        st_inner.contains("data-nv-stepper-op=\"inc\""),
        "expected increment button inside stepper: {st_inner}"
    );

    // Style layer ordering invariant: @layer nv-base must precede @layer nv-s.
    let base_pos = ssr.style_css.find("@layer nv-base{").expect("@layer nv-base");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("@layer nv-s");
    assert!(base_pos < struct_pos, "nv-base must precede nv-s in SSR CSS");
}

#[test]
fn native_controls_skia_measure_hooks_and_per_control_rasterization() {
    // Tall viewport so every card in `FormsSection` (including all 12 native control nodes inside
    // `NativeControlsCard`) lays out strictly within the rasterized pixel buffer without clipping.
    const VP_W: u32 = 1280;
    const VP_H: u32 = 4600;
    let vp = Viewport {
        width: VP_W as f32,
        height: VP_H as f32,
        scale_factor: 1.0,
    };
    let (app, _headless) = open_forms_headless(vp);

    let store = app.surface().store();
    let mut full = nativeview_store::ChangeSet::default();
    let mut stack = vec![nativeview_store::NodeId::ROOT];
    while let Some(id) = stack.pop() {
        full.created.push(id);
        stack.extend_from_slice(store.children(id));
    }

    // Full Skia backend (all 11 native control Skia painters + all measure hooks).
    let mut skia_with = SkiaBackend::new();
    register_all_skia_systems(&mut skia_with);
    skia_with.set_viewport(SurfaceId::ROOT, vp);
    skia_with.commit(store, &full).expect("skia_with commit");

    // Baseline Skia backend (identical measure hooks & non-native painters, ZERO native control
    // Skia painters). Any missing native control Skia system would produce 0 diff pixels in its box.
    let mut skia_without = SkiaBackend::new();
    register_base_skia_systems_and_measure_hooks(&mut skia_without);
    skia_without.set_viewport(SurfaceId::ROOT, vp);
    skia_without
        .commit(store, &full)
        .expect("skia_without commit");

    let mut buf_with = PixelBuffer::new(VP_W, VP_H);
    skia_with.rasterize_with_store(store, &mut buf_with, ColorRgba::BLACK);
    let mut buf_without = PixelBuffer::new(VP_W, VP_H);
    skia_without.rasterize_with_store(store, &mut buf_without, ColorRgba::BLACK);

    for tid in [
        "ks-native-button",
        "ks-native-switch",
        "ks-native-checkbox",
        "ks-native-slider",
        "ks-native-progress",
        "ks-native-progress-indeterminate",
        "ks-native-select",
        "ks-native-date-picker",
        "ks-native-segmented",
        "ks-native-color-picker",
        "ks-native-time-picker",
        "ks-native-stepper",
    ] {
        let id = store.get_by_test_id(tid).expect("native control mounted");
        let rect = skia_with.layout_of(id).expect("expected Skia layout rect");
        assert!(
            rect.width.is_finite()
                && rect.height.is_finite()
                && rect.width > 0.0
                && rect.height > 0.0,
            "native control '{tid}' must have non-zero measured layout rect, got {rect:?}"
        );
        assert!(
            rect.x >= 0.0
                && rect.y >= 0.0
                && rect.x + rect.width <= VP_W as f32
                && rect.y + rect.height <= VP_H as f32,
            "native control '{tid}' rect {rect:?} must lie strictly inside {VP_W}x{VP_H} raster buffer"
        );

        let x0 = rect.x.floor().max(0.0) as u32;
        let y0 = rect.y.floor().max(0.0) as u32;
        let x1 = (rect.x + rect.width).ceil().min(VP_W as f32) as u32;
        let y1 = (rect.y + rect.height).ceil().min(VP_H as f32) as u32;

        let mut diff_pixels = 0usize;
        for y in y0..y1 {
            for x in x0..x1 {
                if buf_with.get_rgb(x, y) != buf_without.get_rgb(x, y) {
                    diff_pixels += 1;
                }
            }
        }
        assert!(
            diff_pixels > 0,
            "native control '{tid}' Skia table system painted 0 distinct pixels inside {rect:?}"
        );
    }
}
