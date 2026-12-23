//! Cross-backend tests for [`NativeSlider`] and [`Slider`] across Headless (`NodeStore`,
//! `SliderEvent::{Change, Commit}`, pointer pan, APG keyboard, RTL mirroring, conditional listener
//! gating, `f32` bound clamping, AccessKit `setnumericvalue`, tooltip, form drafts), Web SSR
//! (`SliderWebSystem` + `@layer nv-base` < `@layer nv-s`), and Skia (`SliderSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_reactive::LocalSignal;
use nativeview_slider::{Slider as SliderTable, SliderEvent, SliderEventBufExt, SliderStyle};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, Interaction, Layout, PointerCaptureMode,
};
use nativeview_text_input::TextInput as TextInputTable;
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, MemoryFormDraftStorage, NativeSlider, Orientation,
    Slider, Theme, ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component, view};

#[test]
fn native_slider_handles_slider_events_pan_keys_setnumericvalue_tooltip_web_and_skia() {
    let change_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let commit_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn SliderApp(
        change_log: Rc<RefCell<Vec<f64>>>,
        commit_log: Rc<RefCell<Vec<f64>>>,
    ) -> impl View {
        let val = LocalSignal::new(20.0f64);
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);
        let cm = Rc::clone(&commit_log);

        let native_sl = NativeSlider::builder()
            .test_id("native-sl")
            .value(val)
            .min(0.0)
            .max(100.0)
            .step(5.0)
            .orientation(Orientation::Horizontal)
            .disabled(disabled)
            .label("Volume")
            .tint(ColorRgba::rgb(0, 180, 0))
            .name("volume")
            .on_change(move |next: f64| {
                ch.borrow_mut().push(next);
                val.set(next);
            })
            .on_commit(move |next: f64| {
                cm.borrow_mut().push(next);
            })
            .nv_style(TypedStyle::new().width_px(180.0).height_px(28.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped_sl = Tooltip::builder()
            .content("Adjust volume")
            .open(true)
            .test_id("nsl-tip")
            .children(AnyView::new(native_sl))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped_sl = native_sl;

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        let custom_sl = Slider::builder()
            .test_id("custom-sl")
            .value(50.0)
            .label("Custom slider")
            .build();

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped_sl, toggle_dis, custom_sl)))
            .build()
    }

    let ch_in = Rc::clone(&change_log);
    let cm_in = Rc::clone(&commit_log);
    let mut h =
        UiHarness::new(move || SliderApp::builder().change_log(ch_in).commit_log(cm_in).build());
    let sl_id = h.find("native-sl");

    {
        let store = h.surface.store();
        assert!(
            store.children(sl_id).is_empty(),
            "NativeSlider must emit a LeafNode with zero shadow children"
        );
        assert!(
            store.try_row::<TextInputTable>(sl_id).is_none(),
            "[INV:slider-no-text-input]: NativeSlider must expose zero TextInput rows"
        );
        let row = store
            .try_row::<SliderTable>(sl_id)
            .expect("NativeSlider must emit nv.slider");
        assert_eq!(row.value(), 20.0);
        assert_eq!(row.min(), 0.0);
        assert_eq!(row.max(), 100.0);
        assert_eq!(row.step(), 5.0);
        assert!(!row.vertical());
        assert_eq!(row.label(), "Volume");
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 180, 0)));
        assert!(row.listeners().contains(SliderEvent::Change));
        assert!(row.listeners().contains(SliderEvent::Commit));
        let a11y = store.try_row::<Accessibility>(sl_id).expect("a11y row");
        assert_eq!(a11y.role(), Some(AriaRole::Slider));
        assert_eq!(a11y.value_min(), Some(0.0));
        assert_eq!(a11y.value_max(), Some(100.0));
        assert_eq!(a11y.value_now(), Some(20.0));
        let inter = store.try_row::<Interaction>(sl_id).expect("interaction");
        assert_eq!(inter.tab_index(), None, "no redundant tab_index(Some(0))");
        assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(sl_id, "ariaDescribedBy"), Some("nsl-tip-bubble"));
    }

    // 1. Native/Web `SliderEvent::Change` + `SliderEvent::Commit`.
    let mut evs = EventBatchBuf::new();
    evs.push_slider_change(SurfaceId::ROOT, sl_id, TimestampUs(10), 33.0);
    evs.push_slider_commit(SurfaceId::ROOT, sl_id, TimestampUs(20), 35.0);
    let _ = h.dispatch_events(evs.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec![35.0]);
    assert_eq!(*commit_log.borrow(), vec![35.0]);
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 35.0);

    // 2. Skia/Headless pointer drag via TARGET_LOCAL_NORM (`pan_modifier` on `LeafNode`).
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: sl_id, timestamp: TimestampUs(30), event: InteractionEvent::PointerDown, x: 90.0, y: 14.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::EMPTY, norm: Some((0.5, 0.5)) });
    drag.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: sl_id, timestamp: TimestampUs(40), event: InteractionEvent::PointerMove, x: 135.0, y: 14.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::EMPTY, norm: Some((0.75, 0.5)) });
    drag.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: sl_id, timestamp: TimestampUs(50), event: InteractionEvent::PointerUp, x: 135.0, y: 14.0, pointer_id: 1, buttons: 0, pointer_type: 0, primary: true, flags: EventFlags::EMPTY, norm: Some((0.75, 0.5)) });
    let _ = h.dispatch_events(drag.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec![35.0, 50.0, 75.0]);
    assert_eq!(*commit_log.borrow(), vec![35.0, 75.0]);

    // 3. APG keyboard navigation (`ArrowRight`, `End`, `Home`).
    h.keydown("native-sl", "ArrowRight", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 80.0);
    h.keydown("native-sl", "End", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 100.0);
    h.keydown("native-sl", "Home", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 0.0);

    // 4. AccessKit `setnumericvalue` custom event.
    let mut a11y_ev = EventBatchBuf::new();
    a11y_ev.push_custom(
        SurfaceId::ROOT, sl_id, TimestampUs(60), "setnumericvalue", &50.0_f64.to_le_bytes(),
    );
    let _ = h.dispatch_events(a11y_ev.as_validated());
    h.render();
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 50.0);

    // 5. Web SSR check: mutually exclusive `.nv-slider-h` and `@layer nv-base` < `@layer nv-s`.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_slider_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<input"), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"range\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"100\" step=\"5\" value=\"50\""), "{}", ssr.html);
    assert!(ssr.html.contains("name=\"volume\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider=\"\""), "{}", ssr.html);
    let input_open = ssr
        .html
        .split_once("<input ")
        .and_then(|(_, rest)| rest.split_once('>'))
        .map(|(attrs, _)| attrs)
        .expect("input opening tag");
    assert!(!input_open.contains("tabindex=\"0\""), "{input_open}");
    assert!(!input_open.contains("style=\""), "{input_open}");
    let base_pos = ssr.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos, "{}", ssr.style_css);
    assert!(ssr.style_css[base_pos..struct_pos].contains("--nv-slider-tint:#00b400;"));
    assert!(ssr.style_css[base_pos..struct_pos].contains(".nv-slider{"));
    assert!(ssr.style_css[base_pos..struct_pos].contains(".nv-slider-h{"));
    assert!(ssr.style_css[struct_pos..].contains("width:180px;height:28px;"));

    // 6. Skia render check.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_slider_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 220.0, height: 80.0, scale_factor: 1.0 },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(220, 80, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene, 1.0, ColorRgba::BLACK, Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(220, 80);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let fill_px = buf.get_rgb(30, 14).expect("active fill pixel");
        let thumb_px = buf.get_rgb(90, 14).expect("thumb pixel");
        assert!(fill_px.1 > 150 && fill_px.0 < 40, "Skia green active fill: {fill_px:?}");
        assert!(
            thumb_px.0 > 240 && thumb_px.1 > 240 && thumb_px.2 > 240,
            "Skia white thumb at 50%: {thumb_px:?}"
        );
    }

    // 7. Disabling drops ALL interactive listeners (`SliderEvent`, `KeyDown`, `PointerDown`) & capture mode.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let inter = store.try_row::<Interaction>(sl_id).unwrap();
        assert!(inter.disabled());
        assert_eq!(inter.capture_mode(), PointerCaptureMode::None);
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!inter.listeners().contains(InteractionEvent::PointerDown));
    }
    let before_count = change_log.borrow().len();
    let mut blocked = EventBatchBuf::new();
    blocked.push_slider_change(SurfaceId::ROOT, sl_id, TimestampUs(70), 90.0);
    let _ = h.dispatch_events(blocked.as_validated());
    h.keydown("native-sl", "ArrowRight", false);
    assert_eq!(change_log.borrow().len(), before_count);
}

