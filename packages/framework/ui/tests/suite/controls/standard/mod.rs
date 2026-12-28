//! Comprehensive unit, interaction, ARIA, RTL, Dynamic Type, reduced-motion, and edge-case
//! tests for Batch 4F standard `nativeview-ui` controls: `Skeleton`, `Spinner`, `AlertDialog`,
//! `Toggle`/`ToggleGroup`, `PasswordInput`, `HoldToConfirm`, `EmptyState`, `Breadcrumb`,
//! `SkipLink`, `Pagination(show_edges)`, and `LinkifiedText`.

mod forced_colors;
mod interactions;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_interop::traits::ReducedMotion;
use nativeview_reactive::Signal;
use nativeview_tables::interaction::{visit_state_style_rules_in_cascade, InteractionState};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRole, AriaTriState, DebugId, Interaction, Layout, Responsive,
    Visual,
};
use nativeview_tables::LayoutDirection;
use nativeview_ui::parts::{split_linkified_segments_with_steps, HoldKey, HoldReleaseOutcome};
use nativeview_ui::prelude::*;
use nativeview_ui::{
    split_linkified_segments, HoldPhase, HoldSource, HoldToConfirmSize, HoldToConfirmState,
    HoldToConfirmVariant, LinkifiedSegment, SkeletonVariant, SpinnerSize, ToggleSize, ToggleVariant,
};
use nativeview_view::{view, Node, TraitValueScope};

use crate::common::{live_texts, UiHarness};

#[cfg(feature = "motion")]
fn ensure_motion_style_hook() {
    use nativeview_motion::{write_animations, AnimationSpec, Animations, Motion};
    use nativeview_store::{NodeId, NvTable, ResourceId, RowPatch, TempResources, Transaction};
    use nativeview_style::{
        register_motion_patch_hook, register_motion_style_hook, AnimationPreset, MotionStyleSpec,
    };

    fn preset_anim(preset: AnimationPreset) -> Option<AnimationSpec> {
        match preset {
            AnimationPreset::Spin => Some(AnimationSpec::spin()),
            AnimationPreset::Pulse => Some(AnimationSpec::pulse()),
            AnimationPreset::Bounce => Some(AnimationSpec::bounce()),
            AnimationPreset::Ping => Some(AnimationSpec::ping()),
            AnimationPreset::None => None,
        }
    }

    fn apply(
        spec: &MotionStyleSpec,
        prev: Option<&MotionStyleSpec>,
        tx: &mut Transaction<'_>,
        node: NodeId,
    ) {
        let prev_anim = prev.and_then(|s| s.animation).filter(|&p| p != AnimationPreset::None);
        let next_anim = spec.animation.filter(|&p| p != AnimationPreset::None);
        let clear = matches!(spec.animation, Some(AnimationPreset::None))
            && tx.store().try_row::<Motion>(node).is_some_and(|r| !r.animations().is_none());
        if clear || prev_anim != next_anim {
            let anim = next_anim.and_then(preset_anim);
            write_animations(tx, node, anim.as_slice());
        }
    }

    fn clear(spec: &MotionStyleSpec, tx: &mut Transaction<'_>, node: NodeId) {
        if tx.store().has::<Motion>(node)
            && spec.animation.is_some_and(|p| p != AnimationPreset::None)
        {
            write_animations(tx, node, &[]);
        }
    }

    fn lower_patch(
        spec: &MotionStyleSpec,
        _base: Option<&MotionStyleSpec>,
        patch: &mut RowPatch,
        scope: &mut TempResources<'_>,
    ) {
        if let Some(preset) = spec.animation {
            let rid = match preset_anim(preset) {
                Some(anim) => scope.intern(&Animations::new([anim])),
                None => ResourceId::NONE,
            };
            patch.set_res_id(Motion::ANIMATIONS, rid);
        }
    }

    let _ = Motion::slot();
    register_motion_style_hook(apply, clear);
    register_motion_patch_hook(lower_patch);
}

#[cfg(feature = "motion")]
fn collect_node_animations(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
) -> Vec<nativeview_motion::AnimationSpec> {
    store
        .try_row::<nativeview_motion::Motion>(id)
        .and_then(|row| store.resource::<nativeview_motion::Animations>(row.animations()))
        .map_or_else(Vec::new, |v| v.iter().map(|s| s.to_spec()).collect())
}

