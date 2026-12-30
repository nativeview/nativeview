//! End-to-end tests for [`PinInput`] / [`OtpInput`], [`PinInputGroupSpec`], [`PinInputRecipe`]
//! (including zero-allocation `CountingAlloc` and border-width invariance guards), and
//! [`IconSource::from_filled_paths`], and [`IconSource::from_stroked_paths`].

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_reactive::LocalSignal;
use nativeview_store::{NodeId, NodeStore};
use nativeview_style::{SlotRecipe, StyleEnv};
use nativeview_svg::Svg;
use nativeview_svg_web::SvgWebSystem;
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRelations, AriaRole, DebugId, Interaction, TextContent,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_ui::{
    Icon, IconSize, IconSource, OtpInput, PinInput, PinInputGroupSpec, PinInputRecipe,
    PinInputRecipeProps, PinInputSize, PinInputStatus, PinInputVariant, RecipeTheme, Theme,
    ThemeProvider,
};
use nativeview_view::{view, ReactiveSurface};

fn collect_texts_under(store: &NodeStore, root: NodeId) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if store.try_row::<Accessibility>(id).is_some_and(|a| a.hidden()) {
            continue;
        }
        if let Some(t) = store.try_row::<TextContent>(id)
            && !t.text().is_empty()
        {
            out.push(t.text().to_owned());
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn count_nodes_with_slot(store: &NodeStore, root: NodeId, slot: &str) -> usize {
    let mut count = 0usize;
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == slot)
        {
            count += 1;
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    count
}

fn find_status_text(store: &NodeStore) -> String {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(a) = store.try_row::<Accessibility>(id)
            && a.role() == Some(AriaRole::Status)
        {
            return collect_texts_under(store, id).concat();
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    String::new()
}

#[test]
fn group_spec_resolve_ranges_covers_every_edge_case() {
    assert_eq!(PinInputGroupSpec::None.resolve_ranges(0), vec![]);
    assert_eq!(PinInputGroupSpec::Uniform(3).resolve_ranges(0), vec![]);
    assert_eq!(PinInputGroupSpec::Custom(&[3, 3]).resolve_ranges(0), vec![]);

    assert_eq!(PinInputGroupSpec::None.resolve_ranges(6), vec![(0, 6)]);
    assert_eq!(PinInputGroupSpec::Uniform(0).resolve_ranges(6), vec![(0, 6)]);
    assert_eq!(
        PinInputGroupSpec::Uniform(3).resolve_ranges(6),
        vec![(0, 3), (3, 6)]
    );
    assert_eq!(
        PinInputGroupSpec::Uniform(3).resolve_ranges(5),
        vec![(0, 3), (3, 5)]
    );
    assert_eq!(
        PinInputGroupSpec::Uniform(usize::MAX).resolve_ranges(4),
        vec![(0, 4)]
    );

    assert_eq!(
        PinInputGroupSpec::Custom(&[3, 3]).resolve_ranges(6),
        vec![(0, 3), (3, 6)]
    );
    assert_eq!(
        PinInputGroupSpec::Custom(&[2, 2, 2]).resolve_ranges(6),
        vec![(0, 2), (2, 4), (4, 6)]
    );
    assert_eq!(
        PinInputGroupSpec::Custom(&[4, 4]).resolve_ranges(6),
        vec![(0, 4), (4, 6)]
    );
    assert_eq!(
        PinInputGroupSpec::Custom(&[10]).resolve_ranges(4),
        vec![(0, 4)]
    );
    assert_eq!(
        PinInputGroupSpec::Custom(&[2]).resolve_ranges(6),
        vec![(0, 2), (2, 6)]
    );
    assert_eq!(
        PinInputGroupSpec::Custom(&[0, 3, 0, 3]).resolve_ranges(6),
        vec![(0, 3), (3, 6)]
    );
    assert_eq!(PinInputGroupSpec::Custom(&[]).resolve_ranges(4), vec![(0, 4)]);
}

#[test]
fn pin_input_mounts_boxes_grouped_pills_and_otp_alias() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                PinInput(
                    test_id: "boxes",
                    length: 6,
                    groups: PinInputGroupSpec::Uniform(3),
                    variant: PinInputVariant::Boxes,
                    size: PinInputSize::Md,
                )
                PinInput(
                    test_id: "pills",
                    length: 6,
                    groups: PinInputGroupSpec::Custom(&[2, 2, 2]),
                    variant: PinInputVariant::GroupedPills,
                    size: PinInputSize::Lg,
                )
                OtpInput(
                    test_id: "alias",
                    length: 4,
                    variant: PinInputVariant::Boxes,
                    size: PinInputSize::Sm,
                )
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let store = surface.store();

    // Boxes with Uniform(3): 2 groups, 1 separator, 6 slots, 1 backing input.
    assert!(store.find_by_test_id("boxes").is_some());
    assert!(store.find_by_test_id("boxes-input").is_some());
    assert!(store.find_by_test_id("boxes-group-0").is_some());
    assert!(store.find_by_test_id("boxes-group-1").is_some());
    assert!(store.find_by_test_id("boxes-separator-1").is_some());
    for i in 0..6 {
        let slot = store
            .find_by_test_id(&format!("boxes-slot-{i}"))
            .expect("box slot");
        assert_eq!(collect_texts_under(store, slot), vec!["0"]);
    }

    // GroupedPills with Custom(&[2, 2, 2]): 3 groups, 0 separators, 6 slots.
    assert!(store.find_by_test_id("pills-group-0").is_some());
    assert!(store.find_by_test_id("pills-group-1").is_some());
    assert!(store.find_by_test_id("pills-group-2").is_some());
    assert!(store.find_by_test_id("pills-separator-1").is_none());
    for i in 0..6 {
        assert!(store.find_by_test_id(&format!("pills-slot-{i}")).is_some());
    }

    // OtpInput alias mounts 4 slots and backing input.
    assert!(store.find_by_test_id("alias-input").is_some());
    for i in 0..4 {
        assert!(store.find_by_test_id(&format!("alias-slot-{i}")).is_some());
    }

    // Exercise default rolling=true typing + paste on GroupedPills.
    let pills_input = store.get_by_test_id("pills-input").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SurfaceId::ROOT, pills_input, TimestampUs(1));
    batch.push_text_change(SurfaceId::ROOT, pills_input, TimestampUs(2), "731942");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<TextInputTable>(pills_input)
            .unwrap()
            .value(),
        "731942"
    );
}

