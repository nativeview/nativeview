//! Behavioral, event-sequence, `Resize`, dynamic-type `TextScale`, physical RTL badge geometry,
//! `field::Root` decoupled single-live-region ARIA + normal-motion intrinsic resize stability,
//! `CollapseCard` state-retention + focus handoff, `PullToRefresh` `Visual::overflow_y` nested
//! scroll + `PointerKey` multi-touch + deferred-release/`LostPointerCapture` reconciliation + real
//! `PullToRefreshState` armed/reversing/mid-list release + ABI NaN rejection + Undo,
//! `blur_swap_keyed` rapid `A -> B -> A` interruption + unconditional exit settlement,
//! `ReducedMotion` config-less morph snap + real editable input focus/inertness, and strict
//! 0-alloc `CountingAlloc` tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NvEvent,
    PointerEventInput, ScrollEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};
use nativeview_i18n::{CalendarDate, LocaleId};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{
    Locale, PointerKind, ReducedMotion, TextScale, TraitOverrides, TraitStore,
};
use nativeview_primitives::field;
use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRelations, AriaRole, DebugId, Interaction, Layout, Overflow,
    TextContent, Visual,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::measure_allocs;
use nativeview_ui::components::craft::pull_to_refresh::resolve_pull_release_delta;
#[cfg(not(feature = "text-input"))]
use nativeview_ui::components::interactive::InteractionProps;
use nativeview_ui::{
    blur_swap_keyed, parse_natural_calendar_date, text_box_trim_for_type_style, use_cursor_policy,
    use_morph_input_focus, use_morph_input_inert, use_scroll_landmark, BadgeCorner, BadgePlacement,
    BlurSwap, BlurSwapSample, ButtonToInputConfig, ButtonToInputMorph, ButtonToInputState,
    CapTrimText, CollapseCard, ComposerEnterHint, ComposerEnterMode, ControlCursorRole,
    CursorPolicy, CursorPolicyProvider, ErrorLivePoliteness, ErrorMessage, ErrorPlacement,
    HexColorChip, HexColorInlineText, IconShapeKind, LogoDimensions, LogoOpticalItem,
    LogoOpticalRow, MiddleTruncate, MorphFrame, NaturalDatePreviewChip, OpticalIconFrame,
    PasteUrlPreviewCard, ProgressiveBlurConfig, ProgressiveBlurEdge, PullDecision, PullPhase,
    PullToRefresh, PullToRefreshConfig, PullToRefreshState, ScrollLandmark, ScrollLandmarkConfig,
    TextBoxTrimMode, Theme, ThemeProvider,
};
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitProvider, TraitScope};

nativeview_test_support::install_counting_allocator!();

fn find_by_slot(store: &NodeStore, slot: &str) -> Option<NodeId> {
    store.live_nodes().find(|&id| store.try_row::<DebugId>(id).is_some_and(|d| d.slot() == slot))
}

const CAPTURED_FLAGS: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

#[allow(clippy::too_many_arguments)]
fn push_ptr_btn(
    evs: &mut EventBatchBuf, node: NodeId, ts: u64, event: InteractionEvent,
    x: f32, y: f32, pointer_id: u32, pointer_type: u8, buttons: u16, flags: EventFlags,
) {
    evs.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT, node, timestamp: TimestampUs(ts), event, x, y, pointer_id,
        buttons, pointer_type, primary: true, flags, norm: None,
    });
}

#[allow(clippy::too_many_arguments)]
fn push_ptr(
    evs: &mut EventBatchBuf, node: NodeId, ts: u64, event: InteractionEvent,
    x: f32, y: f32, pointer_id: u32, pointer_type: u8,
) {
    let buttons = u16::from(!matches!(
        event,
        InteractionEvent::PointerUp | InteractionEvent::PointerCancel | InteractionEvent::PointerLeave
    ));
    push_ptr_btn(evs, node, ts, event, x, y, pointer_id, pointer_type, buttons, EventFlags::EMPTY);
}

fn push_scroll(evs: &mut EventBatchBuf, node: NodeId, ts: u64, y: f32) {
    evs.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node, timestamp: TimestampUs(ts),
        x: 0.0, y, content_width: 400.0, content_height: 1200.0,
    });
}

fn push_key(
    evs: &mut EventBatchBuf, node: NodeId, ts: u64,
    key: &'static str, code: &'static str, flags: EventFlags, key_code: u32,
) {
    evs.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT, node, timestamp: TimestampUs(ts), key, code, flags, key_code,
    });
}

fn drain_caps(surface: &mut ReactiveSurface) -> Vec<PointerCaptureRequest> {
    let mut caps = Vec::new();
    surface.drain_pointer_capture_requests(&mut |r| caps.push(r));
    caps
}