#[test]
fn skeleton_variants_multi_line_reduced_motion_and_aria() {
    #[cfg(feature = "motion")]
    ensure_motion_style_hook();

    let h = UiHarness::new(|| {
        TraitValueScope::<ReducedMotion, _>::new(false, view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    Skeleton(test_id: "sk-rect", variant: SkeletonVariant::Rect)
                    Skeleton(test_id: "sk-text", variant: SkeletonVariant::Text, lines: 3usize)
                    Skeleton(
                        test_id: "sk-status",
                        variant: SkeletonVariant::Circle,
                        width: Some(48.0),
                        accessibility_label: "Loading avatar",
                    )
                }
            }
        })
    });
    let store = h.surface.store();
    let rect_id = h.find("sk-rect");
    assert!(store.try_row::<Accessibility>(rect_id).expect("a11y").hidden());
    let rect_line = store.children(store.children(rect_id)[0])[0];
    #[cfg(feature = "motion")]
    assert_eq!(
        collect_node_animations(store, rect_line),
        vec![nativeview_motion::AnimationSpec::pulse()],
        "normal motion Skeleton must emit Pulse animation"
    );
    let _ = rect_line;

    let text_id = h.find("sk-text");
    let region_id = store.children(text_id)[0];
    assert_eq!(store.children(region_id).len(), 3, "Text skeleton renders 3 lines");

    let status_root = h.find("sk-status");
    let (status_region, status_live) = (store.children(status_root)[0], store.children(status_root)[1]);
    let circle_line = store.children(status_region)[0];
    assert_eq!(
        store.try_row::<Layout>(circle_line).expect("circle layout").min_height(),
        nativeview_store::Length::points(48.0),
        "Circle Skeleton width-only prop must mirror to min_height symmetrically"
    );
    let reg_a11y = store.try_row::<Accessibility>(status_region).expect("region a11y");
    let live_a11y = store.try_row::<Accessibility>(status_live).expect("live a11y");
    assert!(reg_a11y.busy());
    assert_eq!(reg_a11y.role(), None);
    assert_eq!(live_a11y.role(), Some(AriaRole::Status));
    assert_eq!(live_a11y.live(), Some(AriaLive::Polite));
    assert!(!live_a11y.busy(), "status live region must not be aria-busy");
    assert!(live_texts(store).iter().any(|t| t == "Loading avatar"));

    let h_rm = UiHarness::new(|| {
        TraitValueScope::<ReducedMotion, _>::new(true, view! {
            ThemeProvider(theme: Theme::DARK) {
                Skeleton(test_id: "sk-rm", variant: SkeletonVariant::Rect, animated: true)
            }
        })
    });
    let rm_line = h_rm.surface.store().children(h_rm.surface.store().children(h_rm.find("sk-rm"))[0])[0];
    #[cfg(feature = "motion")]
    assert!(
        collect_node_animations(h_rm.surface.store(), rm_line).is_empty(),
        "ReducedMotion must suppress Skeleton Pulse animation"
    );
    let _ = rm_line;
}

#[test]
fn spinner_status_role_default_name_and_reduced_motion() {
    #[cfg(feature = "motion")]
    ensure_motion_style_hook();

    let h = UiHarness::new(|| {
        TraitValueScope::<ReducedMotion, _>::new(false, view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    Spinner(
                        test_id: "sp",
                        size: SpinnerSize::Lg,
                        label: "Syncing workspace",
                        show_label: true,
                    )
                    Spinner(test_id: "sp-empty", label: "")
                }
            }
        })
    });
    let store = h.surface.store();
    let sp_id = h.find("sp");
    let a11y = store.try_row::<Accessibility>(sp_id).expect("a11y");
    assert_eq!(a11y.role(), Some(AriaRole::Status));
    assert_eq!(a11y.live(), Some(AriaLive::Polite));
    assert!(!a11y.busy(), "live status spinner must not set permanent aria-busy");
    assert_eq!(a11y.label(), "Syncing workspace");
    assert!(live_texts(store).iter().any(|t| t == "Syncing workspace"));
    assert_eq!(store.try_row::<Accessibility>(h.find("sp-empty")).expect("a11y").label(), "Loading");

    let sp_ring = store.children(sp_id)[0];
    #[cfg(feature = "motion")]
    assert_eq!(
        collect_node_animations(store, sp_ring),
        vec![nativeview_motion::AnimationSpec::spin()],
        "normal motion Spinner must emit Spin animation"
    );
    let _ = sp_ring;

    let h_rm = UiHarness::new(|| {
        TraitValueScope::<ReducedMotion, _>::new(true, view! {
            ThemeProvider(theme: Theme::DARK) {
                Spinner(test_id: "sp-rm", size: SpinnerSize::Sm)
            }
        })
    });
    let rm_ring = h_rm.surface.store().children(h_rm.find("sp-rm"))[0];
    #[cfg(feature = "motion")]
    assert!(
        collect_node_animations(h_rm.surface.store(), rm_ring).is_empty(),
        "ReducedMotion must suppress Spinner Spin animation"
    );
    let _ = rm_ring;
}

