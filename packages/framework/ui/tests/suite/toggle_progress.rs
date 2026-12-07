//! Cross-backend tests for [`NativeSwitch`], [`Switch`], and [`Progress`]/[`NativeProgress`]
//! across Headless (`NodeStore` / press / keyboard / repeat guard / haptics / form drafts),
//! Web SSR (`ToggleWebSystem` & `ProgressWebSystem` + `@layer nv-base` < `@layer nv-s`),
//! and Skia (`ToggleSkiaSystem` & `ProgressSkiaSystem`).

use std::cell::Cell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent};
use nativeview_backend_web::WebBackend;
use nativeview_haptics::Haptic;
use nativeview_progress::Progress as ProgressTable;
use nativeview_reactive::LocalSignal;
use nativeview_store::{Length, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, Layout, Visual};
use nativeview_toggle::Toggle as ToggleTable;
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    NativeProgress, NativeSwitch, Progress, Switch, Theme, ThemeProvider, ToggleAction,
};
use nativeview_view::{AnyView, View, component, view};

#[test]
fn native_switch_emits_zero_child_leaf_handles_keys_repeat_haptics_tooltip_and_renders_web_and_skia() {
    let changes = Rc::new(Cell::new(0u32));
    let action_hits = Rc::new(Cell::new(0u32));

    #[component]
    fn SwitchApp(changes: Rc<Cell<u32>>, action_hits: Rc<Cell<u32>>) -> impl View {
        let checked = LocalSignal::new(false);
        let disabled = LocalSignal::new(false);
        let c = Rc::clone(&changes);
        let a = Rc::clone(&action_hits);

        let native_sw = NativeSwitch::builder()
            .test_id("native-sw")
            .checked(checked)
            .disabled(disabled)
            .label("Airplane Mode")
            .tint(ColorRgba::rgb(52, 199, 89))
            .name("airplane")
            .on_change(move |next: bool| {
                c.set(c.get() + 1);
                checked.set(next);
            })
            .action(ToggleAction::on_invoke(move |_next: bool| {
                a.set(a.get() + 1);
            }))
            .nv_style(TypedStyle::new().width_px(56.0).height_px(28.0))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped_sw = Tooltip::builder()
            .content("Disable wireless radios")
            .open(true)
            .test_id("nsw-tip")
            .children(AnyView::new(native_sw))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped_sw = native_sw;

        let toggle_dis = nativeview_view::Node::new()
            .test_id("toggle-dis")
            .on_press(move |_| disabled.set(!disabled.peek()));

        let custom_sw = Switch::builder()
            .test_id("custom-sw")
            .checked(true)
            .label("Custom switch")
            .build();

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((wrapped_sw, toggle_dis, custom_sw)))
            .build()
    }

    let c_in = Rc::clone(&changes);
    let a_in = Rc::clone(&action_hits);
    let mut h = UiHarness::new(move || SwitchApp::builder().changes(c_in).action_hits(a_in).build());
    let sw_id = h.find("native-sw");
    let custom_id = h.find("custom-sw");

    {
        let store = h.surface.store();
        assert!(
            store.children(sw_id).is_empty(),
            "NativeSwitch must emit a LeafNode with zero shadow children"
        );
        assert!(
            !store.children(custom_id).is_empty(),
            "Switch must keep its custom track/thumb/label children"
        );
        let row = store
            .try_row::<ToggleTable>(sw_id)
            .expect("NativeSwitch must emit nv.toggle");
        assert!(!row.checked());
        assert!(!row.disabled());
        assert_eq!(row.label(), "Airplane Mode");
        assert_eq!(row.tint(), Some(Rgba::rgb(52, 199, 89)));
        assert!(store.has::<Haptic>(sw_id), "interactive NativeSwitch attaches haptics");
        assert_eq!(
            store.try_row::<Accessibility>(sw_id).and_then(|a| a.role()),
            Some(AriaRole::Switch)
        );
        assert_eq!(
            store.try_row::<Interaction>(sw_id).and_then(|i| i.tab_index()),
            None,
            "default NativeSwitch must not emit redundant explicit tab_index(Some(0))"
        );
        assert!(
            store
                .try_row::<Interaction>(sw_id)
                .is_some_and(|i| i.focusable())
        );
        let layout = store.try_row::<Layout>(sw_id).expect("nv_style forwarded");
        assert_eq!(layout.width(), Length::points(56.0));
        assert_eq!(layout.height(), Length::points(28.0));
        #[cfg(feature = "overlays")]
        assert_eq!(h.raw_str(sw_id, "ariaDescribedBy"), Some("nsw-tip-bubble"));
    }

    // Press, Space, and Enter toggle state; repeat keydown is ignored.
    h.press("native-sw");
    assert_eq!((changes.get(), action_hits.get()), (1, 1));
    assert!(h.surface.store().try_row::<ToggleTable>(sw_id).unwrap().checked());

    h.keydown("native-sw", " ", false);
    assert_eq!((changes.get(), action_hits.get()), (2, 2));
    assert!(!h.surface.store().try_row::<ToggleTable>(sw_id).unwrap().checked());

    h.keydown("native-sw", "Enter", false);
    assert_eq!((changes.get(), action_hits.get()), (3, 3));
    assert!(h.surface.store().try_row::<ToggleTable>(sw_id).unwrap().checked());

    // Repeat AND Shift-modified keydowns must NOT toggle NativeSwitch.
    let mut ignored_batch = EventBatchBuf::new();
    for (key, flags) in [
        (" ", nativeview_abi::EventFlags::from_modifiers(false, false, false, false, true)),
        ("Enter", nativeview_abi::EventFlags::from_modifiers(false, false, false, false, true)),
        (" ", nativeview_abi::EventFlags::from_modifiers(true, false, false, false, false)),
        ("Enter", nativeview_abi::EventFlags::from_modifiers(true, false, false, false, false)),
    ] {
        ignored_batch.push_key_down(
            nativeview_abi::SurfaceId::ROOT,
            sw_id,
            nativeview_abi::TimestampUs(999_999),
            key,
            "",
            flags,
            0,
        );
    }
    let _ = h.dispatch_events(ignored_batch.as_validated());
    assert_eq!(
        (changes.get(), action_hits.get()),
        (3, 3),
        "repeat and Shift-modified keydowns must not toggle NativeSwitch"
    );

    // Web SSR check: NativeSwitch -> `<input type="checkbox" role="switch" checked ...>` without
    // redundant `tabindex="0"`, while Switch stays `<div>` with its custom children.
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_toggle_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("<input"), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"checkbox\""), "{}", ssr.html);
    assert!(ssr.html.contains("role=\"switch\""), "{}", ssr.html);
    assert!(ssr.html.contains(" checked"), "{}", ssr.html);
    assert!(ssr.html.contains("name=\"airplane\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom switch<"), "{}", ssr.html);
    let input_open = ssr
        .html
        .split_once("<input ")
        .and_then(|(_, rest)| rest.split_once('>'))
        .map(|(attrs, _)| attrs)
        .expect("input opening tag");
    assert!(
        !input_open.contains("tabindex=\"0\""),
        "native <input> must not emit redundant tabindex=0: {input_open}"
    );
    assert!(
        !input_open.contains("style=\""),
        "tint must live in @layer nv-base class rule, not inline style: {input_open}"
    );
    let base_pos = ssr.style_css.find("@layer nv-base{").expect("nv-base toggle");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos, "{}", ssr.style_css);
    assert!(ssr.style_css[base_pos..struct_pos].contains("--nv-toggle-tint:#34c759;"));
    assert!(ssr.style_css[base_pos..struct_pos].contains(".nv-toggle{"));
    assert!(ssr.style_css[struct_pos..].contains("width:56px;height:28px;"));

    // Skia render check: ToggleSkiaSystem paints the checked green capsule for NativeSwitch.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_abi::SurfaceId;
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};

        let mut skia = SkiaBackend::new();
        nativeview_toggle_skia::register(skia.table_registry_mut());
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 200.0,
                height: 120.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(200, 120, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(200, 120);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        // Green tint track at left side of the 56x28 switch.
        let px = buf.get_rgb(12, 14).expect("pixel");
        assert!(px.1 > 160 && px.0 < 80, "Skia must paint green checked switch: {px:?}");
    }

    // Disabling drops Press/KeyDown listeners and blocks input.
    h.press("toggle-dis");
    {
        let store = h.surface.store();
        assert!(store.try_row::<ToggleTable>(sw_id).unwrap().disabled());
        let inter = store.try_row::<Interaction>(sw_id).unwrap();
        assert!(inter.disabled());
        assert!(!inter.listeners().contains(InteractionEvent::Press));
        assert!(!inter.listeners().contains(InteractionEvent::KeyDown));
    }
    let mut dis_batch = EventBatchBuf::new();
    h.push_press(&mut dis_batch, "native-sw");
    assert!(!h.dispatch_events(dis_batch.as_validated()));
    assert_eq!((changes.get(), action_hits.get()), (3, 3));
}

