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
use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, Interaction, Typography, Visual};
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
            None,
            "default Pressable must not write redundant explicit tab_index(Some(0))"
        );
        assert!(
            store.try_row::<Interaction>(id).is_some_and(|i| i.focusable()),
            "default Pressable must be focusable"
        );
    }

    // Press and keyboard activation (`Enter` + `Space`) fire both `on_press` and `action`, while
    // key-repeat (`repeat == true`) is ignored so holding Enter/Space never spams `on_press`.
    h.press("p-main");
    assert_eq!((presses.get(), action_hits.get()), (1, 1));
    h.keydown("p-main", "Enter", false);
    assert_eq!((presses.get(), action_hits.get()), (2, 2));
    h.keydown("p-main", " ", false);
    assert_eq!((presses.get(), action_hits.get()), (3, 3));
    let mut rep_batch = EventBatchBuf::new();
    for key in ["Enter", " "] {
        rep_batch.push_key_down(nativeview_abi::KeyEventInput { surface: nativeview_abi::SurfaceId::ROOT, node: id, timestamp: nativeview_abi::TimestampUs(999_999), key, code: "", flags: nativeview_abi::EventFlags::from_modifiers(false, false, false, false, true), key_code: 0 });
    }
    let _ = h.dispatch_events(rep_batch.as_validated());
    assert_eq!((presses.get(), action_hits.get()), (3, 3), "repeat keydown must not fire on_press");

    // Web SSR: `<button data-nv-pressable="" type="submit">` without redundant `tabindex="0"`,
    // plus `@layer nv-base` reset beaten by `@layer nv-s`.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<button"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-pressable=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);
    assert!(!ssr.html.contains("tabindex=\"0\""), "native <button> must not emit redundant tabindex=0: {}", ssr.html);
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

    // Disabled sets Interaction::disabled (native HTML `disabled`) and blocks press/key.
    h.press("toggle-disabled");
    {
        let store = h.surface.store();
        assert!(store.try_row::<PressableTable>(id).unwrap().disabled());
        assert!(store.try_row::<Interaction>(id).unwrap().disabled());
    }
    let mut batch = EventBatchBuf::new();
    h.push_press(&mut batch, "p-main");
    h.push_keydown(&mut batch, "p-main", "Enter", false);
    assert!(!h.dispatch_events(batch.as_validated()), "disabled Pressable must not handle press/key");
    assert_eq!((presses.get(), action_hits.get()), (3, 3));

    // Re-enable, then toggle loading: loading blocks press and emits `aria-busy="true"` +
    // `aria-disabled="true"` WITHOUT native HTML `disabled` (preserving keyboard focus).
    h.press("toggle-disabled");
    h.press("toggle-loading");
    {
        let store = h.surface.store();
        assert!(store.try_row::<PressableTable>(id).unwrap().loading());
        assert!(
            !store.try_row::<Interaction>(id).unwrap().disabled(),
            "loading must keep Interaction::disabled false so focus is preserved"
        );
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
    assert!(
        ssr_loading.html.contains("aria-disabled=\"true\""),
        "{}",
        ssr_loading.html
    );
    let p_main_open = ssr_loading
        .html
        .split_once("<button ")
        .and_then(|(_, rest)| rest.split_once('>'))
        .map(|(attrs, _)| attrs)
        .expect("p-main opening button tag");
    assert!(
        !p_main_open.contains(" disabled"),
        "loading Pressable must not set native HTML disabled: {p_main_open}"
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
                        .width_px(160.0)
                        .height_px(48.0)
                        .bg(ColorRgba::rgb(124, 58, 237))
                        .radius(14.0)
                        .color(ColorRgba::WHITE)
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

    // Full-scene Skia check (compositor paints forwarded `Visual::background` purple +
    // `ButtonSkiaSystem` paints white label ink on top without double-painting the background).
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_abi::SurfaceId;
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_button_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 320.0,
                height: 160.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(320, 160, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(320, 160);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let px = buf.get_rgb(8, 24).expect("pixel");
        assert!(
            px.0 > 100 && px.2 > 200,
            "Skia compositor honors forwarded Visual::background purple: {px:?}"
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

#[test]
fn static_role_ui_button_on_web_attaches_no_extra_keydown_listener() {
    use nativeview_abi::InteractionEvent;
    use nativeview_view::{AnyView, Text};
    let _guard =
        nativeview_style::scoped_runtime_platform_kind(nativeview_style::PlatformKind::Web);
    let h = UiHarness::new(|| {
        Button::builder()
            .test_id("web-static-btn")
            .on_press(|()| {})
            .children(AnyView::new(Text("Save")))
            .build()
    });
    let id = h.find("web-static-btn");
    let listeners = h.surface.store().row::<Interaction>(id).listeners();
    assert!(
        listeners.contains(InteractionEvent::Press),
        "Web Button must still listen to Press"
    );
    assert!(
        !listeners.contains(InteractionEvent::KeyDown),
        "static-role UI Button on Web must not attach an extra reactive KeyDown listener"
    );
}

#[test]
fn card_slots_propagate_to_all_compound_sections() {
    use nativeview_style::tw;
    use nativeview_tables::tables::Layout;
    use nativeview_ui::{
        Card, CardContent, CardDescription, CardFooter, CardHeader, CardSlots, CardTitle,
    };
    use nativeview_view::{AnyView, Text};

    let h = UiHarness::new(|| {
        Card::builder()
            .test_id("card-root")
            .slots(CardSlots {
                header: tw!("p-6"),
                title: tw!("p-5"),
                description: tw!("p-4"),
                content: tw!("p-3"),
                footer: tw!("p-2"),
                ..CardSlots::default()
            })
            .children(AnyView::new((
                CardHeader::builder()
                    .test_id("card-hdr")
                    .children(AnyView::new((
                        CardTitle::builder()
                            .test_id("card-ttl")
                            .children(AnyView::new(Text("Title")))
                            .build(),
                        CardDescription::builder()
                            .test_id("card-desc")
                            .children(AnyView::new(Text("Desc")))
                            .build(),
                    )))
                    .build(),
                CardContent::builder()
                    .test_id("card-cnt")
                    .children(AnyView::new(Text("Body")))
                    .build(),
                CardFooter::builder()
                    .test_id("card-ftr")
                    .children(AnyView::new(Text("Footer")))
                    .build(),
            )))
            .build()
    });

    for (tid, expected_px) in [
        ("card-hdr", 24.0),
        ("card-ttl", 20.0),
        ("card-desc", 16.0),
        ("card-cnt", 12.0),
        ("card-ftr", 8.0),
    ] {
        let id = h.find(tid);
        let pad_top = h.surface.store().row::<Layout>(id).padding_top().value();
        assert_eq!(
            pad_top,
            expected_px,
            "{tid} must receive its CardSlots override"
        );
    }
}

#[test]
fn an_icon_button_reports_whether_it_is_pressed() {
    let mut h = UiHarness::new(|| {
        let liked = LocalSignal::new(false);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                IconButton(
                    test_id: "like",
                    accessibility_label: "Like",
                    icon: "♥",
                    aria_pressed: move || Some(AriaTriState::from(liked.get())),
                    on_press: move |()| liked.set(!liked.peek()),
                )
                IconButton(test_id: "close", accessibility_label: "Close", icon: "×")
            }
        }
    });
    let pressed = |h: &UiHarness, id: &str| {
        h.surface.store().try_row::<Accessibility>(h.find(id)).expect("button semantics").pressed()
    };
    assert_eq!(pressed(&h, "like"), Some(AriaTriState::False));
    h.press("like");
    assert_eq!(pressed(&h, "like"), Some(AriaTriState::True));
    h.press("like");
    assert_eq!(pressed(&h, "like"), Some(AriaTriState::False));
    assert_eq!(pressed(&h, "close"), None, "a plain button is no toggle");
}
