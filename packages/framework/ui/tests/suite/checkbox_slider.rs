//! Cross-backend tests for [`NativeCheckbox`], [`Checkbox`], [`NativeSlider`], and [`Slider`]
//! across Headless (`NodeStore` / tri-state / `SliderEvent` / pointer pan / APG keyboard /
//! AccessKit `setnumericvalue` / haptics / tooltip / form drafts), Web SSR
//! (`CheckboxWebSystem` & `SliderWebSystem` + `@layer nv-base` < `@layer nv-s`), and Skia
//! (`CheckboxSkiaSystem` & `SliderSkiaSystem`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_checkbox::{Checkbox as CheckboxTable, CheckboxState};
use nativeview_haptics::Haptic;
use nativeview_reactive::LocalSignal;
use nativeview_slider::{Slider as SliderTable, SliderEvent, SliderEventBufExt};
use nativeview_store::{Length, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, Interaction, Layout, PointerCaptureMode,
};
use nativeview_text_input::TextInput as TextInputTable;
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Checkbox, Form, FormController, FormDraftStorage, MemoryFormDraftStorage, NativeCheckbox,
    NativeSlider, Orientation, Slider, Theme, ThemeProvider, ToggleAction, encode_form_draft,
};
use nativeview_view::{AnyView, View, component, view};