#[test]
fn pin_input_typing_paste_backspace_status_transitions_and_controlled_reset() {
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_cb = Rc::clone(&changes);
    let completed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let completed_cb = Rc::clone(&completed);
    let focus_hits = Rc::new(Cell::new(0u32));
    let blur_hits = Rc::new(Cell::new(0u32));
    let f_cb = Rc::clone(&focus_hits);
    let b_cb = Rc::clone(&blur_hits);
    let status_cell: Rc<Cell<Option<LocalSignal<PinInputStatus>>>> = Rc::new(Cell::new(None));
    let status_cap = Rc::clone(&status_cell);
    let value_cell: Rc<Cell<Option<LocalSignal<String>>>> = Rc::new(Cell::new(None));
    let value_cap = Rc::clone(&value_cell);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let status = LocalSignal::new(PinInputStatus::Idle);
        let value = LocalSignal::new(String::new());
        status_cap.set(Some(status));
        value_cap.set(Some(value));
        let ch = Rc::clone(&changes_cb);
        let comp = Rc::clone(&completed_cb);
        let fc = Rc::clone(&f_cb);
        let bc = Rc::clone(&b_cb);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                PinInput(
                    test_id: "otp",
                    length: 6,
                    groups: PinInputGroupSpec::Uniform(3),
                    variant: PinInputVariant::GroupedPills,
                    rolling: false,
                    value: move || Some(value.get()),
                    status: status,
                    on_value_change: move |v: String| {
                        ch.borrow_mut().push(v.clone());
                        value.set(v);
                    },
                    on_complete: move |code: String| comp.borrow_mut().push(code),
                    on_focus: move |()| fc.set(fc.get() + 1),
                    on_blur: move |()| bc.set(bc.get() + 1),
                )
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let status_sig = status_cell.get().expect("status signal");
    let value_sig = value_cell.get().expect("value signal");
    let input_node = surface.store().get_by_test_id("otp-input").unwrap();
    let group0 = surface.store().get_by_test_id("otp-group-0").unwrap();
    let group1 = surface.store().get_by_test_id("otp-group-1").unwrap();

    // Unfocused: no focus ring mounted.
    assert_eq!(count_nodes_with_slot(surface.store(), group0, "pin-input-focus-ring"), 0);
    assert_eq!(count_nodes_with_slot(surface.store(), group1, "pin-input-focus-ring"), 0);

    // Focus -> group 0 owns the gliding focus ring.
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SurfaceId::ROOT, input_node, TimestampUs(1));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(focus_hits.get(), 1);
    assert_eq!(count_nodes_with_slot(surface.store(), group0, "pin-input-focus-ring"), 1);
    assert_eq!(count_nodes_with_slot(surface.store(), group1, "pin-input-focus-ring"), 0);

    // Type '0' over placeholder '0' -> recorded as real value "0".
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(2), "0");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(changes.borrow().as_slice(), &["0"]);

    // Type 2 more digits ("048") -> active index advances to 3, gliding focus ring to group 1.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(3), "048");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(count_nodes_with_slot(surface.store(), group0, "pin-input-focus-ring"), 0);
    assert_eq!(count_nodes_with_slot(surface.store(), group1, "pin-input-focus-ring"), 1);

    // Paste full dashed code "482-910" -> fills all 6 slots and fires on_complete once.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(4), "482-910");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(completed.borrow().as_slice(), &["482910"]);
    for (i, ch) in ['4', '8', '2', '9', '1', '0'].iter().enumerate() {
        let slot = surface.store().get_by_test_id(&format!("otp-slot-{i}")).unwrap();
        assert_eq!(collect_texts_under(surface.store(), slot), vec![ch.to_string()]);
    }

    // Backspace deletes slot 5 cleanly.
    batch.clear();
    batch.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input_node,
        TimestampUs(5),
        "Backspace",
    ));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert_eq!(changes.borrow().last().map(String::as_str), Some("48291"));

    // Status: Verifying -> aria-busy=true, live status announces "Verifying code", ring hides.
    surface.run_in_runtime(|| status_sig.set(PinInputStatus::Verifying));
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert!(surface.store().try_row::<Accessibility>(input_node).unwrap().busy());
    assert_eq!(find_status_text(surface.store()), "Verifying code");
    assert_eq!(count_nodes_with_slot(surface.store(), group1, "pin-input-focus-ring"), 0);

    // Status: Error -> aria-invalid=true.
    surface.run_in_runtime(|| status_sig.set(PinInputStatus::Error));
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert!(surface.store().try_row::<Accessibility>(input_node).unwrap().invalid());

    // Status: Success -> live status announces "Code verified" and both pill groups show badges.
    surface.run_in_runtime(|| status_sig.set(PinInputStatus::Success));
    surface.commit_to(FrameId(9), &mut headless).unwrap();
    assert_eq!(find_status_text(surface.store()), "Code verified");
    assert_eq!(count_nodes_with_slot(surface.store(), group0, "pin-input-success-badge"), 1);
    assert_eq!(count_nodes_with_slot(surface.store(), group1, "pin-input-success-badge"), 1);

    // Controlled reset to "" clears all slots without echoing on_value_change.
    let prior_change_count = changes.borrow().len();
    surface.run_in_runtime(|| value_sig.set(String::new()));
    surface.commit_to(FrameId(10), &mut headless).unwrap();
    assert_eq!(changes.borrow().len(), prior_change_count);
    assert_eq!(
        surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
        ""
    );

    // Blur fires on_blur.
    batch.clear();
    batch.push_blur(SurfaceId::ROOT, input_node, TimestampUs(6));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(11), &mut headless).unwrap();
    assert_eq!(blur_hits.get(), 1);
}