#[test]
fn native_slider_rtl_readonly_gating_and_f32_clamping() {
    let mut h = UiHarness::new(|| {
        let rtl_val = LocalSignal::new(25.0f64);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeSlider(
                    test_id: "rtl-sl",
                    value: rtl_val,
                    min: 0.0,
                    max: 100.0,
                    step: 5.0,
                    direction: LayoutDirection::Rtl,
                    on_change: move |v: f64| rtl_val.set(v),
                )
                NativeSlider(
                    test_id: "ro-sl",
                    value: 40.0,
                )
                NativeSlider(
                    test_id: "huge-sl",
                    value: 1e300,
                    min: -1e300,
                    max: 1e300,
                )
            }
        }
    });

    let rtl_id = h.find("rtl-sl");
    let ro_id = h.find("ro-sl");
    let huge_id = h.find("huge-sl");

    {
        let store = h.surface.store();
        // RTL direction forwarded onto Layout so both Web (`dir="rtl"`) and Skia mirror visuals.
        assert_eq!(
            store.try_row::<Layout>(rtl_id).map(|l| l.direction()),
            Some(Direction::Rtl)
        );
        // Read-only slider (no on_change/on_commit/tooltip) attaches zero interaction listeners or capture.
        let ro_inter = store.try_row::<Interaction>(ro_id).expect("ro interaction");
        assert_eq!(ro_inter.capture_mode(), PointerCaptureMode::None);
        assert!(!ro_inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!ro_inter.listeners().contains(InteractionEvent::PointerDown));
        assert!(!ro_inter.listeners().contains(InteractionEvent::Focus));
        assert!(!ro_inter.listeners().contains(InteractionEvent::Blur));
        let ro_row = store.try_row::<SliderTable>(ro_id).expect("ro slider");
        assert!(!ro_row.listeners().contains(SliderEvent::Change));
        assert!(!ro_row.listeners().contains(SliderEvent::Commit));

        // Extreme f64 bounds clamp cleanly to finite f32 (never ±inf).
        let huge_row = store.try_row::<SliderTable>(huge_id).expect("huge slider");
        assert!(huge_row.min().is_finite() && huge_row.max().is_finite() && huge_row.value().is_finite());
        let huge_a11y = store.try_row::<Accessibility>(huge_id).expect("huge a11y");
        assert!(huge_a11y.value_min().unwrap().is_finite());
        assert!(huge_a11y.value_max().unwrap().is_finite());
        assert!(huge_a11y.value_now().unwrap().is_finite());
    }

    // RTL keyboard: ArrowLeft increases, ArrowRight decreases.
    h.keydown("rtl-sl", "ArrowLeft", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(rtl_id).unwrap().value(), 30.0);
    h.keydown("rtl-sl", "ArrowRight", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(rtl_id).unwrap().value(), 25.0);

    // RTL pointer drag: norm_x = 0.25 from left maps to 75% (inverted axis).
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: rtl_id, timestamp: TimestampUs(10), event: InteractionEvent::PointerDown, x: 40.0, y: 14.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::EMPTY, norm: Some((0.25, 0.5)) });
    let _ = h.dispatch_events(drag.as_validated());
    h.render();
    assert_eq!(h.surface.store().try_row::<SliderTable>(rtl_id).unwrap().value(), 75.0);

    // Web SSR emits `dir="rtl"` for RTL NativeSlider.
    let mut web = WebBackend::new();
    nativeview_slider_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("dir=\"rtl\""), "RTL slider must emit dir=\"rtl\": {}", ssr.html);
}