#[test]
fn middle_truncate_caps_to_viewport_dynamic_type_and_copies_full_on_focused_target() {
    let full = "/Users/Shared/workspace/native-view-engine/packages/framework/ui/src/components/craft/truncate.rs";
    let copied: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let copied_cb = Rc::clone(&copied);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let c = Rc::clone(&copied_cb);
        ThemeProvider::builder().theme(Theme::DARK).children(AnyView::new(
            MiddleTruncate::builder()
                .text(full).max_width_px(500.0).max_graphemes(120).tail_graphemes(11)
                .monospace(true).show_tooltip(false)
                .on_copy(Callback::new(move |s| *c.borrow_mut() = Some(s)))
                .test_id("mt-path").build(),
        )).build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    let node = surface.store().find_by_test_id("mt-path").unwrap();
    let inter = surface.store().try_row::<Interaction>(node).unwrap();
    assert!(inter.focusable() && inter.tab_index() == Some(0));

    let mut evs = EventBatchBuf::new();
    evs.push_resize(SurfaceId::ROOT, node, TimestampUs(10), 180.0, 20.0);
    let _ = surface.dispatch_events(evs.as_validated());
    surface.commit_to(FrameId(2), &mut backend).unwrap();

    let a11y1 = surface.store().try_row::<Accessibility>(node).unwrap();
    assert_eq!((a11y1.label(), a11y1.hint()), (full, full));
    let vis_node = find_by_slot(surface.store(), "middle-truncate-visual").unwrap();
    let vis_str = surface.store().try_row::<TextContent>(vis_node).unwrap().text();
    assert!(vis_str.contains('…') && vis_str.ends_with("truncate.rs"), "got `{vis_str}`");

    let mut copy_evs = EventBatchBuf::new();
    push_key(&mut copy_evs, node, 20, "c", "KeyC", EventFlags::MOD_META, 67);
    let _ = surface.dispatch_events(copy_evs.as_validated());
    assert_eq!(copied.borrow().as_deref(), Some(full));

    // Dynamic-type regression: fixed max_width_px re-measures on TextScale 1.0 -> 2.0 with ZERO Resize event.
    let short_path = "src/craft/truncate.rs";
    let traits = ReactiveTraitStore::new_root(TraitStore::new());
    let traits_root = traits.clone();
    let mut dt_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            traits_root,
            ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
                MiddleTruncate::builder()
                    .text(short_path).max_width_px(190.0).max_graphemes(64).tail_graphemes(11)
                    .monospace(true).show_tooltip(false).test_id("mt-dt").build(),
            )).build(),
        )
    });
    let mut dt_backend = HeadlessBackend::new();
    dt_surface.commit_to(FrameId(1), &mut dt_backend).unwrap();
    let dt_vis = find_by_slot(dt_surface.store(), "middle-truncate-visual").unwrap();
    assert_eq!(dt_surface.store().try_row::<TextContent>(dt_vis).unwrap().text(), short_path);

    let _ = dt_surface.in_root_scope(|| traits.set::<TextScale>(2.0));
    dt_surface.commit_to(FrameId(2), &mut dt_backend).unwrap();
    let scaled_txt = dt_surface.store().try_row::<TextContent>(dt_vis).unwrap().text();
    assert!(scaled_txt.contains('…') && scaled_txt.ends_with("truncate.rs"), "got `{scaled_txt}`");
}