#[test]
fn pin_input_disabled_read_only_and_aria_label_helper_error_linkage() {
    let error_cell: Rc<Cell<Option<LocalSignal<Option<String>>>>> = Rc::new(Cell::new(None));
    let error_cap = Rc::clone(&error_cell);
    let ro_changes = Rc::new(Cell::new(0u32));
    let ro_cb = Rc::clone(&ro_changes);
    let dis_changes = Rc::new(Cell::new(0u32));
    let dis_cb = Rc::clone(&dis_changes);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let err = LocalSignal::new(None::<String>);
        error_cap.set(Some(err));
        let roc = Rc::clone(&ro_cb);
        let disc = Rc::clone(&dis_cb);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                PinInput(
                    id: "verify-code",
                    test_id: "verify-code",
                    length: 4,
                    label: "Verification code",
                    helper_text: "Enter the 4-digit code sent via SMS",
                    error: move || err.get(),
                )
                PinInput(
                    test_id: "ro-pin",
                    length: 4,
                    default_value: "1234",
                    read_only: true,
                    on_value_change: move |_v: String| roc.set(roc.get() + 1),
                )
                PinInput(
                    test_id: "dis-pin",
                    length: 4,
                    disabled: true,
                    on_value_change: move |_v: String| disc.set(disc.get() + 1),
                )
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let err_sig = error_cell.get().expect("error signal");

    let input_node = surface.store().get_by_test_id("verify-code-input").unwrap();
    let a11y = surface.store().try_row::<Accessibility>(input_node).unwrap();
    assert!(!a11y.invalid());
    let rel = surface
        .store()
        .resource::<AriaRelations>(a11y.relations())
        .unwrap();
    assert_eq!(rel.labelled_by(), "verify-code-label");
    assert_eq!(rel.described_by(), "verify-code-helper");

    // Flipping error switches aria-describedby to error alert and sets aria-invalid.
    surface.run_in_runtime(|| err_sig.set(Some("Code expired".to_owned())));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let a11y = surface.store().try_row::<Accessibility>(input_node).unwrap();
    assert!(a11y.invalid());
    let rel = surface
        .store()
        .resource::<AriaRelations>(a11y.relations())
        .unwrap();
    assert_eq!(rel.described_by(), "verify-code-error");
    let err_node = surface.store().get_by_test_id("verify-code-error").unwrap();
    let err_a11y = surface.store().try_row::<Accessibility>(err_node).unwrap();
    assert_eq!(err_a11y.role(), Some(AriaRole::Status));
    assert_eq!(err_a11y.live(), Some(AriaLive::Polite));

    // Read-only ignores text changes and Backspace.
    let ro_input = surface.store().get_by_test_id("ro-pin-input").unwrap();
    assert!(surface.store().try_row::<Accessibility>(ro_input).unwrap().read_only());
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(SurfaceId::ROOT, ro_input, TimestampUs(1), "9999");
    batch.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        ro_input,
        TimestampUs(2),
        "Backspace",
    ));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(ro_changes.get(), 0);
    assert_eq!(
        surface.store().try_row::<TextInputTable>(ro_input).unwrap().value(),
        "1234"
    );

    // Disabled is non-focusable and ignores input.
    let dis_input = surface.store().get_by_test_id("dis-pin-input").unwrap();
    let dis_inter = surface.store().try_row::<Interaction>(dis_input).unwrap();
    assert!(!dis_inter.focusable());
    assert!(dis_inter.disabled());
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, dis_input, TimestampUs(3), "1234");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(dis_changes.get(), 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn pin_input_recipe_resolve_slots_is_zero_alloc_and_border_width_invariant() {
    // Positive control verifying CountingAlloc catches allocations on this thread.
    let (probe, probe_allocs) = count_allocs(|| black_box(Box::new(7u8)));
    drop(probe);
    assert!(probe_allocs >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let rt = RecipeTheme::default();
    let tv = Theme::LIGHT.to_theme_values();
    let env = StyleEnv::default();

    // Warm static `OnceLock`s once before measuring steady-state allocations.
    for variant in [PinInputVariant::Boxes, PinInputVariant::GroupedPills] {
        for size in [PinInputSize::Sm, PinInputSize::Md, PinInputSize::Lg] {
            for invalid in [false, true] {
                for success in [false, true] {
                    for disabled in [false, true] {
                        let props = PinInputRecipeProps { variant, size, invalid, success, disabled };
                        black_box((PinInputRecipe.resolve_slots(&props), rt.resolve_pin_input(&props)));
                    }
                }
            }
        }
    }

    let (count, allocs) = count_allocs(|| {
        let mut resolved = 0usize;
        for variant in [PinInputVariant::Boxes, PinInputVariant::GroupedPills] {
            for size in [PinInputSize::Sm, PinInputSize::Md, PinInputSize::Lg] {
                for invalid in [false, true] {
                    for success in [false, true] {
                        for disabled in [false, true] {
                            let props = PinInputRecipeProps {
                                variant,
                                size,
                                invalid,
                                success,
                                disabled,
                            };
                            let direct = PinInputRecipe.resolve_slots(&props);
                            let themed = rt.resolve_pin_input(&props);
                            black_box((&direct, &themed));
                            resolved += 1;
                        }
                    }
                }
            }
        }
        resolved
    });
    assert_eq!(count, 48);
    assert_eq!(
        allocs, 0,
        "PinInputRecipe::resolve_slots across all 48 combinations allocated {allocs} times"
    );

    // [INV:ui-state-invariant-border-width]: border width must not shift across invalid/success/disabled.
    for variant in [PinInputVariant::Boxes, PinInputVariant::GroupedPills] {
        let base_slots = PinInputRecipe.resolve_slots(&PinInputRecipeProps {
            variant,
            ..PinInputRecipeProps::default()
        });
        let base_group_bw = base_slots.group.resolve(&tv, &env).style().border_width;
        let base_slot_bw = base_slots.slot.resolve(&tv, &env).style().border_width;
        for invalid in [false, true] {
            for success in [false, true] {
                for disabled in [false, true] {
                    let s = PinInputRecipe.resolve_slots(&PinInputRecipeProps {
                        variant,
                        size: PinInputSize::Md,
                        invalid,
                        success,
                        disabled,
                    });
                    assert_eq!(
                        s.group.resolve(&tv, &env).style().border_width,
                        base_group_bw,
                        "group border width shifted for {variant:?} invalid={invalid} success={success} disabled={disabled}"
                    );
                    assert_eq!(
                        s.slot.resolve(&tv, &env).style().border_width,
                        base_slot_bw,
                        "slot border width shifted for {variant:?} invalid={invalid} success={success} disabled={disabled}"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "icons")]
#[test]
fn icon_source_from_filled_and_stroked_paths_preserve_multicolor_and_reject_invalid() {
    let src = IconSource::from_filled_paths(
        48.0,
        48.0,
        &[
            ("M43 6L5 21.5L20.5 27.5Z", ColorRgba::rgb(0x93, 0xD5, 0xFF)),
            ("M43 6L20.5 27.5L33.5 41Z", ColorRgba::rgb(0x38, 0xBD, 0xF8)),
            ("M20.5 27.5L21.5 38.5L26.8 34Z", ColorRgba::rgb(0x0E, 0xA5, 0xE9)),
        ],
    )
    .expect("valid multicolor filled paths");
    assert!(matches!(
        src,
        IconSource::Picture {
            mirror_rtl: false,
            ..
        }
    ));

    let stroked = IconSource::from_stroked_paths(24.0, 24.0, 2.75, &["M5 13l4 4L19 7"]);
    assert!(matches!(
        stroked,
        IconSource::Picture {
            mirror_rtl: false,
            ..
        }
    ));

    // Invalid inputs return None cleanly.
    assert!(IconSource::from_filled_paths(24.0, 24.0, &[]).is_none());
    assert!(IconSource::from_filled_paths(0.0, 24.0, &[("M0 0L4 4", ColorRgba::BLACK)]).is_none());
    assert!(IconSource::from_filled_paths(f32::NAN, 24.0, &[("M0 0L4 4", ColorRgba::BLACK)]).is_none());
    assert!(IconSource::from_filled_paths(24.0, 24.0, &[("not a path", ColorRgba::BLACK)]).is_none());

    // Rendering via Icon without tint preserves explicit multicolor fills verbatim in Web SSR.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let icon_src = src.clone();
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Icon(icon: icon_src, size: IconSize::Lg, label: "Multicolor badge")
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let store = surface.store();
    let mut svg_node = None;
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store.try_row::<Svg>(id).is_some() {
            svg_node = Some(id);
            break;
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    let node = svg_node.expect("Icon LeafNode with Svg row");
    assert!(store.try_row::<Svg>(node).unwrap().tint().is_none());

    let mut web = WebBackend::new();
    web.register_table_system(SvgWebSystem);
    let ssr = web.render_ssr(store);
    for color in ["#93d5ff", "#38bdf8", "#0ea5e9"] {
        let is_there = ssr
            .html
            .as_bytes()
            .windows(color.len())
            .any(|part| part.eq_ignore_ascii_case(color.as_bytes()));
        assert!(is_there, "missing {color} in SSR: {}", ssr.html);
    }
}