#[test]
fn native_slider_form_draft_restores_and_omits_disabled_value() {
    let restored: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));

    let res_in = Rc::clone(&restored);
    let sub_in = Rc::clone(&submitted);
    let mut h = UiHarness::new(move || {
        let gain = LocalSignal::new(10.0f64);
        let locked = LocalSignal::new(75.0f64);
        let ctrl = LocalSignal::new({
            let mut storage = MemoryFormDraftStorage::new();
            let fields = [("gain".to_owned(), "65".to_owned())].into_iter().collect();
            let bytes = encode_form_draft(&fields).expect("encode draft");
            storage.save_draft("nsl-draft", &bytes).expect("save draft");
            let mut c = FormController::with_persistence("nsl-draft", storage);
            assert!(c.restore_draft());
            c
        });
        let r1 = Rc::clone(&res_in);
        let s1 = Rc::clone(&sub_in);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(
                    test_id: "nsl-form",
                    controller: ctrl,
                    on_submit: move |payload: nativeview_ui::FormSubmitPayload| {
                        *s1.borrow_mut() = Some(payload.values);
                    },
                ) {
                    NativeSlider(
                        test_id: "nsl-gain",
                        name: "gain",
                        value: gain,
                        step: 5.0,
                        on_change: move |v: f64| {
                            r1.borrow_mut().push(v);
                            gain.set(v);
                        },
                    )
                    NativeSlider(
                        test_id: "nsl-locked",
                        name: "locked",
                        value: locked,
                        disabled: true,
                    )
                    nativeview_ui::FormSubmitButton(test_id: "nsl-submit") {
                        "Save"
                    }
                }
            }
        }
    });

    h.render();
    assert_eq!(*restored.borrow(), vec![65.0]);

    h.press("nsl-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("gain").map(String::as_str), Some("65"));
    assert_eq!(
        vals.get("locked").map(String::as_str).unwrap_or(""),
        "",
        "disabled NativeSlider must omit submitted value: {vals:?}"
    );
}

