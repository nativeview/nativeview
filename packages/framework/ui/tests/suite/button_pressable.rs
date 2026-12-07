//! Cross-backend tests for [`Pressable`], [`NativeButton`], [`Button`], and [`IconButton`]
//! across Headless (`NodeStore` / keyboard / press / haptics), Web SSR (`ButtonWebSystem` &
//! `PressableWebSystem` + CSS cascade precedence), and Skia (`ButtonSkiaSystem`).

use std::cell::Cell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf};
use nativeview_backend_web::WebBackend;
use nativeview_button::{Button as ButtonTable, Pressable as PressableTable};
use nativeview_haptics::{Haptic, PressHaptic};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, Typography, Visual};
use nativeview_ui::{
    Button, ButtonRole, ButtonSize, ButtonVariant, IconButton, NativeButton, PressAction,
    Pressable, Theme, ThemeProvider,
};
use nativeview_view::{component, view, View};

#[test]
fn pressable_emits_table_handles_press_keys_loading_disabled_and_haptic() {
    let presses = Rc::new(Cell::new(0u32));
    let action_hits = Rc::new(Cell::new(0u32));

    #[component]
    fn App(presses: Rc<Cell<u32>>, action_hits: Rc<Cell<u32>>) -> impl View {
        let disabled = LocalSignal::new(false);
        let loading = LocalSignal::new(false);
        let p = Rc::clone(&presses);
        let a = Rc::clone(&action_hits);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Pressable(
                    test_id: "p-main",
                    role: ButtonRole::Submit,
                    disabled: disabled,
                    loading: loading,
                    haptic: PressHaptic::Selection,
                    accessibility_label: "Submit order",
                    on_press: move |()| p.set(p.get() + 1),
                    action: PressAction::on_invoke(move |()| a.set(a.get() + 1)),
                    nv_style: TypedStyle::new()
                        .bg(ColorRgba::rgb(16, 185, 129))
                        .border(2.0, ColorRgba::rgb(5, 150, 105))
                        .padding_xy(20.0, 12.0)
                        .color(ColorRgba::WHITE)
                        .font_size(17.0),
                ) {
                    Text("Submit")
                }
                Pressable(
                    test_id: "toggle-disabled",
                    on_press: move |()| disabled.set(!disabled.peek()),
                ) {
                    Text("Toggle disabled")
                }
                Pressable(
                    test_id: "toggle-loading",
                    on_press: move |()| loading.set(!loading.peek()),
                ) {
                    Text("Toggle loading")
                }
            }
        }
    }

    let p_in = Rc::clone(&presses);
    let a_in = Rc::clone(&action_hits);
    let mut h = UiHarness::new(move || App::builder().presses(p_in).action_hits(a_in).build());
    let id = h.find("p-main");

    {
        let store = h.surface.store();
        let row = store
            .try_row::<PressableTable>(id)
            .expect("Pressable must emit nv.pressable");
        assert_eq!(row.role(), ButtonRole::Submit);
        assert!(!row.disabled());
        assert!(!row.loading());
        assert!(store.has::<Haptic>(id), "haptic prop must attach nv.haptic");
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            Some(AriaRole::Button)
        );
        assert_eq!(
            store.try_row::<Interaction>(id).and_then(|i| i.tab_index()),
            Some(0)
        );
    }

    // Press and keyboard activation (`Enter` + `Space`) fire both `on_press` and `action`.
    h.press("p-main");
    assert_eq!((presses.get(), action_hits.get()), (1, 1));
    h.keydown("p-main", "Enter", false);
    assert_eq!((presses.get(), action_hits.get()), (2, 2));
    h.keydown("p-main", " ", false);
    assert_eq!((presses.get(), action_hits.get()), (3, 3));

    // Web SSR: `<button data-nv-pressable="" type="submit">` + `@layer nv-base` reset beaten by `@layer nv-s`.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<button"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-pressable=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);
    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-pressable{")
        .expect("pressable reset in @layer nv-base");
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .expect("user styles in @layer nv-s");
    assert!(base_pos < struct_pos);
    let user_css = &ssr.style_css[struct_pos..];
    assert!(user_css.contains("background:#10b981;"), "{user_css}");
    assert!(user_css.contains("border:2px solid #059669;"), "{user_css}");
    assert!(user_css.contains("padding:12px 20px;"), "{user_css}");
    assert!(user_css.contains("color:#ffffff;"), "{user_css}");
    assert!(user_css.contains("font-size:17px;"), "{user_css}");

    // Disabled blocks press/key and sets tab_index = -1.
    h.press("toggle-disabled");
    {
        let store = h.surface.store();
        assert!(store.try_row::<PressableTable>(id).unwrap().disabled());
        assert_eq!(
            store.try_row::<Interaction>(id).and_then(|i| i.tab_index()),
            Some(-1)
        );
    }
    let mut batch = EventBatchBuf::new();
    h.push_press(&mut batch, "p-main");
    h.push_keydown(&mut batch, "p-main", "Enter", false);
    assert!(!h.dispatch_events(batch.as_validated()), "disabled Pressable must not handle press/key");
    assert_eq!((presses.get(), action_hits.get()), (3, 3));

    // Re-enable, then toggle loading: loading also blocks press and emits `aria-busy="true"`.
    h.press("toggle-disabled");
    h.press("toggle-loading");
    {
        let store = h.surface.store();
        assert!(store.try_row::<PressableTable>(id).unwrap().loading());
    }
    let mut batch2 = EventBatchBuf::new();
    h.push_press(&mut batch2, "p-main");
    assert!(!h.dispatch_events(batch2.as_validated()), "loading Pressable must not handle press");
    assert_eq!((presses.get(), action_hits.get()), (3, 3));
    let ssr_loading = web.render_ssr(h.surface.store());
    assert!(
        ssr_loading.html.contains("aria-busy=\"true\""),
        "{}",
        ssr_loading.html
    );
}

