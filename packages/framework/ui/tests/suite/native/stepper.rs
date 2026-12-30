//! Cross-backend tests for [`NativeStepper`] across Headless (`NodeStore`,
//! `StepperEvent::{Change, Commit}`, `on_change` deduplication on identical `Change`+`Commit`,
//! `on_commit`-only listener safety, keyboard stepping & wrapping, disabled listener gating,
//! zero forced `Visual`/`min_*` rows, tooltip `aria-describedby`), Web SSR (`StepperWebSystem`),
//! and Skia (`StepperSkiaSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_reactive::LocalSignal;
use nativeview_stepper::{Stepper as StepperTable, StepperEvent, StepperEventBufExt};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, Layout, Visual};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    Form, FormController, FormDraftStorage, MemoryFormDraftStorage, NativeStepper, Theme,
    ThemeProvider, encode_form_draft,
};
use nativeview_view::{AnyView, View, component};

#[test]
fn native_stepper_handles_events_dedup_commit_only_keys_disabled_web_and_skia() {
    let change_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let commit_log: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));

    #[component]
    fn StepperApp(
        change_log: Rc<RefCell<Vec<f64>>>,
        commit_log: Rc<RefCell<Vec<f64>>>,
    ) -> impl View {
        let count = LocalSignal::new(2.0f64);
        let disabled = LocalSignal::new(false);
        let ch = Rc::clone(&change_log);
        let cm = Rc::clone(&commit_log);

        let stepper = NativeStepper::builder()
            .id("qty-stepper")
            .name("qty")
            .test_id("native-st")
            .value(count)
            .min(0.0)
            .max(5.0)
            .step(1.0)
            .wraps(false)
            .disabled(disabled)
            .tint(ColorRgba::rgb(0, 180, 0))
            .accessibility_label("Quantity")
            .on_change(move |next: f64| {
                ch.borrow_mut().push(next);
                count.set(next);
            })
            .on_commit(move |next: f64| {
                cm.borrow_mut().push(next);
            })
            .nv_style(TypedStyle::new().width_px(94.0).height_px(32.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped = Tooltip::builder()
            .content("Adjust quantity")
            .open(true)
            .test_id("nst-tip")
            .children(AnyView::new(stepper))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped = stepper;

        let bare = NativeStepper::builder().test_id("bare-st").build();

        let commit_only = NativeStepper::builder()
            .test_id("commit-only-st")
            .value(1.0)
            .on_commit(move |_v: f64| {})
            .build();

        let change_only = NativeStepper::builder()
            .test_id("change-only-st")
            .value(1.0)
            .on_change(move |_v: f64| {})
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
        StepperApp::builder()
            .change_log(ch_in)
            .commit_log(cm_in)
            .build()
    });
    let st_id = h.find("native-st");
    let bare_id = h.find("bare-st");
    let commit_only_id = h.find("commit-only-st");
    let change_only_id = h.find("change-only-st");

    {
        let store = h.surface.store();
        assert!(store.children(st_id).is_empty(), "zero shadow children");
        let row = store.try_row::<StepperTable>(st_id).expect("nv.stepper row");
        assert_eq!(row.value(), 2.0);
        assert_eq!(row.min(), 0.0);
        assert_eq!(row.max(), 5.0);
        assert_eq!(row.step(), 1.0);
        assert!(!row.wraps());
        assert_eq!(row.label(), "Quantity");
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 180, 0)));
        assert!(row.listeners().contains(StepperEvent::Change));
        assert!(row.listeners().contains(StepperEvent::Commit));

        let a11y = store.try_row::<Accessibility>(st_id).expect("a11y");
        assert_eq!(a11y.label(), "Quantity");
        let dbg = store.try_row::<DebugId>(st_id).expect("debug id");
        assert_eq!(dbg.id(), "qty-stepper");
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(st_id, "ariaDescribedBy"), Some("nst-tip-bubble"));

        // Bare control imposes zero Visual rows and zero unconditional min_* floors.
        assert!(
            store.try_row::<Visual>(bare_id).is_none(),
            "bare NativeStepper must not force a Visual row"
        );
        if let Some(l) = store.try_row::<Layout>(bare_id) {
            assert!(
                !l.min_width().is_points() && !l.min_height().is_points(),
                "must not force unconditional min_* floors"
            );
        }
        let bare_row = store.try_row::<StepperTable>(bare_id).expect("bare st");
        assert_eq!(bare_row.value(), 0.0);
        assert!(!bare_row.listeners().contains(StepperEvent::Change));
        assert!(!bare_row.listeners().contains(StepperEvent::Commit));

        // on_commit-only attaches Commit WITHOUT Change.
        let co_row = store.try_row::<StepperTable>(commit_only_id).expect("commit-only");
        assert!(!co_row.listeners().contains(StepperEvent::Change));
        assert!(co_row.listeners().contains(StepperEvent::Commit));

        // on_change-only attaches both Change and Commit.
        let cho_row = store.try_row::<StepperTable>(change_only_id).expect("change-only");
        assert!(cho_row.listeners().contains(StepperEvent::Change));
        assert!(cho_row.listeners().contains(StepperEvent::Commit));
    }

    // Identical Change(3.0) + Commit(3.0) fires on_change ONCE and on_commit ONCE.
    let mut same_pair = EventBatchBuf::new();
    same_pair.push_stepper_change(SurfaceId::ROOT, st_id, TimestampUs(10), 3.0);
    same_pair.push_stepper_commit(SurfaceId::ROOT, st_id, TimestampUs(11), 3.0);
    let _ = h.dispatch_events(same_pair.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec![3.0]);
    assert_eq!(*commit_log.borrow(), vec![3.0]);

    // Standalone Commit(4.0) fires both on_change and on_commit.
    let mut commit_only_ev = EventBatchBuf::new();
    commit_only_ev.push_stepper_commit(SurfaceId::ROOT, st_id, TimestampUs(20), 4.0);
    let _ = h.dispatch_events(commit_only_ev.as_validated());
    h.render();
    assert_eq!(*change_log.borrow(), vec![3.0, 4.0]);
    assert_eq!(*commit_log.borrow(), vec![3.0, 4.0]);

    // Keyboard stepping: ArrowUp -> 5.0, ArrowUp at max -> no-op, Home -> 0.0.
    h.keydown("native-st", "ArrowUp", false);
    h.keydown("native-st", "ArrowUp", false);
    h.keydown("native-st", "Home", false);
    assert_eq!(*change_log.borrow(), vec![3.0, 4.0, 5.0, 0.0]);
    assert_eq!(*commit_log.borrow(), vec![3.0, 4.0, 5.0, 0.0]);

    // Web SSR verification.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_stepper_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("class=\"nv nv-stepper"), "{}", ssr.html);
    assert!(ssr.html.contains("role=\"group\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-stepper-op=\"dec\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-stepper-op=\"inc\""), "{}", ssr.html);
    assert!(ssr.html.contains("id=\"qty-stepper\""), "{}", ssr.html);

    // Skia paint verification.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_stepper_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            // The tooltip has room below the stepper. In a lower window it would be on it.
            Viewport { width: 240.0, height: 96.0, scale_factor: 1.0 },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(240, 96, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(240, 96);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert!(buf.get_rgb(12, 8).unwrap().0 > 200);
    }

    // Disabling detaches listeners.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        let row = store.try_row::<StepperTable>(st_id).unwrap();
        assert!(row.disabled());
        assert!(!row.listeners().contains(StepperEvent::Change));
        assert!(!row.listeners().contains(StepperEvent::Commit));
        let inter = store.try_row::<Interaction>(st_id).unwrap();
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
    }
}