#[test]
fn fluid_slider_roundtrips_style_ticks_neutral_stretch_and_flanking_nudge() {
    let change_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let stretch_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));

    let ch_in = Rc::clone(&change_log);
    let st_in = Rc::clone(&stretch_log);
    let mut h = UiHarness::new(move || {
        let val = LocalSignal::new(50.0f64);
        let ch = Rc::clone(&ch_in);
        let st = Rc::clone(&st_in);
        let ch2 = Rc::clone(&ch_in);
        let st2 = Rc::clone(&st_in);

        let native_fluid = NativeSlider::builder()
            .test_id("fluid-native")
            .value(val)
            .min(0.0)
            .max(100.0)
            .style(SliderStyle::Fluid)
            .neutral_value(50.0)
            .tick_count(5)
            .snap_to_ticks(true)
            .on_change(move |v: f64| {
                ch.borrow_mut().push(v);
                val.set(v);
            })
            .on_stretch(move |s: f64| {
                st.borrow_mut().push(s);
            })
            .build();

        let composed_fluid = Slider::builder()
            .test_id("fluid-composed")
            .value(val)
            .min(0.0)
            .max(100.0)
            .style(SliderStyle::Fluid)
            .neutral_value(50.0)
            .leading(AnyView::new(nativeview_view::Text("min").test_id("lead-icon")))
            .trailing(AnyView::new(nativeview_view::Text("max").test_id("trail-icon")))
            .on_change(move |v: f64| {
                ch2.borrow_mut().push(v);
                val.set(v);
            })
            .on_stretch(move |s: f64| {
                st2.borrow_mut().push(s);
            })
            .build();

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((native_fluid, composed_fluid)))
            .build()
    });

    let id = h.find("fluid-native");
    {
        let store = h.surface.store();
        let row = store.try_row::<SliderTable>(id).expect("fluid slider row");
        assert_eq!(row.style(), SliderStyle::Fluid);
        assert_eq!(row.neutral_value(), Some(50.0));
        assert_eq!(row.tick_count(), 5);
        assert!(row.snap_to_ticks());
        assert!(row.listeners().contains(SliderEvent::Stretch));
    }

    // Tick snapping: 38.0 on 5 ticks (0, 25, 50, 75, 100) snaps to 50.0; 72.0 snaps to 75.0.
    let mut batch = EventBatchBuf::new();
    batch.push_slider_change(SurfaceId::ROOT, id, TimestampUs(10), 72.0);
    batch.push_slider_stretch(SurfaceId::ROOT, id, TimestampUs(20), -6.5);
    batch.push_slider_stretch(SurfaceId::ROOT, id, TimestampUs(30), 0.0);
    h.surface.dispatch_events(batch.as_validated());
    h.render();

    assert_eq!(*change_log.borrow(), vec![75.0]);
    assert_eq!(*stretch_log.borrow(), vec![-6.5, 0.0]);

    // Composed flanking icons exist alongside the slider.
    let _lead = h.find("lead-icon");
    let _trail = h.find("trail-icon");
}

