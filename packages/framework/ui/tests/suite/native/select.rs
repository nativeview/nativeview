//! Cross-backend tests for [`NativeSelect`] across Headless (`NodeStore`, `SelectEvent::Change`,
//! disabled/out-of-bounds guards, keyboard stepping, conditional listener/focus gating, tooltip
//! `aria-describedby`), Web SSR (`SelectWebSystem` + `@layer nv-base` < `@layer nv-s`), and Skia
//! (`SelectSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_reactive::LocalSignal;
use nativeview_select::{
    Select as SelectTable, SelectEvent, SelectEventBufExt, SelectIndex, read_select_options,
};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, ListOption, MemoryFormDraftStorage, NativeSelect,
    Theme, ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component};

#[test]
fn native_select_handles_events_keys_disabled_gating_tooltip_web_and_skia() {
    let change_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn SelectApp(change_log: Rc<RefCell<Vec<String>>>) -> impl View {
        let val = LocalSignal::new(Some("us".to_owned()));
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);

        let opts = vec![
            ListOption::new("us", "United States"),
            ListOption::new("de", "Germany").disabled(true),
            ListOption::new("jp", "Japan"),
            ListOption::new("gb", "United Kingdom"),
        ];

        let native_sel = NativeSelect::builder()
            .id("country-select")
            .name("country")
            .test_id("native-sel")
            .options(opts)
            .value(move || val.get())
            .placeholder("Choose country")
            .disabled(disabled)
            .tint(ColorRgba::rgb(0, 180, 0))
            .accessibility_label("Country")
            .on_change(move |next: String| {
                ch.borrow_mut().push(next.clone());
                val.set(Some(next));
            })
            .nv_style(TypedStyle::new().width_px(210.0).height_px(38.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped = Tooltip::builder()
            .content("Select your country")
            .open(true)
            .test_id("nsel-tip")
            .children(AnyView::new(native_sel))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped = native_sel;

        let readonly_sel = NativeSelect::builder()
            .test_id("readonly-sel")
            .options(vec![ListOption::new("a", "Alpha")])
            .placeholder("Readonly")
            .build();

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped, readonly_sel, toggle_dis)))
            .build()
    }

    let ch_in = Rc::clone(&change_log);
    let mut h = UiHarness::new(move || SelectApp::builder().change_log(ch_in).build());
    let sel_id = h.find("native-sel");
    let ro_id = h.find("readonly-sel");

    {
        let store = h.surface.store();
        assert!(
            store.children(sel_id).is_empty(),
            "NativeSelect must emit a LeafNode with zero shadow children"
        );
        let row = store
            .try_row::<SelectTable>(sel_id)
            .expect("NativeSelect must emit nv.select");
        assert_eq!(row.selected_index(), SelectIndex(0));
        assert_eq!(row.placeholder(), "Choose country");
        assert_eq!(row.label(), "Country");
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 180, 0)));
        assert!(row.listeners().contains(SelectEvent::Change));
        let opts = read_select_options(store, row.options()).expect("options view");
        assert_eq!(opts.len(), 4);
        assert!(opts.get(1).unwrap().disabled);

        let a11y = store.try_row::<Accessibility>(sel_id).expect("a11y");
        assert_eq!(a11y.role(), Some(AriaRole::ComboBox));
        assert_eq!(a11y.label(), "Country");
        let dbg = store.try_row::<DebugId>(sel_id).expect("debug id");
        assert_eq!(dbg.id(), "country-select");
        let inter = store.try_row::<Interaction>(sel_id).expect("inter");
        assert_eq!(inter.tab_index(), None, "no redundant tab_index(Some(0))");
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(sel_id, "ariaDescribedBy"), Some("nsel-tip-bubble"));

        // Readonly select with no on_change and no tooltip attaches zero event listeners.
        let ro_row = store.try_row::<SelectTable>(ro_id).expect("ro select");
        assert_eq!(ro_row.selected_index(), SelectIndex::NONE);
        assert!(!ro_row.listeners().contains(SelectEvent::Change));
        let ro_inter = store.try_row::<Interaction>(ro_id).expect("ro inter");
        assert!(!ro_inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!ro_inter.listeners().contains(InteractionEvent::Focus));
    }

    // SelectEvent::Change ignores disabled option index (1) and out-of-bounds (99), accepts (2).
    let mut evs = EventBatchBuf::new();
    evs.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(10), Some(1));
    evs.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(11), Some(99));
    evs.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(12), Some(2));
    let _ = h.dispatch_events(evs.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec!["jp".to_owned()]);
    assert_eq!(
        h.surface.store().try_row::<SelectTable>(sel_id).unwrap().selected_index(),
        SelectIndex(2)
    );

    // Keyboard stepping skips disabled options and supports Home/End.
    h.keydown("native-sel", "ArrowDown", false); // 2 (jp) -> 3 (gb)
    h.keydown("native-sel", "Home", false); // -> 0 (us)
    h.keydown("native-sel", "ArrowDown", false); // 0 (us) -> skips 1 (de disabled) -> 2 (jp)
    h.keydown("native-sel", "End", false); // -> 3 (gb)
    h.keydown("native-sel", "ArrowUp", false); // 3 (gb) -> 2 (jp)
    assert_eq!(
        *change_log.borrow(),
        vec!["jp", "gb", "us", "jp", "gb", "jp"]
    );

    // Web SSR verification: native <select> + <option>s, @layer nv-base < @layer nv-s.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_select_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<select"), "{}", ssr.html);
    assert!(ssr.html.contains("id=\"country-select\""), "{}", ssr.html);
    #[cfg(feature = "web-html")]
    assert!(ssr.html.contains("name=\"country\""), "{}", ssr.html);
    assert!(ssr.html.contains("<option value=\"jp\" selected>Japan</option>"), "{}", ssr.html);
    assert!(ssr.html.contains("<option value=\"de\" disabled>Germany</option>"), "{}", ssr.html);
    assert!(
        ssr.html
            .contains("<option value=\"\" disabled hidden selected>Readonly</option>"),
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
        nativeview_select_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 240.0, height: 80.0, scale_factor: 1.0 },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(240, 80, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(240, 80);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert!(buf.get_rgb(100, 19).unwrap().0 > 200);
    }

    // Toggling disabled detaches SelectEvent::Change and KeyDown listeners.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let row = store.try_row::<SelectTable>(sel_id).unwrap();
        assert!(row.disabled());
        assert!(!row.listeners().contains(SelectEvent::Change));
        let inter = store.try_row::<Interaction>(sel_id).unwrap();
        assert_eq!(inter.tab_index(), None, "disabled native <select> must not force tabindex=-1");
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
        assert!(!inter.listeners().contains(InteractionEvent::Focus));
    }
}

