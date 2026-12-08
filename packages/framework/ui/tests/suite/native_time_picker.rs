//! Cross-backend tests for [`NativeTimePicker`] across Headless (`NodeStore`,
//! `TimePickerEvent::Change`, min/max clamping, keyboard stepping/clear, conditional listener
//! gating, zero forced `Visual`/`min_*` rows, tooltip `aria-describedby`), Web SSR
//! (`TimePickerWebSystem`), and Skia (`TimePickerSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_i18n::CalendarTime;
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, Layout, Visual};
use nativeview_time_picker::{
    TIME_NONE, TimePicker as TimePickerTable, TimePickerEvent, TimePickerEventBufExt, pack_time,
};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, MemoryFormDraftStorage, NativeTimePicker, Theme,
    ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component};

#[test]
fn native_time_picker_handles_events_keys_clamping_disabled_tooltip_web_and_skia() {
    let change_log: Rc<RefCell<Vec<Option<CalendarTime>>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn TimeApp(change_log: Rc<RefCell<Vec<Option<CalendarTime>>>>) -> impl View {
        let val = LocalSignal::new(Some(CalendarTime::new(14, 30, 0).unwrap()));
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);

        let picker = NativeTimePicker::builder()
            .id("alarm-time")
            .name("alarm_time")
            .test_id("native-tp")
            .value(move || val.get())
            .min_time(CalendarTime::new(9, 0, 0).unwrap())
            .max_time(CalendarTime::new(17, 0, 0).unwrap())
            .step_seconds(60)
            .use_24h(true)
            .placeholder("HH:MM")
            .disabled(disabled)
            .tint(ColorRgba::rgb(0, 180, 0))
            .accessibility_label("Alarm time")
            .on_change(move |next: Option<CalendarTime>| {
                ch.borrow_mut().push(next);
                val.set(next);
            })
            .nv_style(TypedStyle::new().width_px(164.0).height_px(36.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped = Tooltip::builder()
            .content("Choose alarm time")
            .open(true)
            .test_id("ntp-tip")
            .children(AnyView::new(picker))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped = picker;

        let bare = NativeTimePicker::builder()
            .test_id("bare-tp")
            .placeholder("Select time")
            .build();

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped, bare, toggle_dis)))
            .build()
    }

    let ch_in = Rc::clone(&change_log);
    let mut h = UiHarness::new(move || TimeApp::builder().change_log(ch_in).build());
    let tp_id = h.find("native-tp");
    let bare_id = h.find("bare-tp");

    {
        let store = h.surface.store();
        assert!(store.children(tp_id).is_empty(), "zero shadow children");
        let row = store
            .try_row::<TimePickerTable>(tp_id)
            .expect("nv.time_picker row");
        assert_eq!(row.value(), pack_time(14, 30, 0).unwrap());
        assert_eq!(row.min(), pack_time(9, 0, 0).unwrap());
        assert_eq!(row.max(), pack_time(17, 0, 0).unwrap());
        assert_eq!(row.step_seconds(), 60);
        assert!(row.use_24h());
        assert_eq!(row.placeholder(), "HH:MM");
        assert_eq!(row.label(), "Alarm time");
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 180, 0)));
        assert!(row.listeners().contains(TimePickerEvent::Change));

        let a11y = store.try_row::<Accessibility>(tp_id).expect("a11y");
        assert_eq!(a11y.label(), "Alarm time");
        let dbg = store.try_row::<DebugId>(tp_id).expect("debug id");
        assert_eq!(dbg.id(), "alarm-time");
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(tp_id, "ariaDescribedBy"), Some("ntp-tip-bubble"));

        // Bare control imposes zero Visual rows and zero unconditional min_* floors.
        assert!(
            store.try_row::<Visual>(bare_id).is_none(),
            "bare NativeTimePicker must not force a Visual row"
        );
        if let Some(l) = store.try_row::<Layout>(bare_id) {
            assert!(
                !l.min_width().is_points() && !l.min_height().is_points(),
                "must not force unconditional min_* floors"
            );
        }
        let bare_row = store.try_row::<TimePickerTable>(bare_id).expect("bare tp");
        assert_eq!(bare_row.value(), TIME_NONE);
        assert!(!bare_row.listeners().contains(TimePickerEvent::Change));
    }

    // PointerDown does NOT silently increment time (matches NativeDatePicker; OS hosts open picker).
    {
        let inter = h.surface.store().try_row::<Interaction>(tp_id).expect("inter");
        assert!(
            !inter.listeners().contains(InteractionEvent::PointerDown),
            "NativeTimePicker must not attach a PointerDown +1 step listener"
        );
    }

    // Keyboard stepping: ArrowUp (+1 min -> 14:31), ArrowDown (-1 min -> 14:30), End -> 17:00, Home -> 09:00.
    h.keydown("native-tp", "ArrowUp", false);
    h.keydown("native-tp", "ArrowDown", false);
    h.keydown("native-tp", "End", false);
    h.keydown("native-tp", "Home", false);
    assert_eq!(
        *change_log.borrow(),
        vec![
            Some(CalendarTime::new(14, 31, 0).unwrap()),
            Some(CalendarTime::new(14, 30, 0).unwrap()),
            Some(CalendarTime::new(17, 0, 0).unwrap()),
            Some(CalendarTime::new(9, 0, 0).unwrap()),
        ]
    );

    // TimePickerEvent::Change clamps out-of-range times into [min, max].
    let mut evs = EventBatchBuf::new();
    evs.push_time_picker_change(SurfaceId::ROOT, tp_id, TimestampUs(10), pack_time(22, 0, 0).unwrap());
    evs.push_time_picker_change(SurfaceId::ROOT, tp_id, TimestampUs(11), pack_time(6, 0, 0).unwrap());
    let _ = h.dispatch_events(evs.as_validated());
    h.render();
    assert_eq!(
        *change_log.borrow(),
        vec![
            Some(CalendarTime::new(14, 31, 0).unwrap()),
            Some(CalendarTime::new(14, 30, 0).unwrap()),
            Some(CalendarTime::new(17, 0, 0).unwrap()),
            Some(CalendarTime::new(9, 0, 0).unwrap()),
            Some(CalendarTime::new(17, 0, 0).unwrap()),
            Some(CalendarTime::new(9, 0, 0).unwrap()),
        ]
    );

    // Web SSR verification.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_time_picker_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("type=\"time\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-time-picker=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("id=\"alarm-time\""), "{}", ssr.html);
    #[cfg(feature = "web-html")]
    assert!(ssr.html.contains("name=\"alarm_time\""), "{}", ssr.html);
    assert!(
        ssr.html
            .contains("value=\"09:00\" min=\"09:00\" max=\"17:00\" step=\"60\""),
        "{}",
        ssr.html
    );

    // Skia paint verification.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_time_picker_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 200.0, height: 60.0, scale_factor: 1.0 },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(200, 60, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(200, 60);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert!(buf.get_rgb(80, 18).unwrap().0 > 200);
    }

    // Backspace clears to None.
    h.keydown("native-tp", "Backspace", false);
    assert_eq!(change_log.borrow().last().copied(), Some(None));
    assert_eq!(
        h.surface.store().try_row::<TimePickerTable>(tp_id).unwrap().value(),
        TIME_NONE
    );

    // Toggling disabled detaches listeners.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let row = store.try_row::<TimePickerTable>(tp_id).unwrap();
        assert!(row.disabled());
        assert!(!row.listeners().contains(TimePickerEvent::Change));
        let inter = store.try_row::<Interaction>(tp_id).unwrap();
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
    }
}

#[test]
fn native_time_picker_restores_form_draft() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [("standup".to_owned(), "09:30".to_owned())].into_iter().collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("tp-form", &encoded).expect("save draft");
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));
    let sub = Rc::clone(&submitted);

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("tp-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let time = LocalSignal::new(None::<CalendarTime>);
        let s1 = Rc::clone(&sub);
        let tp = NativeTimePicker::builder()
            .test_id("form-tp")
            .name("standup")
            .value(move || time.get())
            .on_change(move |next: Option<CalendarTime>| time.set(next))
            .build();
        let submit = nativeview_ui::FormSubmitButton::builder()
            .test_id("tp-submit")
            .children(AnyView::new(nativeview_view::Text("Submit")))
            .build();
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Form::builder()
                    .controller(ctrl)
                    .on_submit(move |payload: nativeview_ui::FormSubmitPayload| {
                        *s1.borrow_mut() = Some(payload.values);
                    })
                    .children(AnyView::new((tp, submit)))
                    .build(),
            ))
            .build()
    });
    h.render();
    h.press("tp-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("standup").map(String::as_str), Some("09:30"));
}
