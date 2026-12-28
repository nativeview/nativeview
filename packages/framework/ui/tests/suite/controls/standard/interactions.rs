//! Behavioral & edge-case tests for `AlertDialog` (Escape + focus restore + untagged body
//! focus + pointer-focus Tab/Shift+Tab on no-KeyDown body descendant + negative-tabindex/hidden
//! skip), `PasswordInput` (selection preservation across reveal/remask), `Breadcrumb` (ellipsis
//! expansion focus + dynamic mutations + collision-free IDs), `SkipLink` (repeatable real focus +
//! offscreen scroll with geometry verification + ineligible/missing-target safety), `EmptyState`,
//! and `Pagination`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, EventFlags, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_engine::StoreBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::{
    visit_state_style_rules_in_cascade, FocusModality, InteractionState,
};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaRole, AriaTriState, DebugId, Interaction, Layout,
    PointerEvents, Responsive, Scroll, ScrollAxes, Visual,
};
use nativeview_tables::LayoutDirection;
use nativeview_text_input::{TextInput, TextInputEventBufExt, TextSelection};
use nativeview_ui::prelude::*;
use nativeview_ui::{
    breadcrumb_visible_entries, normalize_skip_target, AlertDialogInitialFocus, BreadcrumbEntry,
    BreadcrumbItem, Pagination, PaginationState,
};
use nativeview_view::{view, AnyView, ChildrenFn, Node, ScrollProps, Text};

use crate::common::{live_texts, UiHarness};

