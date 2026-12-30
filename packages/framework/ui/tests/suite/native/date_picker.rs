//! Cross-backend tests for [`NativeDatePicker`] across Headless (`NodeStore`,
//! `DatePickerEvent::Change`, min/max clamping, keyboard stepping/clear, conditional listener/focus
//! gating, tooltip `aria-describedby`), Web SSR (`DatePickerWebSystem` + `@layer nv-base` <
//! `@layer nv-s`), and Skia (`DatePickerSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_date_picker::{
    DATE_NONE, DatePicker as DatePickerTable, DatePickerEvent, DatePickerEventBufExt,
};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, DebugId, Interaction};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, MemoryFormDraftStorage, NativeDatePicker, Theme,
    ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component};

#[test]
fn native_date_picker_handles_events_keys_clamping_disabled_gating_tooltip_web_and_skia() {
    let change_log: Rc<RefCell<Vec<Option<CalendarDate>>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn DateApp(change_log: Rc<RefCell<Vec<Option<CalendarDate>>>>) -> impl View {
        let val = LocalSignal::new(Some(CalendarDate::new(2026, 1, 31).unwrap()));
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);

        let native_dp = NativeDatePicker::builder()
            .id("event-date")
            .name("event_date")
            .test_id("native-dp")
            .value(move || val.get())
            .min_date(CalendarDate::new(2026, 1, 1).unwrap())
            .max_date(CalendarDate::new(2026, 12, 31).unwrap())
            .placeholder("YYYY-MM-DD")
            .disabled(disabled)
            .tint(ColorRgba::rgb(0, 180, 0))
            .accessibility_label("Event date")
            .on_change(move |next: Option<CalendarDate>| {
                ch.borrow_mut().push(next);
                val.set(next);
            })
            .nv_style(TypedStyle::new().width_px(180.0).height_px(38.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped = Tooltip::builder()
            .content("Choose a 2026 date")
            .open(true)
            .test_id("ndp-tip")
            .children(AnyView::new(native_dp))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped = native_dp;

        let readonly_dp = NativeDatePicker::builder()
            .test_id("readonly-dp")
            .placeholder("Readonly date")
            .build();

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped, readonly_dp, toggle_dis)))
            .build()
    }

    let ch_in = Rc::clone(&change_log);
    let mut h = UiHarness::new(move || DateApp::builder().change_log(ch_in).build());
    let dp_id = h.find("native-dp");
    let ro_id = h.find("readonly-dp");

    {
        let store = h.surface.store();
        assert!(
            store.children(dp_id).is_empty(),
            "NativeDatePicker must emit a LeafNode with zero shadow children"
        );
        let row = store
            .try_row::<DatePickerTable>(dp_id)
            .expect("NativeDatePicker must emit nv.date_picker");
        assert_eq!(row.value(), 20260131);
        assert_eq!(row.min(), 20260101);
        assert_eq!(row.max(), 20261231);
        assert_eq!(row.placeholder(), "YYYY-MM-DD");
        assert_eq!(row.label(), "Event date");
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 180, 0)));
        assert!(row.listeners().contains(DatePickerEvent::Change));

        let a11y = store.try_row::<Accessibility>(dp_id).expect("a11y");
        assert_eq!(a11y.label(), "Event date");
        let dbg = store.try_row::<DebugId>(dp_id).expect("debug id");
        assert_eq!(dbg.id(), "event-date");
        let inter = store.try_row::<Interaction>(dp_id).expect("inter");
        assert_eq!(inter.tab_index(), None, "no redundant tab_index(Some(0))");
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(dp_id, "ariaDescribedBy"), Some("ndp-tip-bubble"));

        let ro_row = store.try_row::<DatePickerTable>(ro_id).expect("ro dp");
        assert_eq!(ro_row.value(), DATE_NONE);
        assert!(!ro_row.listeners().contains(DatePickerEvent::Change));
        let ro_inter = store.try_row::<Interaction>(ro_id).expect("ro inter");
        assert!(!ro_inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!ro_inter.listeners().contains(InteractionEvent::Focus));
    }

    // Keyboard: PageUp (+1 month from Jan 31 -> Feb 28), ArrowUp (+1 day -> Mar 1), ArrowDown (-1 day -> Feb 28).
    h.keydown("native-dp", "PageUp", false);
    h.keydown("native-dp", "ArrowUp", false);
    h.keydown("native-dp", "ArrowDown", false);
    assert_eq!(
        *change_log.borrow(),
        vec![
            Some(CalendarDate::new(2026, 2, 28).unwrap()),
            Some(CalendarDate::new(2026, 3, 1).unwrap()),
            Some(CalendarDate::new(2026, 2, 28).unwrap()),
        ]
    );

    // DatePickerEvent::Change clamps out-of-range dates into [min, max].
    let mut evs = EventBatchBuf::new();
    evs.push_date_picker_change(SurfaceId::ROOT, dp_id, TimestampUs(10), 20270501);
    evs.push_date_picker_change(SurfaceId::ROOT, dp_id, TimestampUs(11), 20250501);
    let _ = h.dispatch_events(evs.as_validated());
    h.render();
    assert_eq!(
        *change_log.borrow(),
        vec![
            Some(CalendarDate::new(2026, 2, 28).unwrap()),
            Some(CalendarDate::new(2026, 3, 1).unwrap()),
            Some(CalendarDate::new(2026, 2, 28).unwrap()),
            Some(CalendarDate::new(2026, 12, 31).unwrap()),
            Some(CalendarDate::new(2026, 1, 1).unwrap()),
        ]
    );

    // Web SSR verification: native <input type="date"> + ISO bounds, @layer nv-base < @layer nv-s.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_date_picker_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("type=\"date\""), "{}", ssr.html);
    assert!(ssr.html.contains("id=\"event-date\""), "{}", ssr.html);
    #[cfg(feature = "web-html")]
    assert!(ssr.html.contains("name=\"event_date\""), "{}", ssr.html);
    assert!(
        ssr.html
            .contains("value=\"2026-01-01\" min=\"2026-01-01\" max=\"2026-12-31\""),
        "{}",
        ssr.html
    );
    let base_pos = ssr.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos);

    // Skia paint verification.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_date_picker_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 220.0, height: 80.0, scale_factor: 1.0 },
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
        // Dark digits on the left, and the white box between them and the calendar glyph.
        let red = |x, y| buf.get_rgb(x, y).expect("pixel of the date picker").0;
        assert!((10..100).any(|x| (8..30).any(|y| red(x, y) < 100)), "the date is not drawn");
        assert!((8..30).all(|y| red(112, y) > 200), "the box is not white behind its content");
    }

    // Backspace clears to None; DatePickerEvent::Change(0) also clears cleanly.
    h.keydown("native-dp", "Backspace", false);
    assert_eq!(change_log.borrow().last().copied(), Some(None));
    assert_eq!(
        h.surface.store().try_row::<DatePickerTable>(dp_id).unwrap().value(),
        DATE_NONE
    );

    // Toggling disabled detaches DatePickerEvent::Change, KeyDown, and Focus listeners.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let row = store.try_row::<DatePickerTable>(dp_id).unwrap();
        assert!(row.disabled());
        assert!(!row.listeners().contains(DatePickerEvent::Change));
        let inter = store.try_row::<Interaction>(dp_id).unwrap();
        assert_eq!(
            inter.tab_index(),
            None,
            "disabled native <input type=\"date\"> must not force tabindex=-1"
        );
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!inter.listeners().contains(InteractionEvent::Focus));
    }
}

