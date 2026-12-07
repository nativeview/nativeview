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
use nativeview_tables::tables::{Accessibility, Interaction};
use nativeview_ui::{NativeDatePicker, Theme, ThemeProvider, Tooltip};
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

        let wrapped = Tooltip::builder()
            .content("Choose a 2026 date")
            .open(true)
            .test_id("ndp-tip")
            .children(AnyView::new(native_dp))
            .build();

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
    nativeview_date_picker_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("type=\"date\""), "{}", ssr.html);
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
        assert!(buf.get_rgb(80, 19).unwrap().0 > 200);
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
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!inter.listeners().contains(InteractionEvent::Focus));
    }
}