#[test]
fn toggle_and_toggle_group_single_multiple_roving_and_rtl() {
    let single_obs = Rc::new(RefCell::new(String::from("left")));
    let multi_obs = Rc::new(RefCell::new(vec![String::from("bold")]));
    let solo_obs = Rc::new(RefCell::new(false));
    let (single_c, multi_c, solo_c) = (Rc::clone(&single_obs), Rc::clone(&multi_obs), Rc::clone(&solo_obs));

    let mut h = UiHarness::new(move || {
        let single_val = Signal::new(String::from("left"));
        let multi_vals = Signal::new(vec![String::from("bold")]);
        let solo_pressed = Signal::new(false);
        let (single_c, multi_c, solo_c) = (Rc::clone(&single_c), Rc::clone(&multi_c), Rc::clone(&solo_c));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    Toggle(
                        test_id: "solo-toggle",
                        label: "Mute",
                        variant: ToggleVariant::Outline,
                        size: ToggleSize::Sm,
                        pressed: move || Some(solo_pressed.get()),
                        on_pressed_change: move |p: bool| {
                            *solo_c.borrow_mut() = p;
                            solo_pressed.set(p);
                        },
                    )
                    ToggleGroup(
                        test_id: "align-group",
                        value: move || Some(single_val.get()),
                        on_value_change: move |v: String| {
                            *single_c.borrow_mut() = v.clone();
                            single_val.set(v);
                        },
                        direction: Some(LayoutDirection::Rtl),
                        accessibility_label: "Alignment",
                    ) {
                        ToggleGroupItem(value: "left", label: "Left", test_id: "tg-left")
                        ToggleGroupItem(value: "disabled-mid", label: "Mid", disabled: true, test_id: "tg-mid")
                        ToggleGroupItem(value: "center", label: "Center", test_id: "tg-center")
                        ToggleGroupItem(value: "right", label: "Right", test_id: "tg-right")
                    }
                    ToggleGroup(
                        test_id: "fmt-group",
                        multiple: true,
                        values: move || Some(multi_vals.get()),
                        on_values_change: move |v: Vec<String>| {
                            *multi_c.borrow_mut() = v.clone();
                            multi_vals.set(v);
                        },
                        accessibility_label: "Formatting",
                    ) {
                        ToggleGroupItem(value: "bold", label: "B", test_id: "tg-bold")
                        ToggleGroupItem(value: "italic", label: "I", test_id: "tg-italic")
                    }
                }
            }
        }
    });

    assert_eq!(
        h.surface.store().try_row::<Accessibility>(h.find("solo-toggle")).and_then(|a| a.pressed()),
        Some(AriaTriState::False)
    );
    h.keydown("solo-toggle", " ", false);
    assert!(*solo_obs.borrow());
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(h.find("solo-toggle")).and_then(|a| a.pressed()),
        Some(AriaTriState::True)
    );

    let tab_idx = |h: &UiHarness, tid: &str| {
        h.surface.store().try_row::<Interaction>(h.find(tid)).and_then(|i| i.tab_index())
    };
    assert_eq!((tab_idx(&h, "tg-left"), tab_idx(&h, "tg-mid"), tab_idx(&h, "tg-center")), (Some(0), Some(-1), Some(-1)));

    h.keydown("tg-left", "ArrowLeft", false);
    assert_eq!(tab_idx(&h, "tg-center"), Some(0), "RTL ArrowLeft skips disabled item");
    h.keydown("tg-center", " ", false);
    assert_eq!(*single_obs.borrow(), "center");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(h.find("tg-center")).and_then(|a| a.pressed()),
        Some(AriaTriState::True)
    );
    h.keydown("tg-center", "End", false);
    assert_eq!(tab_idx(&h, "tg-right"), Some(0));
    h.keydown("tg-right", "Home", false);
    assert_eq!(tab_idx(&h, "tg-left"), Some(0));

    h.press("tg-center");
    assert_eq!(*single_obs.borrow(), "");

    h.press("tg-italic");
    assert_eq!(*multi_obs.borrow(), vec!["bold".to_owned(), "italic".to_owned()]);
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(h.find("tg-italic")).and_then(|a| a.pressed()),
        Some(AriaTriState::True)
    );
    h.press("tg-bold");
    assert_eq!(*multi_obs.borrow(), vec!["italic".to_owned()]);
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(h.find("tg-bold")).and_then(|a| a.pressed()),
        Some(AriaTriState::False)
    );
}