#[test]
fn error_message_decouples_described_by_normal_and_reduced_motion_reveal() {
    let invalid_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let invalid_cap = Rc::clone(&invalid_slot);

    let mut morph_st = ButtonToInputState::new(ButtonToInputConfig::default());
    morph_st.open();
    let mid_expanding = morph_st.tick(90.0, false);

    let mut zero_st = ButtonToInputState::new(ButtonToInputConfig {
        collapsed_width_px: 0.0, expanded_width_px: 200.0, ..Default::default()
    });
    zero_st.open();
    zero_st.close();
    assert_eq!(zero_st.frame(false).snapped_for_reduced_motion(None).width_px, 0.0);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let invalid = Signal::new(true);
        invalid_cap.set(Some(invalid));
        TraitScope::new(
            TraitOverrides::new().with::<ReducedMotion>(true),
            AnyView::new(ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
                Node::new()
                    .child(field::Root::builder().invalid(invalid).children(AnyView::new(
                        Node::new()
                            .child(field::Control::builder().test_id("email-ctrl").children(AnyView::new(Text("input"))).build())
                            .child(ErrorMessage::builder()
                                .what("Email address is invalid").why("Missing @ domain")
                                .next_action("Enter an address like ada@nativeview.org.")
                                .politeness(ErrorLivePoliteness::Polite).placement(ErrorPlacement::Below)
                                .reveal_progress(0.25).visible(invalid).test_id("email-err").build()),
                    )).build())
                    .child(ProgressiveBlurEdge::builder().config(ProgressiveBlurConfig::default()).scroll_velocity_px_s(2000.0).test_id("rm-prog-blur").build())
                    .child(ButtonToInputMorph::builder().trigger_label("Search").frame(mid_expanding).input(ChildrenFn::new(|| AnyView::new(Text("Query")))).test_id("rm-morph").build()),
            )).build()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    let ctrl = surface.store().find_by_test_id("email-ctrl").unwrap();
    let err = surface.store().find_by_test_id("email-err").unwrap();
    let intrinsic = find_by_slot(surface.store(), "error-message-intrinsic").unwrap();
    assert_eq!(surface.store().try_row::<Layout>(intrinsic).unwrap().flex_shrink(), 0.0);

    let a11y = surface.store().try_row::<Accessibility>(err).unwrap();
    assert_eq!((a11y.role(), a11y.live()), (Some(AriaRole::Status), Some(AriaLive::Polite)));
    let rel_on = surface.store().try_row::<Accessibility>(ctrl).unwrap().relations();
    let desc_on = surface.store().resource::<AriaRelations>(rel_on).map(|r| r.described_by().to_owned()).unwrap_or_default();
    assert!(desc_on.contains("error"), "expected positive aria-describedby link, got `{desc_on}`");
    assert_eq!(surface.store().live_nodes().filter(|&id| surface.store().try_row::<Accessibility>(id).is_some_and(|a| a.live().is_some())).count(), 1);
    assert!((surface.store().try_row::<Visual>(err).unwrap().opacity() - 1.0).abs() < 1e-4);
    assert!((surface.store().try_row::<Visual>(surface.store().find_by_test_id("rm-prog-blur").unwrap()).unwrap().opacity() - 1.0).abs() < 1e-4);
    assert_eq!(surface.store().try_row::<Layout>(surface.store().find_by_test_id("rm-morph").unwrap()).unwrap().width(), Length::points(280.0));

    let invalid_sig = invalid_slot.get().unwrap();
    surface.run_in_runtime(|| invalid_sig.set(false));
    surface.commit_to(FrameId(2), &mut backend).unwrap();
    let rel_off = surface.store().try_row::<Accessibility>(ctrl).unwrap().relations();
    let desc_off = surface.store().resource::<AriaRelations>(rel_off).map(|r| r.described_by().to_owned()).unwrap_or_default();
    assert!(!desc_off.contains("error"));

    // Normal-motion (ReducedMotion = false) reveal-height stability across progress steps & outer resizes.
    let prog_slot: Rc<Cell<Option<Signal<f32>>>> = Rc::new(Cell::new(None));
    let prog_cap = Rc::clone(&prog_slot);
    let mut nm_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let p = Signal::new(0.25f32);
        prog_cap.set(Some(p));
        TraitScope::new(
            TraitOverrides::new().with::<ReducedMotion>(false),
            AnyView::new(ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
                ErrorMessage::builder()
                    .what("Token expired").why("Session timed out").next_action("Sign in again.")
                    .reveal_progress(p).visible(true).test_id("nm-err").build(),
            )).build()),
        )
    });
    let mut nm_backend = HeadlessBackend::new();
    nm_surface.commit_to(FrameId(1), &mut nm_backend).unwrap();
    let nm_err = nm_surface.store().find_by_test_id("nm-err").unwrap();
    let nm_intr = find_by_slot(nm_surface.store(), "error-message-intrinsic").unwrap();
    let mut evs = EventBatchBuf::new();
    evs.push_resize(SurfaceId::ROOT, nm_intr, TimestampUs(1), 320.0, 48.0);
    evs.push_resize(SurfaceId::ROOT, nm_err, TimestampUs(2), 320.0, 12.0);
    let _ = nm_surface.dispatch_events(evs.as_validated());
    nm_surface.commit_to(FrameId(2), &mut nm_backend).unwrap();
    assert_eq!(nm_surface.store().try_row::<Layout>(nm_err).unwrap().max_height(), Length::points(12.0));

    let prog_sig = prog_slot.get().unwrap();
    nm_surface.run_in_runtime(|| prog_sig.set(0.5));
    nm_surface.commit_to(FrameId(3), &mut nm_backend).unwrap();
    let mut evs2 = EventBatchBuf::new();
    evs2.push_resize(SurfaceId::ROOT, nm_err, TimestampUs(3), 320.0, 24.0);
    let _ = nm_surface.dispatch_events(evs2.as_validated());
    nm_surface.commit_to(FrameId(4), &mut nm_backend).unwrap();
    assert_eq!(nm_surface.store().try_row::<Layout>(nm_err).unwrap().max_height(), Length::points(24.0));

    nm_surface.run_in_runtime(|| prog_sig.set(1.0));
    nm_surface.commit_to(FrameId(5), &mut nm_backend).unwrap();
    assert!(!nm_surface.store().try_row::<Layout>(nm_err).unwrap().max_height().is_points());
}