#[test]
fn native_checkbox_emits_zero_child_leaf_handles_tri_state_keys_haptics_tooltip_web_and_skia() {
    let changes = Rc::new(Cell::new(0u32));
    let action_hits = Rc::new(Cell::new(0u32));

    #[component]
    fn CheckboxApp(changes: Rc<Cell<u32>>, action_hits: Rc<Cell<u32>>) -> impl View {
        let state = LocalSignal::new(CheckboxState::Indeterminate);
        let disabled = LocalSignal::new(false);
        let c = Rc::clone(&changes);
        let a = Rc::clone(&action_hits);

        let native_cb = NativeCheckbox::builder()
            .test_id("native-cb")
            .checked(state)
            .disabled(disabled)
            .label("Select all")
            .tint(ColorRgba::rgb(37, 99, 235))
            .name("select_all")
            .on_change(move |next: bool| {
                c.set(c.get() + 1);
                state.set(CheckboxState::from(next));
            })
            .action(ToggleAction::on_invoke(move |_next: bool| {
                a.set(a.get() + 1);
            }))
            .nv_style(TypedStyle::new().width_px(24.0).height_px(24.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped_cb = Tooltip::builder()
            .content("Toggle all rows")
            .open(true)
            .test_id("ncb-tip")
            .children(AnyView::new(native_cb))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped_cb = native_cb;

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        let custom_cb = Checkbox::builder()
            .test_id("custom-cb")
            .checked(CheckboxState::Checked)
            .label("Custom checkbox")
            .build();

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped_cb, toggle_dis, custom_cb)))
            .build()
    }

    let c_in = Rc::clone(&changes);
    let a_in = Rc::clone(&action_hits);
    let mut h =
        UiHarness::new(move || CheckboxApp::builder().changes(c_in).action_hits(a_in).build());
    let cb_id = h.find("native-cb");
    let custom_id = h.find("custom-cb");

    {
        let store = h.surface.store();
        assert!(
            store.children(cb_id).is_empty(),
            "NativeCheckbox must emit a LeafNode with zero shadow children"
        );
        assert!(
            !store.children(custom_id).is_empty(),
            "Checkbox must keep its custom box/label children"
        );
        let row = store
            .try_row::<CheckboxTable>(cb_id)
            .expect("NativeCheckbox must emit nv.checkbox");
        assert_eq!(row.state(), CheckboxState::Indeterminate);
        assert!(!row.disabled());
        assert_eq!(row.label(), "Select all");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));
        assert!(store.has::<Haptic>(cb_id), "interactive NativeCheckbox attaches haptics");
        let a11y = store.try_row::<Accessibility>(cb_id).expect("a11y row");
        assert_eq!(a11y.role(), Some(AriaRole::Checkbox));
        assert_eq!(a11y.checked(), Some(AriaTriState::Mixed));
        assert_eq!(
            store.try_row::<Interaction>(cb_id).and_then(|i| i.tab_index()),
            None,
            "default NativeCheckbox must not emit redundant explicit tab_index(Some(0))"
        );
        let layout = store.try_row::<Layout>(cb_id).expect("nv_style forwarded");
        assert_eq!(layout.width(), Length::points(24.0));
        assert_eq!(layout.height(), Length::points(24.0));
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(cb_id, "ariaDescribedBy"), Some("ncb-tip-bubble"));
    }

    // Press advances Indeterminate -> Checked; Space advances Checked -> Unchecked; Enter -> Checked.
    h.press("native-cb");
    assert_eq!((changes.get(), action_hits.get()), (1, 1));
    assert_eq!(
        h.surface.store().try_row::<CheckboxTable>(cb_id).unwrap().state(),
        CheckboxState::Checked
    );

    h.keydown("native-cb", " ", false);
    assert_eq!((changes.get(), action_hits.get()), (2, 2));
    assert_eq!(
        h.surface.store().try_row::<CheckboxTable>(cb_id).unwrap().state(),
        CheckboxState::Unchecked
    );

    h.keydown("native-cb", "Enter", false);
    assert_eq!((changes.get(), action_hits.get()), (3, 3));
    assert_eq!(
        h.surface.store().try_row::<CheckboxTable>(cb_id).unwrap().state(),
        CheckboxState::Checked
    );

    // Repeat AND Shift-modified Space/Enter must NOT toggle NativeCheckbox.
    let mut ignored = EventBatchBuf::new();
    for (key, flags) in [
        (" ", EventFlags::from_modifiers(false, false, false, false, true)),
        ("Enter", EventFlags::from_modifiers(false, false, false, false, true)),
        (" ", EventFlags::from_modifiers(true, false, false, false, false)),
        ("Enter", EventFlags::from_modifiers(true, false, false, false, false)),
    ] {
        ignored.push_key_down(SurfaceId::ROOT, cb_id, TimestampUs(999), key, "", flags, 0);
    }
    let _ = h.dispatch_events(ignored.as_validated());
    assert_eq!((changes.get(), action_hits.get()), (3, 3));

    // Web SSR check.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_checkbox_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<input"), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"checkbox\""), "{}", ssr.html);
    assert!(ssr.html.contains(" checked"), "{}", ssr.html);
    assert!(ssr.html.contains("name=\"select_all\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-checkbox-state=\"checked\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom checkbox<"), "{}", ssr.html);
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
    assert!(ssr.style_css[base_pos..struct_pos].contains("--nv-checkbox-tint:#2563eb;"));
    assert!(ssr.style_css[base_pos..struct_pos].contains(".nv-checkbox{"));
    assert!(ssr.style_css[struct_pos..].contains("width:24px;height:24px;"));

    // Skia render check.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_checkbox_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 120.0,
                height: 80.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(120, 80, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(120, 80);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let px = buf.get_rgb(5, 5).expect("blue checkbox pixel");
        assert!(px.2 > 180 && px.0 < 80, "Skia must paint blue checked box: {px:?}");
    }

    // Disabling drops Press/KeyDown listeners and blocks input.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        assert!(store.try_row::<CheckboxTable>(cb_id).unwrap().disabled());
        let inter = store.try_row::<Interaction>(cb_id).unwrap();
        assert!(inter.disabled());
        assert!(!inter.listeners().contains(InteractionEvent::Press));
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
    }
    let mut dis_batch = EventBatchBuf::new();
    h.push_press(&mut dis_batch, "native-cb");
    assert!(!h.dispatch_events(dis_batch.as_validated()));
    assert_eq!((changes.get(), action_hits.get()), (3, 3));
}