#[test]
fn slider_snap_to_ticks_keyboard_stepping_and_disabled_stretch_settle() {
    let stretch_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let st_in = Rc::clone(&stretch_log);

    let mut h = UiHarness::new(move || {
        let native_val = LocalSignal::new(50.0f64);
        let drawn_val = LocalSignal::new(50.0f64);
        let disabled = LocalSignal::new(false);
        let pres = LocalSignal::new(nativeview_ui::PresentationPolicy::native());
        let st = Rc::clone(&st_in);

        let native_sl = NativeSlider::builder()
            .test_id("tick-native")
            .value(native_val)
            .min(0.0)
            .max(100.0)
            .step(1.0)
            .tick_count(5)
            .snap_to_ticks(true)
            .style(SliderStyle::Fluid)
            .disabled(disabled)
            .on_change(move |v: f64| native_val.set(v))
            .on_stretch(move |s: f64| st.borrow_mut().push(s))
            .build();

        let drawn_sl = Slider::builder()
            .test_id("tick-drawn")
            .value(drawn_val)
            .min(0.0)
            .max(100.0)
            .step(1.0)
            .tick_count(5)
            .snap_to_ticks(true)
            .style(SliderStyle::Fluid)
            .presentation(pres)
            .leading(AnyView::new(nativeview_view::Text("L").test_id("flank-lead")))
            .trailing(AnyView::new(nativeview_view::Text("R").test_id("flank-trail")))
            .on_change(move |v: f64| drawn_val.set(v))
            .build();

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-tick-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));
        let toggle_pres = nativeview_view::Node::new()
            .test_id("toggle-pres")
            .on_press(move |_| {
                pres.set(if pres.peek() == nativeview_ui::PresentationPolicy::native() {
                    nativeview_ui::PresentationPolicy::custom()
                } else {
                    nativeview_ui::PresentationPolicy::native()
                });
            });

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((native_sl, drawn_sl, toggle_dis, toggle_pres)))
            .build()
    });

    // 1. Keyboard arrows advance by discrete tick indices (0, 25, 50, 75, 100) even when step=1.
    let native_id = h.find("tick-native");
    h.keydown("tick-native", "ArrowRight", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(native_id).unwrap().value(), 75.0);
    h.keydown("tick-native", "ArrowLeft", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(native_id).unwrap().value(), 50.0);
    h.keydown("tick-native", "ArrowLeft", false);
    assert_eq!(h.surface.store().try_row::<SliderTable>(native_id).unwrap().value(), 25.0);

    // AccessKit `setnumericvalue` also snaps to ticks.
    let mut a11y_ev = EventBatchBuf::new();
    a11y_ev.push_custom(
        SurfaceId::ROOT,
        native_id,
        TimestampUs(10),
        "setnumericvalue",
        &72.0_f64.to_le_bytes(),
    );
    let _ = h.dispatch_events(a11y_ev.as_validated());
    h.render();
    assert_eq!(h.surface.store().try_row::<SliderTable>(native_id).unwrap().value(), 75.0);

    // 2. Stretch(0.0) settle is emitted when disabled flips true AND when Stretch(0.0) arrives while disabled.
    let mut st_batch = EventBatchBuf::new();
    st_batch.push_slider_stretch(SurfaceId::ROOT, native_id, TimestampUs(20), 9.5);
    let _ = h.dispatch_events(st_batch.as_validated());
    h.render();
    assert_eq!(*stretch_log.borrow(), vec![9.5]);

    // Disabling while stretched automatically settles stretch to 0.0.
    h.press("toggle-tick-dis");
    assert_eq!(*stretch_log.borrow(), vec![9.5, 0.0]);

    // While disabled, non-zero Stretch is ignored, but Stretch(0.0) settle is still delivered.
    let mut dis_batch = EventBatchBuf::new();
    dis_batch.push_slider_stretch(SurfaceId::ROOT, native_id, TimestampUs(30), -8.0);
    dis_batch.push_slider_stretch(SurfaceId::ROOT, native_id, TimestampUs(40), 0.0);
    let _ = h.dispatch_events(dis_batch.as_validated());
    h.render();
    assert_eq!(*stretch_log.borrow(), vec![9.5, 0.0, 0.0]);

    // 3. Switching presentation from Native -> Drawn preserves flanking slots and drawn tick stepping.
    let _ = h.find("flank-lead");
    let _ = h.find("flank-trail");
    h.press("toggle-pres");
    let _ = h.find("flank-lead");
    let _ = h.find("flank-trail");
    h.keydown("tick-drawn-track", "ArrowRight", false);
    let track_id = h.find("tick-drawn-track");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(track_id).unwrap().value_now(),
        Some(75.0)
    );
}