#[test]
fn native_button_emits_zero_child_leaf_forwards_nv_style_and_renders_web_and_skia() {
    let clicks = Rc::new(Cell::new(0u32));

    #[component]
    fn NativeApp(clicks: Rc<Cell<u32>>) -> impl View {
        let loading = LocalSignal::new(false);
        let c = Rc::clone(&clicks);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeButton(
                    test_id: "native-save",
                    label: "Save changes",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Lg,
                    role: ButtonRole::Submit,
                    loading: loading,
                    tint: ColorRgba::rgb(37, 99, 235),
                    haptic: PressHaptic::Selection,
                    on_press: move |()| c.set(c.get() + 1),
                    nv_style: TypedStyle::new()
                        .bg(ColorRgba::rgb(124, 58, 237))
                        .radius(14.0)
                        .color(ColorRgba::rgb(255, 255, 255))
                        .font_size(18.0),
                )
                NativeButton(
                    test_id: "native-toggle-loading",
                    label: "Toggle",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| loading.set(!loading.peek()),
                )
            }
        }
    }

    let c_in = Rc::clone(&clicks);
    let mut h = UiHarness::new(move || NativeApp::builder().clicks(c_in).build());
    let save_id = h.find("native-save");

    {
        let store = h.surface.store();
        assert!(
            store.children(save_id).is_empty(),
            "NativeButton must emit a LeafNode with zero shadow children"
        );
        let row = store
            .try_row::<ButtonTable>(save_id)
            .expect("NativeButton must emit nv.button");
        assert_eq!(row.label(), "Save changes");
        assert_eq!(row.variant(), ButtonVariant::Primary);
        assert_eq!(row.size(), ButtonSize::Lg);
        assert_eq!(row.role(), ButtonRole::Submit);
        assert!(!row.disabled());
        assert!(!row.loading());
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));
        assert!(store.has::<Haptic>(save_id));

        // Caller `nv_style` forwarded directly onto the LeafNode.
        let vis = store.try_row::<Visual>(save_id).expect("Visual forwarded");
        assert_eq!(vis.background(), Rgba::rgb(124, 58, 237));
        assert!((vis.border_radius() - 14.0).abs() < 0.01);
        let typo = store
            .try_row::<Typography>(save_id)
            .expect("Typography forwarded");
        assert_eq!(typo.color(), Rgba::WHITE);
        assert!((typo.font_size() - 18.0).abs() < 0.01);
    }

    h.press("native-save");
    h.keydown("native-save", "Enter", false);
    assert_eq!(clicks.get(), 2);

    // Web SSR check.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(
        ssr.html.contains("data-nv-button-variant=\"primary\""),
        "{}",
        ssr.html
    );
    assert!(
        ssr.html.contains("data-nv-button-size=\"lg\""),
        "{}",
        ssr.html
    );
    assert!(ssr.html.contains("--nv-button-tint:#2563eb;"), "{}", ssr.html);
    assert!(ssr.html.contains(">Save changes</button>"), "{}", ssr.html);
    assert!(
        ssr.style_css.contains("background:#7c3aed;"),
        "{}",
        ssr.style_css
    );

    // Skia paint check.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaTableSystem,
        };
        use nativeview_button_skia::ButtonSkiaSystem;

        let mut surf = CpuSkiaSurface::new_with_scale(160, 48, 1.0).expect("cpu surface");
        let target = PluginCanvas::new(surf.canvas(), 160.0, 48.0, Rgba::WHITE);
        assert!(ButtonSkiaSystem.paint(h.surface.store(), save_id, &target));
        let mut buf = PixelBuffer::new(160, 48);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let px = buf.get_rgb(12, 24).expect("pixel");
        assert!(
            px.0 > 100 && px.2 > 200,
            "Skia honors Visual::background purple: {px:?}"
        );
    }

    // Loading disables activation.
    h.press("native-toggle-loading");
    let mut batch = EventBatchBuf::new();
    h.push_press(&mut batch, "native-save");
    assert!(!h.dispatch_events(batch.as_validated()), "loading NativeButton must not handle press");
    assert_eq!(clicks.get(), 2);
}