#[test]
fn native_select_restores_form_draft_and_ignores_disabled_option_drafts() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [
        ("country".to_owned(), "jp".to_owned()),
        ("blocked".to_owned(), "de".to_owned()),
    ]
    .into_iter()
    .collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("select-form", &encoded).expect("save draft");
    let restored: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));
    let r = Rc::clone(&restored);
    let sub = Rc::clone(&submitted);

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("select-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let val = LocalSignal::new(Some("us".to_owned()));
        let blocked_val = LocalSignal::new(Some("us".to_owned()));
        let r1 = Rc::clone(&r);
        let r2 = Rc::clone(&r);
        let s1 = Rc::clone(&sub);
        let sel = NativeSelect::builder()
            .test_id("form-sel")
            .name("country")
            .options(vec![
                ListOption::new("us", "United States"),
                ListOption::new("jp", "Japan"),
            ])
            .value(move || val.get())
            .on_change(move |next: String| {
                r1.borrow_mut().push(next.clone());
                val.set(Some(next));
            })
            .build();
        let blocked = NativeSelect::builder()
            .test_id("form-sel-blocked")
            .name("blocked")
            .options(vec![
                ListOption::new("us", "United States"),
                ListOption::new("de", "Germany").disabled(true),
            ])
            .value(move || blocked_val.get())
            .on_change(move |next: String| {
                r2.borrow_mut().push(next.clone());
                blocked_val.set(Some(next));
            })
            .build();
        let dis = NativeSelect::builder()
            .test_id("form-sel-dis")
            .name("locked")
            .disabled(true)
            .options(vec![ListOption::new("us", "United States")])
            .value(Some("us".to_owned()))
            .build();
        let submit = nativeview_ui::FormSubmitButton::builder()
            .test_id("sel-submit")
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
                    .children(AnyView::new((sel, blocked, dis, submit)))
                    .build(),
            ))
            .build()
    });
    h.render();
    assert_eq!(
        *restored.borrow(),
        vec!["jp".to_owned()],
        "must restore enabled draft and ignore disabled option draft"
    );
    h.press("sel-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("country").map(String::as_str), Some("jp"));
    assert_eq!(vals.get("locked").map(String::as_str).unwrap_or(""), "");
}