#[test]
fn cursor_policy_provider_optical_rtl_physical_badge_geometry() {
    let observed = Rc::new(Cell::new(None::<CursorKind>));
    let observed_probe = Rc::clone(&observed);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let probe = Rc::clone(&observed_probe);
        TraitScope::new(
            TraitOverrides::new().with::<Locale>(Locale::new("ar-SA")),
            AnyView::new(ThemeProvider::builder().theme(Theme::DARK).children(AnyView::new(
                CursorPolicyProvider::builder().policy(CursorPolicy::CLASSIC_WEB).children(AnyView::new(
                    Node::new()
                        .style(move || { probe.set(Some(use_cursor_policy().resolve(ControlCursorRole::InPlaceControl))); Default::default() })
                        .child(HexColorChip::builder().color("#3B82F6").test_id("hex-chip").build())
                        .child(HexColorInlineText::builder().text("Bg #fff and #3B82F680").test_id("hex-inline").build())
                        .child(BadgePlacement::builder().corner(BadgeCorner::BottomRight).circular_target(true).badge_size_px(12.0).badge(AnyView::new(Text("●"))).children(AnyView::new(Text("AL"))).test_id("avatar-badge").build())
                        .child(OpticalIconFrame::builder().shape(IconShapeKind::PlayRight).size_px(24.0).children(AnyView::new(Text("▶"))).test_id("play-icon").build())
                        .child(LogoOpticalRow::builder().items(vec![
                            LogoOpticalItem::new(LogoDimensions::new(100.0, 100.0), Text("SQ")),
                            LogoOpticalItem::new(LogoDimensions::new(360.0, 90.0), Text("WORD")),
                        ]).test_id("logo-row").build())
                        .child(CapTrimText::builder().text("Optically Centered").mode(TextBoxTrimMode::Both).test_id("cap-trim").build()),
                )).build(),
            )).build()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    assert_eq!(observed.get(), Some(CursorKind::Pointer));
    let badge_root = surface.store().find_by_test_id("avatar-badge").unwrap();
    let mut evs = EventBatchBuf::new();
    evs.push_resize(SurfaceId::ROOT, badge_root, TimestampUs(5), 48.0, 48.0);
    let _ = surface.dispatch_events(evs.as_validated());
    surface.commit_to(FrameId(2), &mut backend).unwrap();

    let overlay = find_by_slot(surface.store(), "badge-placement-overlay").unwrap();
    let lay = surface.store().try_row::<Layout>(overlay).unwrap();
    assert!(lay.inset_left().is_points());
    let expected_px = 24.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2) - 6.0;
    assert!((lay.inset_left().value() - expected_px).abs() < 0.25);
    assert_eq!(lay.inset_right(), Length::AUTO);
    let _trimmed = text_box_trim_for_type_style(Theme::LIGHT.typography.ui, TextBoxTrimMode::Both);
}

#[test]
fn collapse_card_keeps_live_aria_refs_retains_state_and_consumes_focus_handoff() {
    let mount_count = Rc::new(Cell::new(0u32));
    let mc = Rc::clone(&mount_count);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mc = Rc::clone(&mc);
        ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
            CollapseCard::builder()
                .title("What's new").badge("2 updates").default_expanded(false).test_id("whats-new")
                .children(ChildrenFn::new(move || { mc.set(mc.get() + 1); AnyView::new(Text("Retained body")) }))
                .build(),
        )).build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    let pill = find_by_slot(surface.store(), "collapse-card-pill").expect("pill");
    let header = find_by_slot(surface.store(), "collapse-card-header").expect("header");
    let body = find_by_slot(surface.store(), "collapse-card-body").expect("body");
    let header_id = surface.store().try_row::<DebugId>(header).unwrap().id().to_owned();
    let body_id = surface.store().try_row::<DebugId>(body).unwrap().id().to_owned();
    let pill_rel = surface.store().try_row::<Accessibility>(pill).unwrap().relations();
    let body_rel = surface.store().try_row::<Accessibility>(body).unwrap().relations();
    assert_eq!(surface.store().resource::<AriaRelations>(pill_rel).unwrap().controls(), body_id);
    assert_eq!(surface.store().resource::<AriaRelations>(body_rel).unwrap().labelled_by(), header_id);

    let mut evs = EventBatchBuf::new();
    push_key(&mut evs, pill, 10, "Enter", "Enter", EventFlags::EMPTY, 13);
    let _ = surface.dispatch_events(evs.as_validated());
    surface.commit_to(FrameId(2), &mut backend).unwrap();
    assert_eq!(mount_count.get(), 1);
    let toggle = find_by_slot(surface.store(), "collapse-card-toggle").unwrap();
    assert!(surface.store().try_row::<Interaction>(toggle).unwrap().autofocus());

    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, toggle, TimestampUs(15));
    let _ = surface.dispatch_events(focus_ev.as_validated());
    surface.commit_to(FrameId(3), &mut backend).unwrap();
    assert!(!surface.store().try_row::<Interaction>(toggle).unwrap().autofocus());
}