#[test]
fn progress_and_native_progress_render_cleanly_across_headless_web_ssr_and_skia() {
    let h = UiHarness::new(|| {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Progress(
                    test_id: "prog-det",
                    value: 60.0,
                    total: 100.0,
                    tint: ColorRgba::rgb(0, 122, 255),
                    accessibility_label: "Download progress",
                )
                NativeProgress(
                    test_id: "prog-indet",
                    indeterminate: true,
                    accessibility_label: "Syncing",
                    nv_style: TypedStyle::new().width_px(180.0).height_px(12.0),
                )
            }
        }
    });

    let det_id = h.find("prog-det");
    let indet_id = h.find("prog-indet");

    {
        let store = h.surface.store();
        assert!(store.children(det_id).is_empty(), "Progress must be a zero-child LeafNode");
        assert!(store.children(indet_id).is_empty(), "NativeProgress must be a zero-child LeafNode");
        assert!(
            store.try_row::<Visual>(det_id).is_none(),
            "unstyled Progress must not force a Visual row over native OS progress chrome"
        );
        let det = store.try_row::<ProgressTable>(det_id).expect("det row");
        assert_eq!(det.value(), 60.0);
        assert_eq!(det.total(), 100.0);
        assert!(!det.indeterminate());
        let indet = store.try_row::<ProgressTable>(indet_id).expect("indet row");
        assert!(indet.indeterminate());
        let indet_layout = store.try_row::<Layout>(indet_id).expect("nv_style forwarded");
        assert_eq!(indet_layout.width(), Length::points(180.0));
        assert_eq!(indet_layout.height(), Length::points(12.0));
    }

    // Web SSR check: both render `<progress>` with determinate value vs omitted value.
    let mut web = WebBackend::new();
    nativeview_progress_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert_eq!(ssr.html.matches("<progress").count(), 2, "{}", ssr.html);
    assert!(ssr.html.contains("max=\"100\" value=\"60\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Download progress\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-progress-indeterminate=\"1\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Syncing\""), "{}", ssr.html);
    let base_pos = ssr.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos, "{}", ssr.style_css);
    assert!(ssr.style_css.contains("--nv-progress-tint:#007aff;"), "{}", ssr.style_css);
    assert!(ssr.style_css[struct_pos..].contains("width:180px;height:12px;"));

    // Skia render check: ProgressSkiaSystem paints blue filled bar for determinate progress.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_abi::SurfaceId;
        use nativeview_backend_skia::{
            CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
        };
        use nativeview_engine::{StoreBackend, Viewport};
        use nativeview_store::NvTable;

        let mut skia = SkiaBackend::new();
        nativeview_progress_skia::register(skia.table_registry_mut());
        skia.register_measure_hook(
            ProgressTable::slot(),
            std::sync::Arc::new(nativeview_progress::ProgressMeasureHook),
        );
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 200.0,
                height: 80.0,
                scale_factor: 1.0,
            },
        );
        skia.commit(h.surface.store(), h.surface.last_changes())
            .expect("skia commit");
        let mut surf = CpuSkiaSurface::new_with_scale(200, 80, 1.0).expect("cpu surface");
        let (scene, registry) = skia.scene_paint_parts();
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::BLACK,
            Some((h.surface.store(), registry)),
        )
        .expect("skia render");
        let mut buf = PixelBuffer::new(200, 80);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let filled = buf.get_rgb(50, 4).expect("filled pixel");
        let track = buf.get_rgb(170, 4).expect("track pixel");
        assert!(filled.2 > 200, "determinate bar filled blue on left: {filled:?}");
        assert!(track.2 < 100, "determinate bar unfilled track on right: {track:?}");
    }
}

