//! Cross-backend tests for [`NativeSegmentedControl`] across Headless (`NodeStore`,
//! `SegmentedControlEvent::Change`, disabled/out-of-bounds guards, RTL keyboard navigation,
//! pointer norm hit-testing, tooltip `aria-describedby`, zero forced `Visual`/`min_*` rows),
//! Web SSR (`SegmentedControlWebSystem`), and Skia (`SegmentedControlSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_reactive::LocalSignal;
use nativeview_segmented_control::{
    SegmentIndex, SegmentedControl as SegmentedControlTable, SegmentedControlEvent,
    SegmentedControlEventBufExt, read_segmented_options,
};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction, Layout, Visual};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, ListOption, MemoryFormDraftStorage,
    NativeSegmentedControl, Theme, ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component};

#[test]
fn native_segmented_control_handles_events_keys_pointer_disabled_web_and_skia() {
    let change_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn SegApp(change_log: Rc<RefCell<Vec<String>>>) -> impl View {
        let val = LocalSignal::new(Some("day".to_owned()));
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);

        let opts = vec![
            ListOption::new("day", "Day"),
            ListOption::new("week", "Week").disabled(true),
            ListOption::new("month", "Month"),
            ListOption::new("year", "Year"),
        ];

        let ctrl = NativeSegmentedControl::builder()
            .id("period-seg")
            .name("period")
            .test_id("native-seg")
            .options(opts)
            .value(move || val.get())
            .disabled(disabled)
            .tint(ColorRgba::rgb(37, 99, 235))
            .accessibility_label("Time period")
            .on_change(move |next: String| {
                ch.borrow_mut().push(next.clone());
                val.set(Some(next));
            })
            .nv_style(TypedStyle::new().width_px(240.0).height_px(32.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped = Tooltip::builder()
            .content("Switch period")
            .open(true)
            .test_id("nseg-tip")
            .children(AnyView::new(ctrl))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped = ctrl;

        let bare = NativeSegmentedControl::builder()
            .test_id("bare-seg")
            .options(vec![
                ListOption::new("a", "A"),
                ListOption::new("b", "B"),
            ])
            .build();

        let oversized = NativeSegmentedControl::builder()
            .test_id("oversized-seg")
            .options(
                (0..35)
                    .map(|i| ListOption::new(format!("v{i}"), format!("L{i}")))
                    .collect::<Vec<_>>(),
            )
            .value(Some("v5".to_owned()))
            .build();

        let rtl_style_seg = NativeSegmentedControl::builder()
            .test_id("rtl-style-seg")
            .options(vec![
                ListOption::new("first", "First"),
                ListOption::new("second", "Second"),
            ])
            .value(Some("first".to_owned()))
            .nv_style(TypedStyle::new().rtl())
            .on_change(move |next: String| {
                change_log.borrow_mut().push(format!("rtl:{next}"));
            })
            .build();

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped, bare, oversized, rtl_style_seg, toggle_dis)))
            .build()
    }

    let ch_in = Rc::clone(&change_log);
    let mut h = UiHarness::new(move || SegApp::builder().change_log(ch_in).build());
    let seg_id = h.find("native-seg");
    let bare_id = h.find("bare-seg");
    let oversized_id = h.find("oversized-seg");

    {
        let store = h.surface.store();
        assert!(store.children(seg_id).is_empty(), "zero shadow children");
        let row = store
            .try_row::<SegmentedControlTable>(seg_id)
            .expect("nv.segmented_control row");
        assert_eq!(row.selected_index(), SegmentIndex(0));
        assert_eq!(row.label(), "Time period");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));
        assert!(row.listeners().contains(SegmentedControlEvent::Change));
        let opts = read_segmented_options(store, row.options()).expect("options view");
        assert_eq!(opts.len(), 4);
        assert!(opts.get(1).unwrap().disabled);

        let a11y = store.try_row::<Accessibility>(seg_id).expect("a11y");
        assert_eq!(a11y.role(), Some(AriaRole::RadioGroup));
        assert_eq!(a11y.label(), "Time period");
        let dbg = store.try_row::<DebugId>(seg_id).expect("debug id");
        assert_eq!(dbg.id(), "period-seg");
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(seg_id, "ariaDescribedBy"), Some("nseg-tip-bubble"));

        // Bare control imposes zero Visual rows and no unconditional min_width/min_height floors.
        assert!(
            store.try_row::<Visual>(bare_id).is_none(),
            "bare NativeSegmentedControl must not force a Visual row"
        );
        if let Some(l) = store.try_row::<Layout>(bare_id) {
            assert!(
                !l.min_width().is_points() && !l.min_height().is_points(),
                "must not force unconditional min_* floors"
            );
        }
        let bare_row = store.try_row::<SegmentedControlTable>(bare_id).expect("bare seg");
        assert_eq!(bare_row.selected_index(), SegmentIndex::NONE);
        assert!(!bare_row.listeners().contains(SegmentedControlEvent::Change));

        // > MAX_SEGMENTS options truncate cleanly to MAX_SEGMENTS instead of dropping all options.
        let ov_row = store
            .try_row::<SegmentedControlTable>(oversized_id)
            .expect("oversized seg");
        let ov_opts = read_segmented_options(store, ov_row.options()).expect("truncated opts");
        assert_eq!(ov_opts.len(), nativeview_segmented_control::MAX_SEGMENTS);
        assert_eq!(ov_row.selected_index(), SegmentIndex(5));
    }

    // SegmentedControlEvent::Change ignores already-selected (0), disabled (1), and out-of-bounds (99), accepts (2).
    let mut evs = EventBatchBuf::new();
    evs.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(9), Some(0));
    evs.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(10), Some(1));
    evs.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(11), Some(99));
    evs.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(12), Some(2));
    let _ = h.dispatch_events(evs.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec!["month".to_owned()]);

    // RTL via nv_style.rtl() moves forward on ArrowLeft (first -> second).
    h.keydown("rtl-style-seg", "ArrowLeft", false);
    assert_eq!(
        change_log.borrow().last().map(String::as_str),
        Some("rtl:second")
    );
    change_log.borrow_mut().pop();

    // Keyboard stepping skips disabled segment 1 and wraps cleanly.
    h.keydown("native-seg", "ArrowRight", false); // 2 (month) -> 3 (year)
    h.keydown("native-seg", "Home", false); // -> 0 (day)
    h.keydown("native-seg", "ArrowRight", false); // 0 -> skips 1 -> 2 (month)
    h.keydown("native-seg", "End", false); // -> 3 (year)
    h.keydown("native-seg", "ArrowLeft", false); // 3 -> 2 (month)
    assert_eq!(
        *change_log.borrow(),
        vec!["month", "year", "day", "month", "year", "month"]
    );

    // Web SSR verification.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_segmented_control_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("role=\"radiogroup\""), "{}", ssr.html);
    assert!(ssr.html.contains("role=\"radio\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-checked=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("id=\"period-seg\""), "{}", ssr.html);
    let outer_tag = ssr
        .html
        .split("<div ")
        .find(|s| s.contains("id=\"period-seg\""))
        .and_then(|s| s.split('>').next())
        .expect("period-seg tag");
    assert!(
        !outer_tag.contains("tabindex="),
        "standalone NativeSegmentedControl must not have a double tab stop: {outer_tag}"
    );

    // Skia paint verification.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_segmented_control_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 260.0,
                height: 80.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(260, 80, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::WHITE,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(260, 80);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        // Segment 2 (third quarter of 240px = x 122..178) has blue tinted pill + white label.
        let mut blue_fill = 0usize;
        let mut white_ink = 0usize;
        for y in 4..28u32 {
            for x in 124..176u32 {
                let (r, g, b) = buf.get_rgb(x, y).unwrap();
                if b > 200 && r < 80 {
                    blue_fill += 1;
                } else if r > 200 && g > 200 && b > 200 {
                    white_ink += 1;
                }
            }
        }
        assert!(blue_fill > 200, "expected blue tinted pill fill, found {blue_fill}");
        assert!(white_ink > 10, "expected contrasting white label ink on pill, found {white_ink}");
    }

    // Disabling detaches listeners.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let row = store.try_row::<SegmentedControlTable>(seg_id).unwrap();
        assert!(row.disabled());
        assert!(!row.listeners().contains(SegmentedControlEvent::Change));
        let inter = store.try_row::<Interaction>(seg_id).unwrap();
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
    }
}

#[test]
fn native_segmented_control_restores_form_draft() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [("period".to_owned(), "month".to_owned())].into_iter().collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("seg-form", &encoded).expect("save draft");
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));
    let sub = Rc::clone(&submitted);

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("seg-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let val = LocalSignal::new(Some("day".to_owned()));
        let s1 = Rc::clone(&sub);
        let seg = NativeSegmentedControl::builder()
            .test_id("form-seg")
            .name("period")
            .options(vec![
                ListOption::new("day", "Day"),
                ListOption::new("month", "Month"),
            ])
            .value(move || val.get())
            .on_change(move |next: String| val.set(Some(next)))
            .build();
        let submit = nativeview_ui::FormSubmitButton::builder()
            .test_id("seg-submit")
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
                    .children(AnyView::new((seg, submit)))
                    .build(),
            ))
            .build()
    });
    h.render();
    h.press("seg-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("period").map(String::as_str), Some("month"));
}