#[test]
fn hold_to_confirm_owner_capture_loss_oob_release_and_modifier_safety() {
    // 1. State machine: timer-first completion preserves owner, blocks foreign release / second
    //    start until one matching release rearms to Idle; release-first at deadline reaches Idle
    //    in one release too.
    let mut sm = HoldToConfirmState::new();
    assert_eq!(sm.phase(), HoldPhase::Idle);
    assert!(sm.start(1000.0, HoldSource::Pointer(7)));
    assert!(!sm.tick(1500.0, 1000));
    assert_eq!(sm.announced_bucket(), 50);
    assert_eq!(sm.finish_or_cancel(HoldSource::Pointer(99), 1600.0, 1000), HoldReleaseOutcome::Ignored);
    assert!(sm.tick(2000.0, 1000), "timer hits deadline -> Confirmed");
    assert_eq!(sm.phase(), HoldPhase::Confirmed);
    assert_eq!(sm.owner(), Some(HoldSource::Pointer(7)));
    assert!(!sm.start(2010.0, HoldSource::Keyboard(HoldKey::Space)), "cannot start while Confirmed");
    assert_eq!(
        sm.finish_or_cancel(HoldSource::Pointer(99), 2020.0, 1000),
        HoldReleaseOutcome::Ignored,
        "foreign pointer cannot rearm Confirmed gesture"
    );
    assert_eq!(sm.finish_or_cancel(HoldSource::Pointer(7), 2050.0, 1000), HoldReleaseOutcome::Rearmed);
    assert_eq!(sm.phase(), HoldPhase::Idle);

    // Release-first completion reaches Idle after ONE matching release.
    assert!(sm.start(3000.0, HoldSource::Keyboard(HoldKey::Space)));
    assert_eq!(
        sm.finish_or_cancel(HoldSource::Keyboard(HoldKey::Space), 4000.0, 1000),
        HoldReleaseOutcome::Completed
    );
    assert_eq!(sm.phase(), HoldPhase::Idle);

    // Post-confirmation interruption (PointerCancel / LostPointerCapture / Blur) silently resets
    // `Confirmed` to `Idle` without emitting `on_cancel`, preventing a wedged owner.
    assert!(sm.start(5000.0, HoldSource::Pointer(3)));
    assert!(sm.tick(6000.0, 1000));
    assert_eq!(sm.phase(), HoldPhase::Confirmed);
    assert!(!sm.interrupt_source(HoldSource::Pointer(99)), "foreign interrupt ignored");
    assert_eq!(sm.phase(), HoldPhase::Confirmed);
    assert!(!sm.interrupt_source(HoldSource::Pointer(3)), "matching interrupt clears Confirmed silently");
    assert_eq!(sm.phase(), HoldPhase::Idle);
    assert!(sm.start(6100.0, HoldSource::Pointer(3)), "can immediately start again after Confirmed interrupt");
    assert!(sm.interrupt_any(), "blur during Holding returns true (emit on_cancel)");
    assert_eq!(sm.phase(), HoldPhase::Idle);

    // 2. Live events: modified Space up, LostPointerCapture, and out-of-bounds PointerUp all cancel!
    let confirmed = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(AtomicUsize::new(0));
    let parent_escapes = Arc::new(AtomicUsize::new(0));
    let parent_spaces = Arc::new(AtomicUsize::new(0));
    let (confirmed_c, cancelled_c, parent_esc_c, parent_sp_c) = (
        Arc::clone(&confirmed),
        Arc::clone(&cancelled),
        Arc::clone(&parent_escapes),
        Arc::clone(&parent_spaces),
    );

    let mut h = UiHarness::new(move || {
        let (confirmed_c, cancelled_c, parent_esc_c, parent_sp_c) = (
            Arc::clone(&confirmed_c),
            Arc::clone(&cancelled_c),
            Arc::clone(&parent_esc_c),
            Arc::clone(&parent_sp_c),
        );
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {
                    Node::new()
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            match cx.event().key() {
                                "Escape" => { parent_esc_c.fetch_add(1, Ordering::SeqCst); }
                                " " => { parent_sp_c.fetch_add(1, Ordering::SeqCst); }
                                _ => {}
                            }
                        })
                        .child(view! {
                            Col {
                                HoldToConfirm(
                                    test_id: "htc",
                                    label: "Hold to wipe",
                                    duration_ms: 500u32,
                                    variant: HoldToConfirmVariant::Destructive,
                                    size: HoldToConfirmSize::Md,
                                    on_confirm: move |()| { confirmed_c.fetch_add(1, Ordering::SeqCst); },
                                    on_cancel: move |()| { cancelled_c.fetch_add(1, Ordering::SeqCst); },
                                )
                                HoldToConfirm(
                                    test_id: "htc-rtl",
                                    label: "مسح",
                                    duration_ms: 500u32,
                                    direction: Some(LayoutDirection::Rtl),
                                )
                                HoldToConfirm(
                                    test_id: "htc-fast",
                                    label: "Fast",
                                    duration_ms: 1u32,
                                )
                            }
                        })
                }
            }
        }
    });

    let btn_id = h.find("htc");
    let rtl_btn_id = h.find("htc-rtl");
    let fast_btn_id = h.find("htc-fast");
    let status_id = h
        .surface
        .store()
        .live_nodes()
        .find(|&id| h.surface.store().try_row::<DebugId>(id).is_some_and(|d| d.slot() == "hold-to-confirm-status"))
        .expect("live status sibling");
    assert_ne!(h.surface.store().parent(status_id), Some(btn_id));

    let send_key = |h: &mut UiHarness, node: nativeview_store::NodeId, key: &str, code: &str, flags: EventFlags, up: bool| {
        let mut b = EventBatchBuf::new();
        let inp = KeyEventInput { surface: SurfaceId::ROOT, node, timestamp: TimestampUs(h.next_ts()), key, code, flags, key_code: 0 };
        if up { b.push_key_up(inp); } else { b.push_key_down(inp); }
        h.dispatch(&b);
    };

    // P1 #1: Escape while Idle must propagate unconsumed to enclosing overlay/parent.
    h.keydown("htc", "Escape", false);
    assert_eq!(parent_escapes.load(Ordering::SeqCst), 1, "Idle HoldToConfirm must not swallow Escape");
    assert_eq!(cancelled.load(Ordering::SeqCst), 0);

    // P1 #6: Holding Escape stops propagation; RTL fill anchors to inset_right(0).
    let fill_of = |h: &UiHarness, root: nativeview_store::NodeId| {
        h.surface.store().children(root).iter().copied()
            .find(|&c| h.surface.store().try_row::<DebugId>(c).is_some_and(|d| d.slot() == "hold-to-confirm-fill"))
            .expect("fill layer")
    };
    send_key(&mut h, rtl_btn_id, " ", "Space", EventFlags::EMPTY, false);
    std::thread::sleep(std::time::Duration::from_millis(12));
    send_key(&mut h, rtl_btn_id, " ", "Space", EventFlags::MOD_REPEAT, false);
    let rtl_fill_layout = h.surface.store().try_row::<Layout>(fill_of(&h, rtl_btn_id)).expect("rtl fill layout");
    assert_ne!(rtl_fill_layout.display(), nativeview_tables::tables::Display::None);
    assert_eq!(rtl_fill_layout.inset_right(), nativeview_store::Length::points(0.0), "RTL fill anchors right");
    assert!(rtl_fill_layout.inset_left().is_auto(), "RTL fill must not anchor left");
    h.keydown("htc-rtl", "Escape", false);
    assert_eq!(parent_escapes.load(Ordering::SeqCst), 1, "Holding Escape must stop propagation");

    // P2 #3: Repeated Space KeyDown while Confirmed (before KeyUp) is consumed without bubbling.
    send_key(&mut h, fast_btn_id, " ", "Space", EventFlags::EMPTY, false);
    std::thread::sleep(std::time::Duration::from_millis(5));
    send_key(&mut h, fast_btn_id, " ", "Space", EventFlags::MOD_REPEAT, false);
    send_key(&mut h, fast_btn_id, " ", "Space", EventFlags::MOD_REPEAT, false);
    assert!(h.surface.take_default_prevented(), "Confirmed repeat Space must call prevent_default");
    assert_eq!(parent_spaces.load(Ordering::SeqCst), 0, "Confirmed repeat Space must not bubble");

    // Space down -> Space up WITH Shift held -> cancels cleanly.
    send_key(&mut h, btn_id, " ", "Space", EventFlags::EMPTY, false);
    assert!(h.surface.store().try_row::<Accessibility>(btn_id).expect("a11y").busy());
    send_key(&mut h, btn_id, " ", "Space", EventFlags::from_modifiers(false, false, true, false, false), true);
    assert_eq!(cancelled.load(Ordering::SeqCst), 1);
    assert_eq!(confirmed.load(Ordering::SeqCst), 0);

    // LostPointerCapture before deadline cancels immediately.
    h.pointer_event_norm("htc", InteractionEvent::PointerDown, 10.0, 10.0, 0.5, 0.5, 1, true);
    h.pointer_event_norm("htc", InteractionEvent::LostPointerCapture, 10.0, 10.0, 0.5, 0.5, 0, false);
    assert_eq!(cancelled.load(Ordering::SeqCst), 2, "LostPointerCapture must cancel hold");
    assert_eq!(confirmed.load(Ordering::SeqCst), 0);
    assert!(!h.surface.store().try_row::<Accessibility>(btn_id).expect("a11y").busy());

    // Out-of-bounds PointerUp cannot confirm.
    h.pointer_event_norm("htc", InteractionEvent::PointerDown, 10.0, 10.0, 0.5, 0.5, 1, true);
    h.pointer_event_norm("htc", InteractionEvent::PointerUp, 220.0, 10.0, 1.5, 0.5, 0, false);
    assert_eq!(cancelled.load(Ordering::SeqCst), 3, "out-of-bounds PointerUp must cancel hold");
    assert_eq!(confirmed.load(Ordering::SeqCst), 0);
}