#[test]
fn alert_dialog_escape_focus_restore_pointer_tab_untagged_body_and_reopen() {
    let confirmed = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(AtomicUsize::new(0));
    let focused_log = Rc::new(RefCell::new(Vec::<Option<String>>::new()));
    let open_handle: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));

    let (confirmed_c, cancelled_c) = (Arc::clone(&confirmed), Arc::clone(&cancelled));
    let (focused_c, open_h) = (Rc::clone(&focused_log), Rc::clone(&open_handle));

    let mut h = UiHarness::new(move || {
        let open = Signal::new(true);
        *open_h.borrow_mut() = Some(open);
        let (confirmed_c, cancelled_c) = (Arc::clone(&confirmed_c), Arc::clone(&cancelled_c));
        let focused_c = Rc::clone(&focused_c);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                FocusScopeProvider {
                    Col {
                        Button(id: "opener-btn", test_id: "opener-btn", label: "Delete")
                        AlertDialog(
                            open: open,
                            title: "Delete project?",
                            description: "This action cannot be undone.",
                            cancel_label: "Keep project",
                            confirm_label: "Delete",
                            destructive: true,
                            previous_focus: "opener-btn",
                            initial_focus: Some(AlertDialogInitialFocus::Cancel),
                            test_id: "del-alert",
                            on_confirm: move |()| { confirmed_c.fetch_add(1, Ordering::SeqCst); },
                            on_cancel: move |()| { cancelled_c.fetch_add(1, Ordering::SeqCst); },
                            on_open_change: move |next: bool| open.set(next),
                            on_focus_change: move |f: Option<String>| focused_c.borrow_mut().push(f),
                            children: ChildrenFn::new(|| {
                                AnyView::new(view! {
                                    Col {
                                        // Untagged focusable body button (no id/test_id) MUST still be tabbable!
                                        Button(label: "Untagged details"),
                                        // Focusable body control with NO KeyDown listener of its own!
                                        {
                                            Node::new()
                                                .debug_id("body-no-keydown")
                                                .test_id("body-no-keydown")
                                                .with(nativeview_ui::parts::InteractionProps::new().focusable(true).tab_index(Some(0i16)))
                                                .child(Text("Body control"))
                                        }
                                        // Negative tab_index + disabled MUST be skipped by focus_query!
                                        {
                                            Node::new()
                                                .debug_id("neg-tab")
                                                .with(nativeview_ui::parts::InteractionProps::new().focusable(true).tab_index(-1i16))
                                                .child(Text("Not tabbable"))
                                        }
                                        Button(id: "disabled-body", disabled: true, label: "Disabled")
                                    }
                                })
                            }),
                        )
                    }
                }
            }
        }
    });

    let dlg_id = h.find("del-alert");
    let a11y = h.surface.store().try_row::<Accessibility>(dlg_id).expect("a11y");
    assert_eq!(a11y.role(), Some(AriaRole::AlertDialog));
    assert!(a11y.modal());
    let overlay = h.surface.store().try_row::<nativeview_tables::tables::Overlay>(dlg_id).expect("overlay");
    assert!(!overlay.options().contains(nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS));

    // Pointer-focus the no-KeyDown body descendant -> Tab steps to Cancel; Shift+Tab returns to it;
    // another Shift+Tab reaches the untagged body button!
    let untagged_btn = h
        .surface
        .store()
        .live_nodes()
        .find(|&id| {
            h.surface.store().try_row::<Accessibility>(id).is_some_and(|a| a.role() == Some(AriaRole::Button))
                && h.surface.store().try_row::<DebugId>(id).is_none_or(|d| d.id().is_empty() && d.test_id().is_empty())
        })
        .expect("untagged body button");
    let body_no_kd = h.find("body-no-keydown");
    let cancel_node = h.find("del-alert-cancel");
    h.backend.set_focus(h.surface.store(), Some(body_no_kd), FocusModality::Pointer);

    h.keydown("body-no-keydown", "Tab", false);
    assert_eq!(h.backend.interaction_tracker().focused(), Some(cancel_node), "Tab from no-KeyDown body moves to Cancel");

    h.keydown("del-alert-cancel", "Tab", true);
    assert_eq!(h.backend.interaction_tracker().focused(), Some(body_no_kd), "Shift+Tab returns to no-KeyDown body");

    h.keydown("body-no-keydown", "Tab", true);
    assert_eq!(h.backend.interaction_tracker().focused(), Some(untagged_btn), "Shift+Tab reaches untagged body button");

    {
        let log = focused_log.borrow();
        assert!(log.iter().flatten().any(|id| id.starts_with("nv-node-") || id.starts_with("node-")), "untagged focusable button reached: {log:?}");
        assert!(!log.iter().flatten().any(|id| id == "neg-tab" || id == "disabled-body"), "skipped non-tabbable: {log:?}");
    }

    // Escape closes and restores real host focus to `opener-btn` without mutating `autofocus`.
    let opener_id = h.find("opener-btn");
    h.keydown("del-alert", "Escape", false);
    assert_eq!(cancelled.load(Ordering::SeqCst), 1);
    assert!(h.maybe_find("del-alert").is_none());
    assert_eq!(focused_log.borrow().last().and_then(|s| s.as_deref()), Some("opener-btn"));
    assert_eq!(h.backend.interaction_tracker().focused(), Some(opener_id), "Escape restores real host focus");
    assert!(
        !h.surface.store().try_row::<Interaction>(opener_id).is_some_and(|i| i.autofocus()),
        "host focus restoration must not pollute autofocus"
    );

    // Reopen mounts repeatable body children again, and Confirm closes.
    h.surface.in_root_scope(|| open_handle.borrow().expect("open signal").set(true));
    h.render();
    assert!(live_texts(h.surface.store()).iter().any(|t| t == "Untagged details"));
    h.press("del-alert-confirm");
    assert_eq!(confirmed.load(Ordering::SeqCst), 1);
    assert!(h.maybe_find("del-alert").is_none());
}