#[test]
fn native_stepper_restores_form_draft() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [("qty".to_owned(), "7".to_owned())].into_iter().collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("st-form", &encoded).expect("save draft");
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));
    let sub = Rc::clone(&submitted);

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("st-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let val = LocalSignal::new(0.0f64);
        let s1 = Rc::clone(&sub);
        let st = NativeStepper::builder()
            .test_id("form-st")
            .name("qty")
            .value(val)
            .min(0.0)
            .max(10.0)
            .on_change(move |next: f64| val.set(next))
            .build();
        let submit = nativeview_ui::FormSubmitButton::builder()
            .test_id("st-submit")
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
                    .children(AnyView::new((st, submit)))
                    .build(),
            ))
            .build()
    });
    h.render();
    h.press("st-submit");
    let vals = submitted.borrow().clone().expect("FormSubmitPayload");
    assert_eq!(vals.get("qty").map(String::as_str), Some("7"));
}

#[test]
fn native_stepper_collapses_non_finite_bounds_and_ignores_non_finite_draft() {
    let mut storage = MemoryFormDraftStorage::new();
    let fields = [("qty".to_owned(), "NaN".to_owned())].into_iter().collect();
    let encoded = encode_form_draft(&fields).expect("encode draft");
    storage.save_draft("st-nan-form", &encoded).expect("save draft");

    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("st-nan-form", storage.clone());
            assert!(c.restore_draft());
            c
        });
        let val = LocalSignal::new(3.0f64);
        let nan_bounds = NativeStepper::builder()
            .test_id("nan-bounds")
            .value(2.0)
            .min(5.0)
            .max(f64::NAN)
            .build();
        let inf_bounds = NativeStepper::builder()
            .test_id("inf-bounds")
            .value(2.0)
            .min(-10.0)
            .max(f64::INFINITY)
            .build();
        let draft_st = NativeStepper::builder()
            .test_id("draft-st")
            .name("qty")
            .value(val)
            .min(0.0)
            .max(10.0)
            .on_change(move |next: f64| val.set(next))
            .build();
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Form::builder()
                    .controller(ctrl)
                    .children(AnyView::new((nan_bounds, inf_bounds, draft_st)))
                    .build(),
            ))
            .build()
    });
    h.render();

    let store = h.surface.store();
    let nan_row = store.try_row::<StepperTable>(h.find("nan-bounds")).expect("nan row");
    assert_eq!((nan_row.min(), nan_row.max(), nan_row.value()), (0.0, 0.0, 0.0));
    let inf_row = store.try_row::<StepperTable>(h.find("inf-bounds")).expect("inf row");
    assert_eq!((inf_row.min(), inf_row.max(), inf_row.value()), (0.0, 0.0, 0.0));
    let draft_row = store.try_row::<StepperTable>(h.find("draft-st")).expect("draft row");
    assert_eq!(draft_row.value(), 3.0, "non-finite draft must be ignored");
}