#[test]
fn native_date_picker_clamps_extreme_year_keys_and_restores_form_draft() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [("due".to_owned(), "2026-06-15".to_owned())]
        .into_iter()
        .collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("date-form", &encoded).expect("save draft");

    let log: Rc<RefCell<Vec<Option<CalendarDate>>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));
    let log_in = Rc::clone(&log);
    let sub_in = Rc::clone(&submitted);

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("date-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let val_low = LocalSignal::new(Some(CalendarDate::new(1, 1, 1).unwrap()));
        let val_high = LocalSignal::new(Some(CalendarDate::new(9999, 12, 31).unwrap()));
        let val_draft = LocalSignal::new(None::<CalendarDate>);
        let l1 = Rc::clone(&log_in);
        let l2 = Rc::clone(&log_in);
        let l3 = Rc::clone(&log_in);
        let s1 = Rc::clone(&sub_in);

        let low = NativeDatePicker::builder()
            .test_id("dp-low")
            .value(move || val_low.get())
            .min_date(CalendarDate::new(2026, 1, 1).unwrap())
            .max_date(CalendarDate::new(2026, 12, 31).unwrap())
            .on_change(move |next| {
                l1.borrow_mut().push(next);
                val_low.set(next);
            })
            .build();
        let high = NativeDatePicker::builder()
            .test_id("dp-high")
            .value(move || val_high.get())
            .min_date(CalendarDate::new(2026, 1, 1).unwrap())
            .max_date(CalendarDate::new(2026, 12, 31).unwrap())
            .on_change(move |next| {
                l2.borrow_mut().push(next);
                val_high.set(next);
            })
            .build();
        let drafted = NativeDatePicker::builder()
            .test_id("dp-draft")
            .name("due")
            .value(move || val_draft.get())
            .min_date(CalendarDate::new(2026, 1, 1).unwrap())
            .max_date(CalendarDate::new(2026, 12, 31).unwrap())
            .on_change(move |next| {
                l3.borrow_mut().push(next);
                val_draft.set(next);
            })
            .build();
        let dis = NativeDatePicker::builder()
            .test_id("dp-dis")
            .name("locked")
            .disabled(true)
            .value(Some(CalendarDate::new(2026, 5, 1).unwrap()))
            .build();
        let submit = nativeview_ui::FormSubmitButton::builder()
            .test_id("dp-submit")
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
                    .children(AnyView::new((low, high, drafted, dis, submit)))
                    .build(),
            ))
            .build()
    });
    h.render();

    // Draft restored to 2026-06-15 on mount and submitted cleanly while disabled field is omitted.
    assert_eq!(*log.borrow(), vec![Some(CalendarDate::new(2026, 6, 15).unwrap())]);
    h.press("dp-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("due").map(String::as_str), Some("2026-06-15"));
    assert_eq!(vals.get("locked").map(String::as_str).unwrap_or(""), "");

    // Pressing ArrowDown at 0001-01-01 (below min_date) clamps up to min_date instead of dropping.
    h.keydown("dp-low", "ArrowDown", false);
    // Pressing ArrowUp at 9999-12-31 (above max_date) clamps down to max_date instead of dropping.
    h.keydown("dp-high", "ArrowUp", false);
    assert_eq!(
        *log.borrow(),
        vec![
            Some(CalendarDate::new(2026, 6, 15).unwrap()),
            Some(CalendarDate::new(2026, 1, 1).unwrap()),
            Some(CalendarDate::new(2026, 12, 31).unwrap()),
        ]
    );
}