#[test]
fn password_input_preserves_selection_stable_aria_and_external_reveal() {
    let rev_handle: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let rev_h = Rc::clone(&rev_handle);

    let mut h = UiHarness::new(move || {
        let val = Signal::new(String::from("hunter2"));
        let rev = Signal::new(false);
        *rev_h.borrow_mut() = Some(rev);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                PasswordInput(
                    test_id: "pw",
                    label: "Password",
                    value: move || val.get(),
                    revealed: move || Some(rev.get()),
                    on_change: move |s: String| val.set(s),
                    on_revealed_change: move |r: bool| rev.set(r),
                )
            }
        }
    });

    let field_before = h.find("pw");
    let toggle_id = h.find("pw-toggle");
    // P1 #3: PasswordInput frame carries a `:focus-within` ring rule (since `field` is focusable).
    let frame_id = h
        .surface
        .store()
        .live_nodes()
        .find(|&id| h.surface.store().try_row::<DebugId>(id).is_some_and(|d| d.slot() == "password-input-frame"))
        .expect("password-input-frame");
    let frame_rules = h
        .surface
        .store()
        .try_row::<Responsive>(frame_id)
        .and_then(|r| h.surface.store().resource::<StyleRules>(r.style_rules()))
        .expect("password frame style rules");
    let mut has_focus_within_ring = false;
    visit_state_style_rules_in_cascade(frame_rules, InteractionState::FOCUS_WITHIN, |pv| {
        if let Some(bb_id) = pv.get_res_id(Visual::BOX_BORDERS)
            && let Some(bb) = h.surface.store().resource::<nativeview_tables::tables::BoxBorders>(bb_id)
            && bb.has_ring()
        {
            has_focus_within_ring = true;
        }
    });
    assert!(has_focus_within_ring, "PasswordInput frame must emit a :focus-within ring");
    assert!(h.surface.store().try_row::<TextInput>(field_before).expect("TextInput").secure());
    let a11y_before = h.surface.store().try_row::<Accessibility>(toggle_id).expect("a11y");
    assert_eq!(a11y_before.pressed(), Some(AriaTriState::False));
    assert_eq!(a11y_before.label(), "Show password");

    let mut sel_batch = EventBatchBuf::new();
    sel_batch.push_selection_change(SurfaceId::ROOT, field_before, TimestampUs(h.next_ts()), TextSelection::new(2, 5));
    h.dispatch(&sel_batch);
    let gen_before = h.surface.store().try_row::<TextInput>(field_before).expect("TextInput").selection_gen();

    h.press("pw-toggle");
    assert_eq!(h.find("pw"), field_before);
    let ti_after = h.surface.store().try_row::<TextInput>(field_before).expect("TextInput");
    assert!(!ti_after.secure());
    assert_eq!((ti_after.selection_start(), ti_after.selection_end()), (2, 5));
    assert!(ti_after.selection_gen() > gen_before, "toggle reveal must re-apply selection");
    let a11y_after = h.surface.store().try_row::<Accessibility>(toggle_id).expect("a11y");
    assert_eq!(a11y_after.pressed(), Some(AriaTriState::True));
    assert_eq!(a11y_after.label(), "Show password");

    let gen_mid = ti_after.selection_gen();
    h.surface.in_root_scope(|| rev_handle.borrow().expect("rev signal").set(false));
    h.render();
    let ti_ext = h.surface.store().try_row::<TextInput>(field_before).expect("TextInput");
    assert!(ti_ext.secure());
    assert_eq!((ti_ext.selection_start(), ti_ext.selection_end()), (2, 5));
    assert!(ti_ext.selection_gen() > gen_mid);
}