#[test]
fn button_and_icon_button_wrap_pressable_and_emit_clean_web_ssr() {
    let btn_hits = Rc::new(Cell::new(0u32));
    let icon_hits = Rc::new(Cell::new(0u32));
    let b_in = Rc::clone(&btn_hits);
    let i_in = Rc::clone(&icon_hits);

    let mut h = UiHarness::new(move || {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Button(
                    test_id: "ui-btn",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Md,
                    button_type: "submit",
                    on_press: move |()| b_in.set(b_in.get() + 1),
                ) {
                    "Confirm"
                }
                IconButton(
                    test_id: "ui-icon-btn",
                    accessibility_label: "Close panel",
                    icon: "×",
                    variant: ButtonVariant::Ghost,
                    on_press: move |()| i_in.set(i_in.get() + 1),
                )
            }
        }
    });

    let btn_id = h.find("ui-btn");
    let icon_id = h.find("ui-icon-btn");

    {
        let store = h.surface.store();
        let b_row = store
            .try_row::<PressableTable>(btn_id)
            .expect("Button must wrap Pressable (nv.pressable)");
        assert_eq!(b_row.role(), ButtonRole::Submit);
        assert!(
            store.try_row::<PressableTable>(icon_id).is_some(),
            "IconButton must wrap Pressable (nv.pressable)"
        );
    }

    h.press("ui-btn");
    h.press("ui-icon-btn");
    assert_eq!((btn_hits.get(), icon_hits.get()), (1, 1));

    // Web SSR with both `web-html-web` and `button-web` registered must never duplicate `type="submit"`.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert_eq!(
        ssr.html.matches("type=\"submit\"").count(),
        1,
        "must not duplicate type=submit across PressableWebSystem and HtmlFormControlWebSystem: {}",
        ssr.html
    );
    assert!(ssr.html.contains("data-nv-pressable=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Confirm<"), "{}", ssr.html);
}
