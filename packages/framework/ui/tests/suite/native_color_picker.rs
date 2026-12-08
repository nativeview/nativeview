//! Cross-backend tests for [`NativeColorPicker`] across Headless (`NodeStore`,
//! `ColorPickerEvent::{Change, Commit}`, alpha normalization, keyboard hue nudge, disabled
//! listener gating, tooltip `aria-describedby`, zero forced `Visual`/`min_*` rows), Web SSR
//! (`ColorPickerWebSystem`), and Skia (`ColorPickerSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_color_picker::{
    ColorPicker as ColorPickerTable, ColorPickerEvent, ColorPickerEventBufExt,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, Layout, Visual};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, MemoryFormDraftStorage, NativeColorPicker, Theme,
    ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component};

#[test]
fn native_color_picker_handles_events_alpha_keys_disabled_web_and_skia() {
    let change_log: Rc<RefCell<Vec<ColorRgba>>> = Rc::new(RefCell::new(Vec::new()));
    let commit_log: Rc<RefCell<Vec<ColorRgba>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn ColorApp(
        change_log: Rc<RefCell<Vec<ColorRgba>>>,
        commit_log: Rc<RefCell<Vec<ColorRgba>>>,
    ) -> impl View {
        let color = LocalSignal::new(ColorRgba::rgb(0x25, 0x63, 0xEB));
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);
        let cm = Rc::clone(&commit_log);

        let picker = NativeColorPicker::builder()
            .id("brand-color")
            .name("brand")
            .test_id("native-cp")
            .value(color)
            .supports_alpha(false)
            .disabled(disabled)
            .accessibility_label("Brand color")
            .on_change(move |next: ColorRgba| {
                ch.borrow_mut().push(next);
                color.set(next);
            })
            .on_commit(move |next: ColorRgba| {
                cm.borrow_mut().push(next);
            })
            .nv_style(TypedStyle::new().width_px(44.0).height_px(32.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped = Tooltip::builder()
            .content("Pick brand color")
            .open(true)
            .test_id("ncp-tip")
            .children(AnyView::new(picker))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped = picker;

        let bare = NativeColorPicker::builder().test_id("bare-cp").build();

        let commit_only = NativeColorPicker::builder()
            .test_id("commit-only-cp")
            .value(ColorRgba::rgb(0x11, 0x22, 0x33))
            .on_commit(move |_c: ColorRgba| {})
            .build();

        let change_only = NativeColorPicker::builder()
            .test_id("change-only-cp")
            .value(ColorRgba::rgb(0x44, 0x55, 0x66))
            .on_change(move |_c: ColorRgba| {})
            .build();

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                wrapped,
                bare,
                commit_only,
                change_only,
                toggle_dis,
            )))
            .build()
    }

    let ch_in = Rc::clone(&change_log);
    let cm_in = Rc::clone(&commit_log);
    let mut h = UiHarness::new(move || {
        ColorApp::builder()
            .change_log(ch_in)
            .commit_log(cm_in)
            .build()
    });
    let cp_id = h.find("native-cp");
    let bare_id = h.find("bare-cp");
    let commit_only_id = h.find("commit-only-cp");
    let change_only_id = h.find("change-only-cp");

    {
        let store = h.surface.store();
        assert!(store.children(cp_id).is_empty(), "zero shadow children");
        let row = store
            .try_row::<ColorPickerTable>(cp_id)
            .expect("nv.color_picker row");
        assert_eq!(row.value(), Rgba::rgb(0x25, 0x63, 0xEB));
        assert!(!row.supports_alpha());
        assert_eq!(row.label(), "Brand color");
        assert!(row.listeners().contains(ColorPickerEvent::Change));
        assert!(row.listeners().contains(ColorPickerEvent::Commit));

        let a11y = store.try_row::<Accessibility>(cp_id).expect("a11y");
        assert_eq!(a11y.label(), "Brand color");
        let dbg = store.try_row::<DebugId>(cp_id).expect("debug id");
        assert_eq!(dbg.id(), "brand-color");
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(cp_id, "ariaDescribedBy"), Some("ncp-tip-bubble"));

        // Bare control imposes zero Visual rows and no unconditional min_* floors.
        assert!(
            store.try_row::<Visual>(bare_id).is_none(),
            "bare NativeColorPicker must not force a Visual row"
        );
        if let Some(l) = store.try_row::<Layout>(bare_id) {
            assert!(
                !l.min_width().is_points() && !l.min_height().is_points(),
                "must not force unconditional min_* floors"
            );
        }
        let bare_row = store.try_row::<ColorPickerTable>(bare_id).expect("bare cp");
        assert_eq!(bare_row.value(), Rgba::BLACK);
        assert!(!bare_row.listeners().contains(ColorPickerEvent::Change));
        assert!(!bare_row.listeners().contains(ColorPickerEvent::Commit));

        // on_commit-only picker attaches Commit WITHOUT Change so Web doesn't snap back on input.
        let co_row = store
            .try_row::<ColorPickerTable>(commit_only_id)
            .expect("commit-only cp");
        assert!(!co_row.listeners().contains(ColorPickerEvent::Change));
        assert!(co_row.listeners().contains(ColorPickerEvent::Commit));

        // on_change-only picker attaches both Change and Commit so Commit-only hosts still notify on_change.
        let cho_row = store
            .try_row::<ColorPickerTable>(change_only_id)
            .expect("change-only cp");
        assert!(cho_row.listeners().contains(ColorPickerEvent::Change));
        assert!(cho_row.listeners().contains(ColorPickerEvent::Commit));
    }

    // Identical Change(c) + Commit(c) fires on_change ONCE and on_commit ONCE (no duplicate on_change).
    let mut same_pair = EventBatchBuf::new();
    same_pair.push_color_picker_change(
        SurfaceId::ROOT,
        cp_id,
        TimestampUs(10),
        Rgba::new(0x10, 0xB9, 0x81, 0x80),
    );
    same_pair.push_color_picker_commit(
        SurfaceId::ROOT,
        cp_id,
        TimestampUs(11),
        Rgba::new(0x10, 0xB9, 0x81, 0x80),
    );
    let _ = h.dispatch_events(same_pair.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec![ColorRgba::rgb(0x10, 0xB9, 0x81)]);
    assert_eq!(*commit_log.borrow(), vec![ColorRgba::rgb(0x10, 0xB9, 0x81)]);

    // Distinct Commit(c2) fires both on_change and on_commit with normalized alpha.
    let mut distinct_commit = EventBatchBuf::new();
    distinct_commit.push_color_picker_commit(
        SurfaceId::ROOT,
        cp_id,
        TimestampUs(20),
        Rgba::new(0x20, 0xC0, 0x30, 0x40),
    );
    let _ = h.dispatch_events(distinct_commit.as_validated());
    h.render();
    assert_eq!(
        *change_log.borrow(),
        vec![
            ColorRgba::rgb(0x10, 0xB9, 0x81),
            ColorRgba::rgb(0x20, 0xC0, 0x30),
        ]
    );
    assert_eq!(
        *commit_log.borrow(),
        vec![
            ColorRgba::rgb(0x10, 0xB9, 0x81),
            ColorRgba::rgb(0x20, 0xC0, 0x30),
        ]
    );

    // Keyboard arrow nudge emits both Change and Commit.
    let before = h
        .surface
        .store()
        .try_row::<ColorPickerTable>(cp_id)
        .unwrap()
        .value();
    h.keydown("native-cp", "ArrowRight", false);
    let after = h
        .surface
        .store()
        .try_row::<ColorPickerTable>(cp_id)
        .unwrap()
        .value();
    assert_ne!(before, after);
    assert_eq!(after.a(), 0xFF);
    assert_eq!(commit_log.borrow().len(), 3);

    // Web SSR verification.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_color_picker_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<input"), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"color\""), "{}", ssr.html);
    assert!(ssr.html.contains("id=\"brand-color\""), "{}", ssr.html);

    // Skia paint verification.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_color_picker_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 80.0,
                height: 60.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(80, 60, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::WHITE,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(80, 60);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let px = buf.get_rgb(22, 16).unwrap();
        assert_ne!(px, (255, 255, 255), "swatch painted non-white pixels");
    }

    // Disabling detaches listeners.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let row = store.try_row::<ColorPickerTable>(cp_id).unwrap();
        assert!(row.disabled());
        assert!(!row.listeners().contains(ColorPickerEvent::Change));
        assert!(!row.listeners().contains(ColorPickerEvent::Commit));
        let inter = store.try_row::<Interaction>(cp_id).unwrap();
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
    }
}

#[test]
fn native_color_picker_restores_form_draft() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [("brand".to_owned(), "#10b981".to_owned())].into_iter().collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("cp-form", &encoded).expect("save draft");
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));
    let sub = Rc::clone(&submitted);

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("cp-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let color = LocalSignal::new(ColorRgba::BLACK);
        let s1 = Rc::clone(&sub);
        let cp = NativeColorPicker::builder()
            .test_id("form-cp")
            .name("brand")
            .value(color)
            .on_change(move |next: ColorRgba| color.set(next))
            .build();
        let submit = nativeview_ui::FormSubmitButton::builder()
            .test_id("cp-submit")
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
                    .children(AnyView::new((cp, submit)))
                    .build(),
            ))
            .build()
    });
    h.render();
    h.press("cp-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("brand").map(String::as_str), Some("#10b981"));
}