#[test]
fn breadcrumb_expansion_dynamic_mutations_skip_link_scroll_and_pagination_edges() {
    assert_eq!(
        breadcrumb_visible_entries(5, Some(3), false),
        vec![BreadcrumbEntry::Item(0), BreadcrumbEntry::Ellipsis(3), BreadcrumbEntry::Item(4)]
    );
    assert_eq!(normalize_skip_target(" #main-content "), "main-content");

    let selected_crumb = Arc::new(AtomicUsize::new(99));
    let skipped = Rc::new(RefCell::new(String::new()));
    let page_obs = Rc::new(RefCell::new(3u64));
    let items_handle: Rc<RefCell<Option<LocalSignal<Vec<BreadcrumbItem>>>>> = Rc::new(RefCell::new(None));

    let (selected_c, skipped_c, page_c) = (Arc::clone(&selected_crumb), Rc::clone(&skipped), Rc::clone(&page_obs));
    let items_h = Rc::clone(&items_handle);

    let mut h = UiHarness::new(move || {
        let page_sig = LocalSignal::new(PaginationState::new(3, 10, Some(100)));
        let crumbs = LocalSignal::new(vec![
            BreadcrumbItem::new("Home").id("ellipsis").href("/"),
            BreadcrumbItem::new("Locked").id("locked").disabled(true).href("/locked"),
            BreadcrumbItem::new("Settings").id("item-0").href("/settings"),
            BreadcrumbItem::new("Tokens").id("tokens"),
        ]);
        *items_h.borrow_mut() = Some(crumbs);
        let (selected_c, skipped_c, page_c) = (Arc::clone(&selected_c), Rc::clone(&skipped_c), Rc::clone(&page_c));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    Button(id: "away-btn", test_id: "away-btn", label: "Away")
                    SkipLink(
                        test_id: "skip",
                        target_id: "#main-content",
                        direction: Some(LayoutDirection::Rtl),
                        on_activate: move |t: String| *skipped_c.borrow_mut() = t,
                    )
                    SkipLink(test_id: "skip-disabled", target_id: "#disabled-landmark")
                    SkipLink(test_id: "skip-missing", target_id: "#nonexistent"),
                    {
                        // Real scroll container placing `#main-content` offscreen at y = 900px.
                        Node::new()
                            .test_id("skip-scroller")
                            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                            .style(TypedStyle::new().width_px(300.0).height_px(200.0))
                            .child(
                                Node::new()
                                    .style(TypedStyle::new().flex_col().width_px(300.0))
                                    .child(Node::new().style(TypedStyle::new().height_px(900.0).flex_shrink(0.0)))
                                    .child(
                                        Node::new()
                                            .debug_id("main-content")
                                            .test_id("main-content")
                                            .with(nativeview_ui::parts::InteractionProps::new().focusable(true).tab_index(-1i16))
                                            .style(TypedStyle::new().height_px(40.0).flex_shrink(0.0))
                                            .child(Text("Main landmark")),
                                    )
                                    .child(
                                        Node::new()
                                            .debug_id("disabled-landmark")
                                            .test_id("disabled-landmark")
                                            .with(nativeview_ui::parts::InteractionProps::new().focusable(true).disabled(true).tab_index(-1i16))
                                            .style(TypedStyle::new().height_px(40.0).flex_shrink(0.0))
                                            .child(Text("Disabled landmark")),
                                    ),
                            )
                    }
                    Breadcrumb(
                        test_id: "crumbs",
                        items: move || crumbs.get(),
                        max_items: Some(3usize),
                        on_select: move |idx: usize| { selected_c.store(idx, Ordering::SeqCst); },
                    )
                    EmptyState(
                        test_id: "empty",
                        title: "No messages yet",
                        description: "New activity appears here.",
                        bordered: true,
                        action: AnyView::new(view! { Button(label: "Compose") }),
                    )
                    Pagination(
                        test_id: "pager",
                        state: move || Some(page_sig.get()),
                        show_edges: true,
                        on_page_change: move |p: u64| {
                            *page_c.borrow_mut() = p;
                            page_sig.set(PaginationState::new(p, 10, Some(100)));
                        },
                    )
                }
            }
        }
    });

    let main_id = h.find("main-content");
    let away_id = h.find("away-btn");
    let scroller_id = h.find("skip-scroller");
    let skip_id = h.find("skip");

    // P1 #2: Unfocused SkipLink has zero padding/border and `pointer-events: none`.
    {
        let store = h.surface.store();
        let skip_layout = store.try_row::<Layout>(skip_id).expect("skip layout");
        let skip_vis = store.try_row::<Visual>(skip_id).expect("skip vis");
        let skip_inter = store.try_row::<Interaction>(skip_id).expect("skip interaction");
        assert_eq!(skip_layout.padding_left(), nativeview_store::Length::points(0.0));
        assert_eq!(skip_layout.padding_top(), nativeview_store::Length::points(0.0));
        assert_eq!(skip_vis.border_width(), 0.0);
        assert_eq!(skip_inter.pointer_events(), Some(PointerEvents::None));
    }
    // Focusing SkipLink reveals padding, border, and pointer interactivity.
    let mut focus_skip = EventBatchBuf::new();
    focus_skip.push_focus(SurfaceId::ROOT, skip_id, TimestampUs(h.next_ts()));
    h.dispatch(&focus_skip);
    {
        let store = h.surface.store();
        let skip_vis = store.try_row::<Visual>(skip_id).expect("focused skip vis");
        assert!(skip_vis.border_width() >= 2.0, "focused SkipLink must reveal border");
        assert_ne!(
            store.try_row::<Interaction>(skip_id).and_then(|i| i.pointer_events()),
            Some(PointerEvents::None),
            "focused SkipLink must restore pointer events"
        );
    }

    // P1 #7 & P2 #6: Space on SkipLink does NOT activate; Enter DOES and calls prevent_default().
    let mut skip_space = EventBatchBuf::new();
    skip_space.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: skip_id,
        timestamp: TimestampUs(h.next_ts()),
        key: " ",
        code: "Space",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    h.dispatch(&skip_space);
    assert!(skipped.borrow().is_empty(), "Space must not activate role=link SkipLink");
    let mut skip_enter = EventBatchBuf::new();
    skip_enter.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: skip_id,
        timestamp: TimestampUs(h.next_ts()),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    h.dispatch(&skip_enter);
    assert!(h.surface.take_default_prevented(), "Enter on SkipLink must call prevent_default");
    assert_eq!(skipped.borrow().as_str(), "main-content");
    skipped.borrow_mut().clear();
    let mut blur_skip = EventBatchBuf::new();
    blur_skip.push_blur(SurfaceId::ROOT, skip_id, TimestampUs(h.next_ts()));
    h.dispatch(&blur_skip);
    // Reset scroller/focus for the offscreen-scroll verification below.
    h.backend.set_focus(h.surface.store(), Some(away_id), FocusModality::Keyboard);
    h.scroll("skip-scroller", 0.0);
    h.render();

    // Pre-activation geometry: scroller at y=0, `#main-content` offscreen below viewport.
    let scroller_rect = h
        .backend
        .scene()
        .visual_rect_of(h.surface.store(), scroller_id)
        .expect("scroller rect");
    let main_rect = h
        .backend
        .scene()
        .visual_rect_of(h.surface.store(), main_id)
        .expect("main rect");
    assert_eq!(h.backend.scene().scroll_offset(scroller_id).1, 0.0);
    assert!(
        main_rect.y >= scroller_rect.y + scroller_rect.height,
        "target must start offscreen: main={main_rect:?}, scroller={scroller_rect:?}"
    );

    // 1. Disabled landmark is ineligible: must neither take focus nor scroll the container.
    h.backend.set_focus(h.surface.store(), Some(away_id), FocusModality::Keyboard);
    h.press("skip-disabled");
    assert_eq!(h.backend.interaction_tracker().focused(), Some(away_id), "ineligible target must not steal focus");
    assert_eq!(h.backend.scene().scroll_offset(scroller_id).1, 0.0, "ineligible target must not scroll");

    // 2. First SkipLink activation focuses `#main-content`, pumps pending layout/scroll metrics to
    //    `use_scroll_into_view_controller`, and reveals `#main-content` inside the viewport!
    h.press("skip");
    let mut metric_batch = EventBatchBuf::with_capacity(32, 0);
    h.backend.drain_events(&mut metric_batch);
    if !metric_batch.is_empty() {
        let _ = h.dispatch_events(metric_batch.as_validated());
        h.render();
    }
    h.scroll("skip-scroller", 0.0);
    metric_batch.clear();
    h.backend.drain_events(&mut metric_batch);
    if !metric_batch.is_empty() {
        let _ = h.dispatch_events(metric_batch.as_validated());
        h.render();
    }
    h.render();

    assert_eq!(skipped.borrow().as_str(), "main-content");
    assert_eq!(h.backend.interaction_tracker().focused(), Some(main_id), "SkipLink must focus target landmark");
    assert!(!h.surface.store().try_row::<Interaction>(main_id).is_some_and(|i| i.autofocus()));
    let req_y = h
        .surface
        .store()
        .try_row::<Scroll>(scroller_id)
        .and_then(|s| s.requested_scroll_y())
        .unwrap_or_default();
    let live_y = h.backend.scene().scroll_offset(scroller_id).1;
    assert!(req_y > 0.0, "SkipLink must issue requested_scroll_y > 0 (got {req_y})");
    assert!(live_y > 0.0, "scroller offset must advance (got {live_y})");
    let main_after = h
        .backend
        .scene()
        .visual_rect_of(h.surface.store(), main_id)
        .expect("main rect after scroll");
    assert!(
        main_after.y >= scroller_rect.y - 1.0
            && main_after.y + main_after.height <= scroller_rect.y + scroller_rect.height + 1.0,
        "target must be visible in scroller after SkipLink: after={main_after:?}, scroller={scroller_rect:?}, scroll_y={live_y}"
    );

    // 3. Move focus elsewhere and activate SkipLink a SECOND time -> repeatable host focus works!
    h.backend.set_focus(h.surface.store(), Some(away_id), FocusModality::Keyboard);
    assert_eq!(h.backend.interaction_tracker().focused(), Some(away_id));
    h.press("skip");
    assert_eq!(h.backend.interaction_tracker().focused(), Some(main_id), "repeated SkipLink must re-focus target");

    // 4. Missing target is a safe no-op even without FocusScopeProvider.
    h.press("skip-missing");

    // 5. Expand breadcrumb ellipsis -> skips disabled idx 1 ("locked") and focuses enabled idx 2 ("item-0")!
    let ellipsis_id = h
        .surface
        .store()
        .live_nodes()
        .find(|&id| h.surface.store().try_row::<DebugId>(id).is_some_and(|d| d.slot() == "breadcrumb-ellipsis"))
        .expect("ellipsis button");
    let mut eb = EventBatchBuf::new();
    eb.push_press(SurfaceId::ROOT, ellipsis_id, TimestampUs(h.next_ts()), 4.0, 4.0);
    h.dispatch(&eb);
    assert!(live_texts(h.surface.store()).iter().any(|t| t == "Settings"));
    let settings_node = h
        .surface
        .store()
        .live_nodes()
        .find(|&id| h.surface.store().try_row::<DebugId>(id).is_some_and(|d| d.id().ends_with("-id-item-0")))
        .expect("revealed enabled crumb");
    assert_eq!(
        h.backend.interaction_tracker().focused(),
        Some(settings_node),
        "expanding ellipsis must move real host focus to first enabled newly revealed crumb"
    );

    // 6. Space on Breadcrumb link does NOT activate; Enter calls prevent_default() and emits index.
    let mut crumb_space = EventBatchBuf::new();
    crumb_space.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: settings_node,
        timestamp: TimestampUs(h.next_ts()),
        key: " ",
        code: "Space",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    h.dispatch(&crumb_space);
    assert_eq!(selected_crumb.load(Ordering::SeqCst), 99, "Space must not activate Breadcrumb link");

    let mut crumb_enter = EventBatchBuf::new();
    crumb_enter.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: settings_node,
        timestamp: TimestampUs(h.next_ts()),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    h.dispatch(&crumb_enter);
    assert!(h.surface.take_default_prevented(), "Enter on Breadcrumb link must call prevent_default");
    assert_eq!(selected_crumb.load(Ordering::SeqCst), 2);

    // 7. Appending a new crumb dynamically keeps EXACTLY one `aria-current="page"`.
    h.surface.in_root_scope(|| {
        items_handle.borrow().expect("items").with_mut(|list| {
            list.push(BreadcrumbItem::new("Audit").id("audit"));
        });
    });
    h.render();
    let current_count = h
        .surface
        .store()
        .live_nodes()
        .filter(|&id| h.surface.store().try_row::<Accessibility>(id).is_some_and(|a| a.current() == Some(AriaCurrent::Page)))
        .count();
    assert_eq!(current_count, 1, "appending crumb must leave exactly one aria-current=page");

    assert!(h.maybe_find("empty").is_some());
    assert!(live_texts(h.surface.store()).iter().any(|t| t == "No messages yet"));
    h.press("pagination-last");
    assert_eq!(*page_obs.borrow(), 10);
    h.press("pagination-first");
    assert_eq!(*page_obs.borrow(), 1);
}