#[test]
fn pull_to_refresh_nested_scroll_capture_reconciliation_armed_release_nan_and_undo() {
    let (starts, cancels, undos) = (Rc::new(Cell::new(0u32)), Rc::new(Cell::new(0u32)), Rc::new(Cell::new(0u32)));
    let state = Rc::new(RefCell::new(PullToRefreshState::new(PullToRefreshConfig::default())));
    let last_decision = Rc::new(Cell::new(PullDecision::Ignored));
    let phase_slot: Rc<Cell<Option<LocalSignal<PullPhase>>>> = Rc::new(Cell::new(None));
    let (s1, c1, u1, st_s, st_d, st_e, st_c, dec_e, p_cap) = (
        Rc::clone(&starts), Rc::clone(&cancels), Rc::clone(&undos), Rc::clone(&state),
        Rc::clone(&state), Rc::clone(&state), Rc::clone(&state), Rc::clone(&last_decision),
        Rc::clone(&phase_slot),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let phase = LocalSignal::new(PullPhase::Idle);
        p_cap.set(Some(phase));
        let (s1, c1, u1, st_s, st_d, st_e, st_c, dec_e) = (
            Rc::clone(&s1), Rc::clone(&c1), Rc::clone(&u1), Rc::clone(&st_s),
            Rc::clone(&st_d), Rc::clone(&st_e), Rc::clone(&st_c), Rc::clone(&dec_e),
        );
        TraitScope::new(
            TraitOverrides::new().with::<PointerKind>(PointerKind::Fine),
            AnyView::new(ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
                PullToRefresh::builder()
                    .phase(phase)
                    .on_pull_start(Callback::new(move |()| {
                        s1.set(s1.get() + 1);
                        let _ = st_s.borrow_mut().on_pull_start(true, PointerKind::Coarse, Some(NV_POINTER_TYPE_TOUCH));
                        phase.set(st_s.borrow().phase());
                    }))
                    .on_pull_delta(Callback::new(move |d| {
                        let _ = st_d.borrow_mut().on_pull_delta(d);
                        phase.set(st_d.borrow().phase());
                    }))
                    .on_pull_end(Callback::new(move |()| {
                        dec_e.set(st_e.borrow_mut().on_pull_end());
                        phase.set(st_e.borrow().phase());
                    }))
                    .on_pull_cancel(Callback::new(move |()| {
                        c1.set(c1.get() + 1);
                        let _ = st_c.borrow_mut().cancel();
                        phase.set(st_c.borrow().phase());
                    }))
                    .on_undo(Callback::new(move |()| u1.set(u1.get() + 1)))
                    .test_id("ptr")
                    .children(AnyView::new(Node::new().test_id("nested-scroll").style(TypedStyle::col().overflow_y(Overflow::Auto)).child(Text("Nested list"))))
                    .build(),
            )).build()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    let vp = find_by_slot(surface.store(), "pull-to-refresh-viewport").unwrap();
    let nested = surface.store().find_by_test_id("nested-scroll").unwrap();

    // 1. Mouse, nested Visual::overflow_y, uncaptured PointerLeave, and multi-touch rejected.
    let mut evs = EventBatchBuf::new();
    push_ptr(&mut evs, vp, 10, InteractionEvent::PointerDown, 50.0, 10.0, 1, NV_POINTER_TYPE_MOUSE);
    push_ptr(&mut evs, vp, 15, InteractionEvent::PointerMove, 50.0, 80.0, 1, NV_POINTER_TYPE_MOUSE);
    push_ptr(&mut evs, vp, 16, InteractionEvent::PointerUp, 50.0, 80.0, 1, NV_POINTER_TYPE_MOUSE);
    push_ptr(&mut evs, nested, 20, InteractionEvent::PointerDown, 50.0, 10.0, 2, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, nested, 25, InteractionEvent::PointerMove, 50.0, 90.0, 2, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, nested, 26, InteractionEvent::PointerUp, 50.0, 90.0, 2, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 30, InteractionEvent::PointerDown, 50.0, 10.0, 3, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 31, InteractionEvent::PointerLeave, 50.0, 11.0, 3, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 32, InteractionEvent::PointerMove, 50.0, 90.0, 3, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 40, InteractionEvent::PointerDown, 50.0, 10.0, 10, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 41, InteractionEvent::PointerDown, 60.0, 10.0, 11, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 42, InteractionEvent::PointerUp, 50.0, 10.0, 10, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 43, InteractionEvent::PointerDown, 50.0, 10.0, 12, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 44, InteractionEvent::PointerMove, 50.0, 90.0, 12, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 45, InteractionEvent::PointerUp, 50.0, 90.0, 12, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs, vp, 46, InteractionEvent::PointerUp, 60.0, 10.0, 11, NV_POINTER_TYPE_TOUCH);
    let _ = surface.dispatch_events(evs.as_validated());
    assert_eq!(starts.get(), 0);

    // 2. Armed pull past damped threshold (raw 220px -> damped ~72px >= 64px) -> setCapture,
    // then release -> releaseCapture + TriggerRefresh + real Undo activation.
    let mut evs2a = EventBatchBuf::new();
    push_scroll(&mut evs2a, vp, 50, 0.0);
    push_ptr(&mut evs2a, vp, 55, InteractionEvent::PointerDown, 50.0, 10.0, 20, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs2a, vp, 60, InteractionEvent::PointerMove, 50.0, 236.0, 20, NV_POINTER_TYPE_TOUCH);
    let _ = surface.dispatch_events(evs2a.as_validated());
    let k20 = PointerKey::new(PointerType::Touch, 20);
    assert!(drain_caps(&mut surface).iter().any(|r| r.key == k20 && r.node == vp && r.capture));

    let mut evs2b = EventBatchBuf::new();
    push_ptr_btn(&mut evs2b, vp, 65, InteractionEvent::PointerUp, 50.0, 236.0, 20, NV_POINTER_TYPE_TOUCH, 0, CAPTURED_FLAGS);
    let _ = surface.dispatch_events(evs2b.as_validated());
    assert!(drain_caps(&mut surface).iter().any(|r| r.key == k20 && r.node == NodeId::NULL && !r.capture));
    let rid = match last_decision.get() {
        PullDecision::TriggerRefresh(id) => id,
        other => panic!("expected TriggerRefresh, got {other:?}"),
    };
    assert!(state.borrow_mut().finish_refresh(rid, 1000, true));
    let phase_sig = phase_slot.get().unwrap();
    surface.run_in_runtime(|| phase_sig.set(state.borrow().phase()));
    surface.commit_to(FrameId(2), &mut backend).unwrap();
    let undo_btn = find_by_slot(surface.store(), "pull-to-refresh-undo-button").unwrap();
    let mut evs_undo = EventBatchBuf::new();
    push_key(&mut evs_undo, undo_btn, 68, "Enter", "Enter", EventFlags::EMPTY, 13);
    let _ = surface.dispatch_events(evs_undo.as_validated());
    assert_eq!(undos.get(), 1);
    assert!(state.borrow_mut().consume_undo());
    surface.run_in_runtime(|| phase_sig.set(state.borrow().phase()));

    // 3. Reversing on final PointerUp disarms (Cancelled); mid-list Scroll before Up cancels!
    let mut evs3 = EventBatchBuf::new();
    push_ptr(&mut evs3, vp, 70, InteractionEvent::PointerDown, 50.0, 10.0, 21, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs3, vp, 72, InteractionEvent::PointerMove, 50.0, 236.0, 21, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs3, vp, 74, InteractionEvent::PointerUp, 50.0, 30.0, 21, NV_POINTER_TYPE_TOUCH);
    let _ = surface.dispatch_events(evs3.as_validated());
    assert_eq!(last_decision.get(), PullDecision::Cancelled);

    let mut evs4 = EventBatchBuf::new();
    push_ptr(&mut evs4, vp, 80, InteractionEvent::PointerDown, 50.0, 10.0, 22, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs4, vp, 82, InteractionEvent::PointerMove, 50.0, 236.0, 22, NV_POINTER_TYPE_TOUCH);
    push_scroll(&mut evs4, vp, 83, 40.0);
    push_ptr(&mut evs4, vp, 84, InteractionEvent::PointerUp, 50.0, 236.0, 22, NV_POINTER_TYPE_TOUCH);
    push_scroll(&mut evs4, vp, 85, 0.0);
    let _ = surface.dispatch_events(evs4.as_validated());
    assert_eq!(cancels.get(), 1);

    // 4. Deferred capture release + buttons==0 & LostPointerCapture reconciliation + PointerCancel.
    let mut evs5a = EventBatchBuf::new();
    push_ptr(&mut evs5a, vp, 90, InteractionEvent::PointerDown, 50.0, 10.0, 23, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5a, vp, 91, InteractionEvent::PointerMove, 50.0, 90.0, 23, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5a, vp, 92, InteractionEvent::PointerDown, 60.0, 10.0, 24, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5a, vp, 93, InteractionEvent::PointerUp, 60.0, 10.0, 24, NV_POINTER_TYPE_TOUCH);
    let _ = surface.dispatch_events(evs5a.as_validated());
    let caps5a = drain_caps(&mut surface);
    let (k23, k24) = (PointerKey::new(PointerType::Touch, 23), PointerKey::new(PointerType::Touch, 24));
    assert!(caps5a.iter().any(|r| r.key == k23 && r.capture) && !caps5a.iter().any(|r| r.key == k24));

    let mut evs5b = EventBatchBuf::new();
    push_ptr_btn(&mut evs5b, vp, 94, InteractionEvent::PointerMove, 50.0, 92.0, 23, NV_POINTER_TYPE_TOUCH, 0, CAPTURED_FLAGS);
    let _ = surface.dispatch_events(evs5b.as_validated());
    assert!(drain_caps(&mut surface).iter().any(|r| r.key == k23 && r.node == NodeId::NULL && !r.capture));

    let mut evs5c = EventBatchBuf::new();
    push_ptr(&mut evs5c, vp, 100, InteractionEvent::PointerDown, 50.0, 10.0, 25, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 101, InteractionEvent::PointerMove, 50.0, 90.0, 25, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 102, InteractionEvent::PointerDown, 60.0, 10.0, 26, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 103, InteractionEvent::PointerUp, 60.0, 10.0, 26, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 104, InteractionEvent::LostPointerCapture, 50.0, 90.0, 25, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 110, InteractionEvent::PointerDown, 50.0, 10.0, 27, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 111, InteractionEvent::PointerMove, 50.0, 90.0, 27, NV_POINTER_TYPE_TOUCH);
    push_ptr(&mut evs5c, vp, 112, InteractionEvent::PointerCancel, 50.0, 90.0, 27, NV_POINTER_TYPE_TOUCH);
    let _ = surface.dispatch_events(evs5c.as_validated());
    assert_eq!((starts.get(), cancels.get()), (6, 4));

    // 5. ABI NaN coordinate rejection + pure non-finite/mid-list release resolver.
    let mut bad = EventBatchBuf::new();
    let nan_ev = NvEvent::pointer(PointerEventInput {
        surface: SurfaceId::ROOT, node: vp, timestamp: TimestampUs(120),
        event: InteractionEvent::PointerUp, x: 50.0, y: f32::NAN, pointer_id: 28,
        buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, primary: true, flags: EventFlags::EMPTY, norm: None,
    });
    assert!(bad.try_push_pointer(nan_ev, None, &[]).is_err(), "ABI must reject NaN coordinates");
    assert_eq!(resolve_pull_release_delta(0.0, 10.0, f32::NAN), None);
    assert_eq!(resolve_pull_release_delta(0.0, 10.0, f32::INFINITY), None);
    assert_eq!(resolve_pull_release_delta(1.0, 10.0, 230.0), None);
    assert_eq!(resolve_pull_release_delta(0.0, 10.0, 230.0), Some(214.0));
}

#[test]
fn progressive_blur_zero_alloc_keyed_swap_interruption_and_morph_editable_focus() {
    let vel_slot: Rc<Cell<Option<Signal<f32>>>> = Rc::new(Cell::new(None));
    let frame_slot: Rc<Cell<Option<LocalSignal<MorphFrame>>>> = Rc::new(Cell::new(None));
    let key_slot: Rc<Cell<Option<Signal<String>>>> = Rc::new(Cell::new(None));
    let closed = Rc::new(Cell::new(0u32));
    let (v_cap, f_cap, k_cap, closed_cb) = (
        Rc::clone(&vel_slot), Rc::clone(&frame_slot), Rc::clone(&key_slot), Rc::clone(&closed),
    );

    let mut morph_st = ButtonToInputState::new(ButtonToInputConfig::default());
    morph_st.open();
    let open_frame = morph_st.tick(300.0, false);
    let wed = CalendarDate { year: 2026, month: 12, day: 30 };
    assert_eq!(parse_natural_calendar_date("start of week", wed, &LocaleId::parse("en-US").unwrap()).unwrap().0, CalendarDate { year: 2026, month: 12, day: 27 });
    assert_eq!(parse_natural_calendar_date("start of week", wed, &LocaleId::parse("de-DE").unwrap()).unwrap().0, CalendarDate { year: 2026, month: 12, day: 28 });

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (vel, frame_sig, swap_k) = (Signal::new(0.0f32), LocalSignal::new(open_frame), Signal::new(String::from("snap-A")));
        v_cap.set(Some(vel));
        f_cap.set(Some(frame_sig));
        k_cap.set(Some(swap_k));
        let landmark = use_scroll_landmark(ScrollLandmarkConfig::default());
        landmark.on_scroll(500.0);
        let c = Rc::clone(&closed_cb);

        ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
            Node::new()
                .child(ScrollLandmark::builder().handle(landmark).test_id("scroll-lm").build())
                .child(PasteUrlPreviewCard::builder().url("https://nativeview.org/craft").test_id("paste-card").build())
                .child(NaturalDatePreviewChip::builder().query("in 3 Tagen").anchor(wed).locale(LocaleId::parse("de-DE").unwrap()).test_id("nat-date").build())
                .child(ComposerEnterHint::builder().text("```rust\nlet x = 1;").caret_byte(18).mode(ComposerEnterMode::EnterToSend).test_id("enter-hint").build())
                .child(BlurSwap::builder().sample(BlurSwapSample { blur_px: 2.0, opacity: 0.9, scale: 0.99, active: true }).children(ChildrenFn::new(|| AnyView::new(Text("Pulse")))).test_id("blur-swap").build())
                .child(blur_swap_keyed(swap_k, BlurSwapSample { blur_px: 2.0, opacity: 0.9, scale: 0.99, active: true }, |k: &String| Text(k.clone()).test_id(format!("bs-{k}"))))
                .child(ProgressiveBlurEdge::builder().config(ProgressiveBlurConfig::default()).scroll_velocity_px_s(vel).test_id("prog-blur").build())
                .child(ButtonToInputMorph::builder()
                    .trigger_label("Search").frame(frame_sig).config(ButtonToInputConfig::default())
                    .on_close(Callback::new(move |()| c.set(c.get() + 1)))
                    .input(ChildrenFn::new(|| {
                        let (should_focus, inert) = (use_morph_input_focus(), use_morph_input_inert().into_copy());
                        #[cfg(feature = "text-input")]
                        return AnyView::new(nativeview_ui::NativeTextInput::builder()
                            .value("Query").disabled(move || inert.get()).autofocus(should_focus)
                            .tab_index(move || Some(if inert.get() { -1i16 } else { 0i16 }))
                            .test_id("editable-query-input").build());
                        #[cfg(not(feature = "text-input"))]
                        AnyView::new(Node::new().test_id("editable-query-input")
                            .with(InteractionProps::new().disabled(move || inert.get()).focusable(move || !inert.get()).autofocus(should_focus))
                            .child(Text("Query")))
                    }))
                    .test_id("btn-morph").build()),
        )).build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    // 1. ProgressiveBlurEdge steady-state velocity tick allocates strictly 0 bytes!
    let vel_sig = vel_slot.get().unwrap();
    surface.run_in_runtime(|| vel_sig.set(800.0));
    surface.commit_to(FrameId(2), &mut backend).unwrap();
    let ((), stats) = measure_allocs(|| {
        surface.run_in_runtime(|| vel_sig.set(1600.0));
        surface.commit_to(FrameId(3), &mut backend).unwrap();
    });
    assert_eq!(stats.allocs, 0, "ProgressiveBlurEdge steady-state tick must allocate 0 bytes");

    // 2. Rapid A -> B -> A keyed blur_swap_keyed interruption + unconditional exit settlement.
    assert!(surface.store().find_by_test_id("bs-snap-A").is_some());
    let key_sig = key_slot.get().unwrap();
    surface.run_in_runtime(|| key_sig.set(String::from("snap-B")));
    surface.commit_to(FrameId(4), &mut backend).unwrap();
    assert!(surface.store().find_by_test_id("bs-snap-B").is_some());
    #[cfg(feature = "motion")]
    {
        let departing = surface.store().find_by_test_id("bs-snap-A").expect("departing snap-A retained during exit");
        let layer = surface.store().parent(departing).expect("layer parent");
        assert!(surface.store().try_row::<Accessibility>(layer).is_some_and(|a| a.hidden()));
        assert_eq!(surface.store().try_row::<Interaction>(layer).and_then(|i| i.pointer_events()), Some(nativeview_tables::tables::PointerEvents::None));
    }
    #[cfg(not(feature = "motion"))]
    assert!(surface.store().find_by_test_id("bs-snap-A").is_none());

    surface.run_in_runtime(|| key_sig.set(String::from("snap-A")));
    surface.commit_to(FrameId(5), &mut backend).unwrap();
    let active_a = surface.store().find_by_test_id("bs-snap-A").expect("snap-A active again");
    assert_eq!(surface.store().try_row::<TextContent>(active_a).unwrap().text(), "snap-A");
    #[cfg(feature = "motion")]
    {
        let dep_b = surface.store().find_by_test_id("bs-snap-B").expect("departing snap-B mounted during exit");
        let layer_b = surface.store().parent(dep_b).expect("departing snap-B layer parent");
        let pm = nativeview_motion::presence::read_presence_motion(surface.store(), layer_b).expect("presence motion");
        nativeview_motion::presence::settle_exit(pm.exiting.expect("departing snap-B ExitToken"));
        surface.commit_to(FrameId(6), &mut backend).unwrap();
        assert!(surface.store().find_by_test_id("bs-snap-B").is_none(), "settled departing snap-B must dispose");
    }

    // 3. Real editable control receives autofocus, Escape closes, Collapsing disables, Collapsed restores trigger focus.
    let editable = surface.store().find_by_test_id("editable-query-input").unwrap();
    assert!(surface.store().try_row::<Interaction>(editable).unwrap().autofocus());
    assert!(!surface.store().try_row::<Interaction>(find_by_slot(surface.store(), "button-to-input-field").unwrap()).unwrap().autofocus());

    let mut evs = EventBatchBuf::new();
    push_key(&mut evs, editable, 100, "Escape", "Escape", EventFlags::EMPTY, 27);
    let _ = surface.dispatch_events(evs.as_validated());
    assert_eq!(closed.get(), 1);

    let frame_sig = frame_slot.get().unwrap();
    let closing_frame = {
        let mut st = ButtonToInputState::new(ButtonToInputConfig::default());
        st.open(); let _ = st.tick(300.0, false); st.close(); st.tick(40.0, false)
    };
    surface.run_in_runtime(|| frame_sig.set(closing_frame));
    surface.commit_to(FrameId(7), &mut backend).unwrap();
    assert!(surface.store().try_row::<Interaction>(editable).unwrap().disabled());

    let collapsed_frame = {
        let mut st = ButtonToInputState::new(ButtonToInputConfig::default());
        st.open(); st.close(); st.frame(true)
    };
    surface.run_in_runtime(|| frame_sig.set(collapsed_frame));
    surface.commit_to(FrameId(8), &mut backend).unwrap();
    assert!(surface.store().try_row::<Interaction>(find_by_slot(surface.store(), "button-to-input-trigger").unwrap()).unwrap().autofocus());
}