#[test]
fn native_checkbox_form_draft_restores_both_callbacks_and_omits_disabled_value() {
    let restored_log: Rc<RefCell<Vec<(&'static str, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));

    let log_in = Rc::clone(&restored_log);
    let sub_in = Rc::clone(&submitted);
    let mut h = UiHarness::new(move || {
        let agree = LocalSignal::new(CheckboxState::Unchecked);
        let locked = LocalSignal::new(CheckboxState::Checked);
        let ctrl = LocalSignal::new({
            let mut storage = MemoryFormDraftStorage::new();
            let fields = [("agree".to_owned(), "yes".to_owned())].into_iter().collect();
            let bytes = encode_form_draft(&fields).expect("encode draft");
            storage.save_draft("ncb-draft", &bytes).expect("save draft");
            let mut c = FormController::with_persistence("ncb-draft", storage);
            assert!(c.restore_draft());
            c
        });
        let l1 = Rc::clone(&log_in);
        let l2 = Rc::clone(&log_in);
        let s1 = Rc::clone(&sub_in);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(
                    test_id: "ncb-form",
                    controller: ctrl,
                    on_submit: move |payload: nativeview_ui::FormSubmitPayload| {
                        *s1.borrow_mut() = Some(payload.values);
                    },
                ) {
                    NativeCheckbox(
                        test_id: "ncb-agree",
                        name: "agree",
                        value: "yes",
                        checked: agree,
                        on_change: move |v: bool| {
                            l1.borrow_mut().push(("on_change", v));
                            agree.set(CheckboxState::from(v));
                        },
                        action: ToggleAction::on_invoke(move |v: bool| {
                            l2.borrow_mut().push(("action", v));
                        }),
                    )
                    NativeCheckbox(
                        test_id: "ncb-locked",
                        name: "locked",
                        checked: locked,
                        disabled: true,
                    )
                    nativeview_ui::FormSubmitButton(test_id: "ncb-submit") {
                        "Save"
                    }
                }
            }
        }
    });

    h.render();
    assert_eq!(
        *restored_log.borrow(),
        vec![("on_change", true), ("action", true)],
        "draft restore must invoke both on_change and action_invoke"
    );

    h.press("ncb-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("agree").map(String::as_str), Some("yes"));
    assert_eq!(
        vals.get("locked").map(String::as_str).unwrap_or(""),
        "",
        "disabled NativeCheckbox must omit value: {vals:?}"
    );
}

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
    evs.push_slider_change(SurfaceId::ROOT, sl_id, TimestampUs(10), 33.0); // snaps to 35
    evs.push_slider_commit(SurfaceId::ROOT, sl_id, TimestampUs(20), 35.0);
    let _ = h.dispatch_events(evs.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec![35.0]);
    assert_eq!(*commit_log.borrow(), vec![35.0]);
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 35.0);

    // 2. Skia/Headless pointer drag via TARGET_LOCAL_NORM (`PanNodeExt` on `LeafNode`).
    let mut drag = EventBatchBuf::new();
    drag.push_pointer_ex_norm(
        SurfaceId::ROOT,
        sl_id,
        TimestampUs(30),
        InteractionEvent::PointerDown,
        90.0,
        14.0,
        1,
        1,
        0,
        true,
        EventFlags::EMPTY,
        Some((0.5, 0.5)),
    );
    drag.push_pointer_ex_norm(
        SurfaceId::ROOT,
        sl_id,
        TimestampUs(40),
        InteractionEvent::PointerMove,
        135.0,
        14.0,
        1,
        1,
        0,
        true,
        EventFlags::EMPTY,
        Some((0.75, 0.5)),
    );
    drag.push_pointer_ex_norm(
        SurfaceId::ROOT,
        sl_id,
        TimestampUs(50),
        InteractionEvent::PointerUp,
        135.0,
        14.0,
        1,
        0,
        0,
        true,
        EventFlags::EMPTY,
        Some((0.75, 0.5)),
    );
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
        SurfaceId::ROOT,
        sl_id,
        TimestampUs(60),
        "setnumericvalue",
        &50.0_f64.to_le_bytes(),
    );
    let _ = h.dispatch_events(a11y_ev.as_validated());
    h.render();
    assert_eq!(h.surface.store().try_row::<SliderTable>(sl_id).unwrap().value(), 50.0);

    // 5. Web SSR check.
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
            Viewport {
                width: 220.0,
                height: 80.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(220, 80, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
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

    // 7. Disabling drops SliderEvent listeners and blocks further updates.
    h.press("toggle-dis");
    let before_count = change_log.borrow().len();
    let mut blocked = EventBatchBuf::new();
    blocked.push_slider_change(SurfaceId::ROOT, sl_id, TimestampUs(70), 90.0);
    let _ = h.dispatch_events(blocked.as_validated());
    h.keydown("native-sl", "ArrowRight", false);
    assert_eq!(change_log.borrow().len(), before_count);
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