#[test]
fn native_switch_form_draft_restores_both_callbacks_and_omits_disabled_value() {
    use std::cell::RefCell;

    use nativeview_ui::{
        Form, FormController, FormDraftStorage, MemoryFormDraftStorage, encode_form_draft,
    };

    let restored_log: Rc<RefCell<Vec<(&'static str, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted: Rc<RefCell<Option<std::collections::BTreeMap<String, String>>>> =
        Rc::new(RefCell::new(None));

    let log_in = Rc::clone(&restored_log);
    let sub_in = Rc::clone(&submitted);
    let mut h = UiHarness::new(move || {
        let alerts = LocalSignal::new(false);
        let locked = LocalSignal::new(true);
        let ctrl = LocalSignal::new({
            let mut storage = MemoryFormDraftStorage::new();
            let fields = [("alerts".to_owned(), "on".to_owned())].into_iter().collect();
            let bytes = encode_form_draft(&fields).expect("encode draft");
            storage.save_draft("nsw-draft", &bytes).expect("save draft");
            let mut c = FormController::with_persistence("nsw-draft", storage);
            assert!(c.restore_draft());
            c
        });
        let l1 = Rc::clone(&log_in);
        let l2 = Rc::clone(&log_in);
        let s1 = Rc::clone(&sub_in);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(
                    test_id: "nsw-form",
                    controller: ctrl,
                    on_submit: move |payload: nativeview_ui::FormSubmitPayload| {
                        *s1.borrow_mut() = Some(payload.values);
                    },
                ) {
                    NativeSwitch(
                        test_id: "nsw-alerts",
                        name: "alerts",
                        checked: alerts,
                        on_change: move |v: bool| {
                            l1.borrow_mut().push(("on_change", v));
                            alerts.set(v);
                        },
                        action: ToggleAction::on_invoke(move |v: bool| {
                            l2.borrow_mut().push(("action", v));
                        }),
                    )
                    NativeSwitch(
                        test_id: "nsw-locked",
                        name: "locked",
                        checked: locked,
                        disabled: true,
                    )
                    nativeview_ui::FormSubmitButton(test_id: "nsw-submit") {
                        "Save"
                    }
                }
            }
        }
    });

    // Effects queued during initial mount run on next render cycle.
    h.render();
    assert_eq!(
        *restored_log.borrow(),
        vec![("on_change", true), ("action", true)],
        "draft restore must invoke both on_change and action_invoke"
    );

    h.press("nsw-submit");
    let vals = submitted
        .borrow()
        .clone()
        .expect("FormSubmitButton must deliver FormSubmitPayload");
    assert_eq!(vals.get("alerts").map(String::as_str), Some("on"));
    assert_eq!(
        vals.get("locked").map(String::as_str).unwrap_or(""),
        "",
        "disabled NativeSwitch must not submit a checked value: {vals:?}"
    );
}