#[test]
fn linkified_text_unicode_linear_malformed_urls_and_link_press() {
    for s in [
        "Bonjouré 🎉 café https://nativeview.org/docs",
        "日本語テキストと https://example.com:8443/path_(1) および ada@nativeview.org。",
        "e\u{0301}e\u{0301}e\u{0301} www.example.org/hello",
    ] {
        let segs = split_linkified_segments(s, true);
        assert!(segs.iter().any(|seg| matches!(seg, LinkifiedSegment::Link { .. })), "expected link in {s:?}");
    }
    for bad in [
        "https://example.com:99999/bad",
        "https://example.com:abc/bad",
        "https://example.com:0/bad",
        "https://example.com:443:/docs",
        "https://example.com.:/docs",
        "www.-.---",
        "https://-.com/x",
        "https://foo.-bar.com/x",
        "user@-.com",
        "javascript:alert(1)",
        "data:text/html,<b>x</b>",
    ] {
        let segs = split_linkified_segments(bad, true);
        assert!(segs.iter().all(|s| matches!(s, LinkifiedSegment::Plain(_))), "invalid URL `{bad}` stayed plain: {segs:?}");
    }

    // P1 #8 & P2 #3: Bidi overrides, C1 controls, non-ASCII whitespace, CJK punctuation, and backticks terminate URLs.
    let bidi = split_linkified_segments("See https://example.com/a\u{202E}txt", true);
    assert!(matches!(bidi.get(1), Some(LinkifiedSegment::Link { href, .. }) if href == "https://example.com/a"), "{bidi:?}");
    let c1 = split_linkified_segments("See https://example.com/ok\u{0085}next", true);
    assert!(matches!(c1.get(1), Some(LinkifiedSegment::Link { href, .. }) if href == "https://example.com/ok"), "{c1:?}");
    let nbsp = split_linkified_segments("Go\u{00A0}https://example.com/p\u{3000}end", true);
    assert!(matches!(nbsp.get(1), Some(LinkifiedSegment::Link { href, .. }) if href == "https://example.com/p"), "{nbsp:?}");
    let cjk = split_linkified_segments("参照「https://example.com/doc」。次", true);
    assert!(matches!(cjk.get(1), Some(LinkifiedSegment::Link { href, .. }) if href == "https://example.com/doc"), "{cjk:?}");
    let backtick = split_linkified_segments("Run `https://nativeview.org/docs` now", true);
    assert!(matches!(backtick.get(1), Some(LinkifiedSegment::Link { href, .. }) if href == "https://nativeview.org/docs"), "{backtick:?}");

    // Comma-separated malformed URLs and trailing brackets stay strictly O(N) by deterministic step count.
    let malformed = "https://bad,".repeat(10_000);
    let (msegs, msteps) = split_linkified_segments_with_steps(&malformed, true);
    assert!(msegs.iter().all(|s| matches!(s, LinkifiedSegment::Plain(_))));
    assert!(
        msteps <= 4 * malformed.len(),
        "malformed URL scan must stay O(N): {msteps} steps for {} bytes",
        malformed.len()
    );

    let brackets = format!("https://example.com/a{}", ")".repeat(5_000));
    let (bsegs, bsteps) = split_linkified_segments_with_steps(&brackets, true);
    assert!(matches!(bsegs.first(), Some(LinkifiedSegment::Link { href, .. }) if href == "https://example.com/a"));
    assert!(bsteps <= 4 * brackets.len(), "bracket trim must stay O(N): {bsteps} steps");

    let clicked = Rc::new(RefCell::new(Vec::<String>::new()));
    let clicked_c = Rc::clone(&clicked);
    let mut h = UiHarness::new(move || {
        let clicked_c = Rc::clone(&clicked_c);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                LinkifiedText(
                    test_id: "lt",
                    text: "Docs at https://nativeview.org/docs",
                    on_link_press: move |href: String| clicked_c.borrow_mut().push(href),
                )
            }
        }
    });
    let link_node = h
        .surface
        .store()
        .live_nodes()
        .find(|&id| h.surface.store().try_row::<DebugId>(id).is_some_and(|d| d.slot() == "linkified-link"))
        .expect("linkified link node");
    assert_eq!(h.surface.store().try_row::<Accessibility>(link_node).and_then(|a| a.role()), Some(AriaRole::Link));
    // P1 #4: LinkifiedText link emits a `:focus-visible` outline rule.
    let link_rules = h
        .surface
        .store()
        .try_row::<Responsive>(link_node)
        .and_then(|r| h.surface.store().resource::<StyleRules>(r.style_rules()))
        .expect("linkified link style rules");
    let mut has_fv_outline = false;
    visit_state_style_rules_in_cascade(link_rules, InteractionState::FOCUS_VISIBLE, |pv| {
        if pv.get_prop(Visual::OUTLINE_WIDTH).is_some_and(|w| w >= 2.0) {
            has_fv_outline = true;
        }
    });
    assert!(has_fv_outline, "LinkifiedText link must emit a :focus-visible outline");

    // P2 #6 & P1 #7: Space does NOT activate role="link"; Enter DOES activate and prevents default.
    let push_kd = |h: &mut UiHarness, key: &str, code: &str| {
        let mut b = EventBatchBuf::new();
        b.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT, node: link_node, timestamp: TimestampUs(h.next_ts()),
            key, code, flags: EventFlags::EMPTY, key_code: 0,
        });
        h.dispatch(&b);
    };
    push_kd(&mut h, " ", "Space");
    assert!(clicked.borrow().is_empty(), "Space must not activate role=link");
    push_kd(&mut h, "Enter", "Enter");
    assert!(h.surface.take_default_prevented(), "Enter on LinkifiedText link must prevent_default");
    assert_eq!(*clicked.borrow(), vec!["https://nativeview.org/docs".to_owned()]);

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, link_node, TimestampUs(h.next_ts()), 4.0, 4.0);
    h.dispatch(&batch);
    assert_eq!(clicked.borrow().len(), 2);
}
