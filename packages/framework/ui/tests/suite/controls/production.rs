//! Deep state-machine and live `HeadlessBackend` E2E rendering tests for:
//! - Anchored `Popover`, `Tooltip`, and `DropdownMenu` collision-flipping integration
//! - `Combobox` / `ComboboxState` (single & multi-select, custom filter, IME guard, ARIA)
//! - `SplitPane` / `SplitPaneState` (horizontal/vertical, clamping, collapse/restore, keyboard)
//! - `BottomSheet` / `BottomSheetState` (multi-detent, flick velocity, inner-scroll handoff)

use crate::common;

use common::UiHarness;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_ui::prelude::*;
use nativeview_ui::Orientation;
use nativeview_view::{component, view, AnyView, Text, View};

// ---------------------------------------------------------------------------
// 1. Anchored Overlay Wiring E2E (`Popover`, `Tooltip`, `DropdownMenu`)
// ---------------------------------------------------------------------------

#[component]
fn AnchoredOverlaysApp() -> impl View {
    let vp = Viewport::new(800.0, 600.0);
    let bottom_right_anchor = Rect::new(720.0, 540.0, 60.0, 36.0);
    let top_edge_anchor = Rect::new(350.0, 10.0, 80.0, 28.0);
    let items = vec![
        MenuItem::new("open", "Open"),
        MenuItem::new("delete", "Delete").destructive(true),
    ];

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col(padding: 8.0, gap: 8.0) {
                Popover(
                    test_id: "anchored-pop",
                    open: true,
                    trigger_label: "Info",
                    anchor_rect: bottom_right_anchor,
                    overlay_size: Size::new(200.0, 120.0),
                    viewport: vp,
                    position_options: PositionOptions::new(Placement::BottomStart).with_auto_size(true),
                ) {
                    "Body"
                }
                Tooltip(
                    test_id: "anchored-tip",
                    open: true,
                    content: "Tip",
                    anchor_rect: top_edge_anchor,
                    overlay_size: Size::new(140.0, 36.0),
                    viewport: vp,
                ) {
                    "Hover"
                }
                DropdownMenu(
                    test_id: "anchored-menu",
                    open: true,
                    trigger_label: "Actions",
                    items: items,
                    anchor_rect: bottom_right_anchor,
                    overlay_size: Size::new(180.0, 100.0),
                    viewport: vp,
                )
            }
        }
    }
}

#[test]
fn anchored_overlays_flip_and_expose_computed_geometry() {
    let h = UiHarness::new(|| AnchoredOverlaysApp::builder().build());

    // Popover at bottom-right with BottomStart double-flips to TopEnd.
    let pop = h.find("anchored-pop-content");
    assert_eq!(h.raw_str(pop, "data-placement"), Some("top-end"));
    assert_eq!(h.raw_str(pop, "data-flipped"), Some("true"));
    assert!(h.raw_str(pop, "data-arrow-x").is_some());

    // Tooltip defaults to Top; at y=10 it collides with top edge and flips to Bottom.
    let tip = h.find("anchored-tip-bubble");
    assert_eq!(h.raw_str(tip, "data-placement"), Some("bottom"));
    assert_eq!(h.raw_str(tip, "data-flipped"), Some("true"));

    // DropdownMenu defaults to BottomStart; at bottom-right it double-flips to TopEnd.
    let menu = h.find("anchored-menu-menu");
    assert_eq!(h.raw_str(menu, "data-placement"), Some("top-end"));
    assert_eq!(h.raw_str(menu, "data-flipped"), Some("true"));
}

// ---------------------------------------------------------------------------
// 2. Combobox State Machine + HeadlessBackend E2E
// ---------------------------------------------------------------------------

#[test]
fn combobox_state_keyboard_multi_select_custom_filter_and_ime_guard() {
    let opts = vec![
        ComboboxOption::new("rs", "Rust"),
        ComboboxOption::new("py", "Python").disabled(true),
        ComboboxOption::new("ts", "TypeScript"),
        ComboboxOption::new("rb", "Ruby"),
    ];

    // Single-select navigation skips disabled Python, wraps around, and selects on Enter.
    let mut single = ComboboxState::new(opts.clone(), false);
    assert_eq!(single.handle_key("ArrowDown"), ComboboxAction::Opened);
    assert_eq!(
        single.active_option_id("lang").as_deref(),
        Some("lang-option-rs")
    );
    assert_eq!(
        single.handle_key("ArrowDown"),
        ComboboxAction::Highlighted(Some("ts".into()))
    );
    assert_eq!(
        single.handle_key("End"),
        ComboboxAction::Highlighted(Some("rb".into()))
    );
    assert_eq!(
        single.handle_key("Home"),
        ComboboxAction::Highlighted(Some("rs".into()))
    );
    assert_eq!(
        single.handle_key("ArrowUp"),
        ComboboxAction::Highlighted(Some("rb".into()))
    );
    assert_eq!(
        single.handle_key("Enter"),
        ComboboxAction::Selected("rb".into())
    );
    assert!(!single.is_open());
    assert_eq!(single.query(), "Ruby");
    assert_eq!(single.selected(), &["rb"]);

    // Custom filter predicate (prefix-only match).
    single.set_query_with_filter("ru", |opt, q| {
        opt.label
            .as_bytes()
            .get(..q.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(q.as_bytes()))
    });
    let labels: Vec<&str> = single
        .filtered_options()
        .iter()
        .map(|o| o.label.as_str())
        .collect();
    assert_eq!(labels, vec!["Rust", "Ruby"]);

    // Multi-select + Backspace removes last tag only when query is empty + IME composing guard.
    let mut multi = ComboboxState::new(opts, true);
    multi.open();
    assert_eq!(
        multi.handle_key("Enter"),
        ComboboxAction::Selected("rs".into())
    );
    assert!(multi.is_open()); // stays open in multi mode
    assert_eq!(
        multi.handle_key("ArrowDown"),
        ComboboxAction::Highlighted(Some("ts".into()))
    );
    assert_eq!(
        multi.handle_key("Enter"),
        ComboboxAction::Selected("ts".into())
    );
    assert_eq!(multi.selected(), &["rs", "ts"]);

    // IME composing active: Enter, Escape, Backspace, arrows MUST all be suppressed!
    multi.set_composing(true);
    assert_eq!(multi.handle_key("Enter"), ComboboxAction::None);
    assert_eq!(multi.handle_key("Escape"), ComboboxAction::None);
    assert_eq!(multi.handle_key("Backspace"), ComboboxAction::None);
    assert_eq!(multi.handle_key("ArrowDown"), ComboboxAction::None);
    assert!(multi.is_open());
    assert_eq!(multi.selected(), &["rs", "ts"]);

    // Ending composition restores Backspace-last-tag and Escape dismissal.
    multi.set_composing(false);
    assert_eq!(
        multi.handle_key("Backspace"),
        ComboboxAction::RemovedLastTag("ts".into())
    );
    assert_eq!(multi.selected(), &["rs"]);
    assert_eq!(multi.handle_key("Escape"), ComboboxAction::Closed);
    assert!(!multi.is_open());

    // Disabled option cannot be selected directly.
    assert_eq!(multi.select_value("py"), ComboboxAction::None);
}

#[component]
fn ComboboxApp() -> impl View {
    let chosen = LocalSignal::new(Vec::<String>::new());
    let loading = Signal::new(false);
    let composing = Signal::new(false);
    let opts = vec![
        ComboboxOption::new("rust", "Rust"),
        ComboboxOption::new("zig", "Zig").disabled(true),
        ComboboxOption::new("swift", "Swift"),
    ];
    let selected_txt = Text(move || chosen.with(|v| v.join(","))).test_id("cb-selected");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col(padding: 12.0, gap: 8.0) {
                {selected_txt}
                Combobox(
                    test_id: "cb",
                    label: "Languages",
                    options: opts,
                    multi: true,
                    loading: loading,
                    composing: composing,
                    on_change: move |vals: Vec<String>| chosen.set(vals),
                )
                Button(test_id: "toggle-loading", on_press: move |()| loading.update(|v| *v = !*v)) { "Load" }
                Button(test_id: "toggle-ime", on_press: move |()| composing.update(|v| *v = !*v)) { "IME" }
            }
        }
    }
}

#[test]
fn combobox_headless_e2e_aria_keyboard_tags_and_states() {
    let mut h = UiHarness::new(|| ComboboxApp::builder().build());

    let input = h.find("cb-input");
    assert_eq!(h.raw_str(input, "accessibilityRole"), Some("combobox"));
    assert_eq!(h.raw_str(input, "ariaExpanded"), Some("false"));
    assert_eq!(h.raw_str(input, "ariaControls"), Some("cb-listbox"));
    assert_eq!(h.raw_str(input, "ariaAutoComplete"), Some("list"));
    assert!(h.maybe_find("cb-listbox").is_none());

    // Focus opens listbox with role="listbox", ariaMultiSelectable="true", and active descendant.
    h.focus("cb-input");
    let input = h.find("cb-input");
    assert_eq!(h.raw_str(input, "ariaExpanded"), Some("true"));
    assert_eq!(
        h.raw_str(input, "ariaActiveDescendant"),
        Some("cb-option-rust")
    );
    let lb = h.find("cb-listbox");
    assert_eq!(h.raw_str(lb, "accessibilityRole"), Some("listbox"));
    assert_eq!(h.raw_str(lb, "ariaMultiSelectable"), Some("true"));
    assert_eq!(h.raw_bool(h.find("cb-option-zig"), "disabled"), Some(true));

    // ArrowDown skips disabled "zig" and highlights "swift"; Enter selects "swift".
    h.keydown("cb-input", "ArrowDown", false);
    assert_eq!(
        h.raw_str(h.find("cb-input"), "ariaActiveDescendant"),
        Some("cb-option-swift")
    );
    h.keydown("cb-input", "Enter", false);
    assert_eq!(h.text_of("cb-selected"), "swift");
    assert_eq!(
        h.raw_str(h.find("cb-option-swift"), "ariaSelected"),
        Some("true")
    );
    assert!(h.maybe_find("cb-tag-swift").is_some());

    // IME composing blocks Backspace from deleting the selected tag.
    h.press("toggle-ime");
    h.keydown("cb-input", "Backspace", false);
    assert_eq!(h.text_of("cb-selected"), "swift");
    h.press("toggle-ime");

    // Backspace when query is empty removes last tag.
    h.keydown("cb-input", "Backspace", false);
    assert_eq!(h.text_of("cb-selected"), "");

    // Typing a query with no match shows empty message; loading flag shows loading state.
    h.text_change("cb-input", "zzzzzz");
    assert!(h.maybe_find("cb-empty").is_some());
    h.press("toggle-loading");
    assert!(h.maybe_find("cb-loading").is_some());

    // Verify DOM id parity + top-layer Overlay on listbox before closing.
    assert_eq!(h.raw_str(h.find("cb-input"), "id"), Some("cb-input"));
    assert_eq!(h.raw_str(h.find("cb-listbox"), "id"), Some("cb-listbox"));
    assert_eq!(
        h.overlay_row(h.find("cb-listbox")),
        Some((
            nativeview_tables::tables::OverlayLayer::Popover,
            "cb-input".to_owned(),
            nativeview_tables::tables::OverlayFlags::OPEN
                | nativeview_tables::tables::OverlayFlags::FLIP
                | nativeview_tables::tables::OverlayFlags::SHIFT
                | nativeview_tables::tables::OverlayFlags::AUTO_SIZE
                | nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS
                | nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE,
        ))
    );

    // Escape closes listbox; declarative StateRules own focus visuals without focus-signal hacks.
    h.keydown("cb-input", "Escape", false);
    assert!(h.maybe_find("cb-listbox").is_none());
    let cb_input = h.find("cb-input");
    assert_eq!(
        h.cursor(cb_input),
        Some(nativeview_tables::interaction::CursorKind::Text)
    );
    assert!(h.has_state_rule(cb_input, nativeview_tables::interaction::InteractionState::FOCUS));
    assert_eq!(h.border_width(cb_input), 1.0);
}

#[component]
fn ComboboxExternalSyncApp() -> impl View {
    let selected = LocalSignal::new(vec!["rust".to_owned()]);
    let opts = vec![
        ComboboxOption::new("rust", "Rust"),
        ComboboxOption::new("swift", "Swift"),
    ];
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Combobox(
                    test_id: "sync-cb",
                    options: opts,
                    selected: selected,
                    multi: false,
                )
                Button(
                    test_id: "ext-set-swift",
                    on_press: move |()| selected.set(vec!["swift".to_owned()]),
                ) {
                    "SetSwift"
                }
            }
        }
    }
}

#[test]
fn combobox_syncs_external_selected_prop_and_real_option_ids() {
    let mut h = UiHarness::new(|| ComboboxExternalSyncApp::builder().build());
    h.focus("sync-cb-input");
    assert_eq!(
        h.raw_str(h.find("sync-cb-option-rust"), "id"),
        Some("sync-cb-option-rust")
    );
    assert_eq!(
        h.raw_str(h.find("sync-cb-option-rust"), "ariaSelected"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("sync-cb-option-swift"), "ariaSelected"),
        Some("false")
    );

    h.press("ext-set-swift");
    assert_eq!(
        h.raw_str(h.find("sync-cb-option-rust"), "ariaSelected"),
        Some("false")
    );
    assert_eq!(
        h.raw_str(h.find("sync-cb-option-swift"), "ariaSelected"),
        Some("true")
    );

    // Native light-dismiss `close` closes listbox & updates aria-expanded.
    h.custom("sync-cb-listbox", "close", false);
    assert!(h.maybe_find("sync-cb-listbox").is_none());
    assert_eq!(
        h.raw_str(h.find("sync-cb-input"), "ariaExpanded"),
        Some("false")
    );
}

// ---------------------------------------------------------------------------
// 3. SplitPane State Machine + HeadlessBackend E2E
// ---------------------------------------------------------------------------

#[test]
fn split_pane_state_clamping_collapse_drag_and_keyboard() {
    let mut sp = SplitPaneState::new(Orientation::Horizontal, 1006.0, 0.5)
        .with_divider_size(6.0)
        .with_min_primary(SplitBound::Pixels(200.0))
        .with_max_primary(SplitBound::Ratio(0.7))
        .with_min_secondary(SplitBound::Pixels(250.0));

    assert_eq!(sp.usable_size(), 1000.0);
    assert_eq!(sp.effective_bounds_px(), (200.0, 700.0));
    assert_eq!(sp.aria_value_min(), 0);
    assert_eq!(sp.clone().with_collapsible(false).aria_value_min(), 20);
    assert_eq!(sp.primary_px(), 500.0);
    assert_eq!(sp.secondary_px(), 500.0);

    assert_eq!(sp.apply_drag_delta(400.0), 700.0);
    assert_eq!(sp.secondary_px(), 300.0);
    assert_eq!(sp.apply_drag_delta(-900.0), 200.0);
    assert_eq!(sp.secondary_px(), 800.0);

    assert!(sp.handle_key("End", 50.0));
    assert_eq!(sp.primary_px(), 700.0);
    assert!(sp.handle_key("Home", 50.0));
    assert_eq!(sp.primary_px(), 200.0);
    assert!(sp.handle_key("ArrowRight", 50.0));
    assert_eq!(sp.primary_px(), 250.0);
    assert!(sp.handle_key("ArrowLeft", 25.0));
    assert_eq!(sp.primary_px(), 225.0);

    assert!(sp.collapse());
    assert!(sp.is_collapsed());
    assert_eq!(sp.primary_px(), 0.0);
    assert_eq!(sp.secondary_px(), 1000.0);
    assert!(sp.restore());
    assert!(!sp.is_collapsed());
    assert!((sp.primary_px() - 225.0).abs() < 1e-2);

    let mut vert = SplitPaneState::new(Orientation::Vertical, 506.0, 0.4)
        .with_divider_size(6.0)
        .with_min_primary(SplitBound::Ratio(0.2))
        .with_min_secondary(SplitBound::Ratio(0.2));
    assert!(!vert.handle_key("ArrowRight", 20.0));
    assert!(vert.handle_key("ArrowDown", 50.0));
    assert!((vert.primary_px() - 250.0).abs() < 1e-2);
    assert!(vert.handle_key("ArrowUp", 100.0));
    assert!((vert.primary_px() - 150.0).abs() < 1e-2);
}

#[component]
fn SplitPaneApp() -> impl View {
    let last_ratio = Signal::new(0.5f32);
    view! {
        ThemeProvider(theme: Theme::DARK) {
            SplitPane(
                test_id: "sp",
                orientation: Orientation::Horizontal,
                container_size: 806.0,
                divider_size: 6.0,
                initial_ratio: 0.5,
                min_primary: SplitBound::Pixels(160.0),
                max_primary: SplitBound::Pixels(600.0),
                min_secondary: SplitBound::Pixels(160.0),
                keyboard_step_px: 40.0,
                on_change: move |r: f32| last_ratio.set(r),
                primary: AnyView::new(Text(move || format!("Left {:.2}", last_ratio.get())).test_id("left-pane")),
                secondary: AnyView::new(Text("Right").test_id("right-pane")),
            )
        }
    }
}

#[test]
fn split_pane_headless_e2e_separator_aria_and_keyboard_resize() {
    let mut h = UiHarness::new(|| SplitPaneApp::builder().build());

    let div = h.find("sp-divider");
    assert_eq!(h.raw_str(div, "accessibilityRole"), Some("separator"));
    assert_eq!(h.raw_str(div, "ariaOrientation"), Some("vertical"));
    assert_eq!(h.raw_str(div, "ariaValueNow"), Some("50"));
    assert_eq!(h.raw_str(div, "ariaValueMin"), Some("0"));
    assert_eq!(h.raw_str(div, "ariaValueMax"), Some("75"));

    let primary_w0 = h.backend.layout_of(h.find("sp-primary")).unwrap().width;
    assert!((primary_w0 - 400.0).abs() < 1.0);

    h.keydown("sp-divider", "ArrowRight", false);
    assert_eq!(h.raw_str(h.find("sp-divider"), "ariaValueNow"), Some("55"));
    let primary_w1 = h.backend.layout_of(h.find("sp-primary")).unwrap().width;
    assert!((primary_w1 - 440.0).abs() < 1.0);

    // Enter collapses primary to 0px; Enter again restores to 440px.
    h.keydown("sp-divider", "Enter", false);
    assert_eq!(
        h.raw_str(h.find("sp-primary"), "data-collapsed"),
        Some("true")
    );
    assert_eq!(h.raw_str(h.find("sp-divider"), "ariaValueNow"), Some("0"));
    h.keydown("sp-divider", "Enter", false);
    assert_eq!(
        h.capture_mode(h.find("sp-divider")),
        Some(nativeview_tables::tables::PointerCaptureMode::OnPrimaryDown)
    );
    assert_eq!(
        h.cursor(h.find("sp-divider")),
        Some(nativeview_tables::interaction::CursorKind::ColResize)
    );
    h.pointer_event(
        "sp-divider",
        nativeview_abi::InteractionEvent::PointerDown,
        440.0,
        50.0,
        1,
        true,
    );
    h.pointer_event(
        "sp-divider",
        nativeview_abi::InteractionEvent::PointerMove,
        520.0,
        50.0,
        1,
        true,
    );
    h.pointer_event(
        "sp-divider",
        nativeview_abi::InteractionEvent::PointerUp,
        520.0,
        50.0,
        0,
        true,
    );
    h.press("sp-divider");
    assert_eq!(
        h.raw_str(h.find("sp-primary"), "data-collapsed"),
        Some("false")
    );
    let primary_w2 = h
        .backend
        .layout_of(h.find("sp-primary"))
        .expect("sp-primary layout")
        .width;
    assert!(
        (primary_w2 - 520.0).abs() < 1.0,
        "expected 520px after +80px drag, got {primary_w2}"
    );
}

// ---------------------------------------------------------------------------
// 4. BottomSheet State Machine + HeadlessBackend E2E
// ---------------------------------------------------------------------------

#[test]
fn bottom_sheet_set_value_percent_snaps_to_nearest_detent() {
    let mut sheet = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1,
        1000.0,
    )
    .with_open_immediate(true);
    let detent = |o: Option<SheetSnapOutcome>| match o {
        Some(SheetSnapOutcome::Snapped { detent, .. }) => Some(detent),
        other => panic!("expected Snapped, got {other:?}"),
    };
    assert_eq!(detent(sheet.set_value_percent(90.0, false)), Some(SheetDetent::Full));
    assert_eq!(detent(sheet.set_value_percent(30.0, false)), Some(SheetDetent::Peek));
    assert_eq!(detent(sheet.set_value_percent(0.0, false)), Some(SheetDetent::Peek));
    assert_eq!(detent(sheet.set_value_percent(64.0, false)), Some(SheetDetent::Half));
    assert_eq!(detent(sheet.set_value_percent(500.0, false)), Some(SheetDetent::Full));
    assert!(sheet.is_open());
    assert!(sheet.set_value_percent(f64::NAN, false).is_none());
    assert_eq!(sheet.active_detent(), SheetDetent::Full);
}

#[test]
fn bottom_sheet_snap_points_flick_velocity_and_inner_scroll_handoff() {
    let mut sheet = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Full, SheetDetent::Peek, SheetDetent::Half],
        1,
        1000.0,
    )
    .with_open_immediate(true);
    assert_eq!(sheet.active_detent(), SheetDetent::Half);
    assert!((sheet.extent_px() - 500.0).abs() < 1e-2);

    // Drag upward past Full detent: clamps extent to 0.92 with rubber-band overscroll.
    sheet.begin_drag(true);
    let res = sheet.update_drag_2d(nativeview_tables::LayoutDirection::Ltr, 0.0, -500.0, 0.0);
    match res {
        DragHandoff::SheetMoved {
            height_fraction, ..
        } => {
            assert!((height_fraction - 0.92).abs() < 1e-3);
        }
        other => panic!("expected SheetMoved, got {other:?}"),
    }

    // Inner scroll handoff when body-dragging downward with inner scroll_top > 0.
    sheet.snap_to(2, false);
    sheet.begin_drag(false);
    assert_eq!(
        sheet.update_drag_2d(nativeview_tables::LayoutDirection::Ltr, 0.0, 50.0, 100.0),
        DragHandoff::InnerScroll { delta: 50.0 }
    );
    let handoff = sheet.update_drag_2d(nativeview_tables::LayoutDirection::Ltr, 0.0, 150.0, 50.0);
    match handoff {
        DragHandoff::SheetMoved {
            height_fraction,
            consumed_delta,
            remaining_scroll_delta,
            ..
        } => {
            assert!((consumed_delta - 100.0).abs() < 1e-2);
            assert!((remaining_scroll_delta - 50.0).abs() < 1e-2);
            assert!((height_fraction - 0.82).abs() < 1e-3);
        }
        other => panic!("expected SheetMoved, got {other:?}"),
    }

    assert_eq!(
        sheet.end_drag(800.0, false),
        SheetSnapOutcome::Snapped {
            index: 1,
            detent: SheetDetent::Half,
            fraction: 0.50,
        }
    );
    assert_eq!(
        sheet.end_drag(-900.0, false),
        SheetSnapOutcome::Snapped {
            index: 2,
            detent: SheetDetent::Full,
            fraction: 0.92,
        }
    );

    sheet.open_at(0, false);
    sheet.begin_drag(true);
    let _ = sheet.update_drag_2d(nativeview_tables::LayoutDirection::Ltr, 0.0, 180.0, 0.0);
    assert_eq!(sheet.end_drag(20.0, false), SheetSnapOutcome::Dismissed);
    assert!(!sheet.is_open());

    sheet.open_at(0, false);
    assert_eq!(sheet.end_drag(750.0, false), SheetSnapOutcome::Dismissed);

    let mut persistent = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Custom(0.3), SheetDetent::Full],
        0,
        800.0,
    )
    .with_dismissible(false)
    .with_open_immediate(true);
    assert_eq!(
        persistent.end_drag(1200.0, false),
        SheetSnapOutcome::Snapped {
            index: 0,
            detent: SheetDetent::Custom(0.3),
            fraction: 0.3,
        }
    );
    assert!(persistent.is_open());
}

#[component]
fn BottomSheetApp() -> impl View {
    let open = Signal::new(true);
    let last_detent = LocalSignal::new(String::from("half"));
    let status = Text(move || format!("{}|{}", open.get(), last_detent.get()))
        .test_id("sheet-status");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                {status}
                BottomSheet(
                    test_id: "sheet",
                    open: open,
                    title: "Details",
                    viewport_height: 600.0,
                    initial_detent: 1usize,
                    on_dismiss: move |()| open.set(false),
                    on_detent_change: move |d: SheetDetent| {
                        last_detent.set(format!("{:.2}", d.fraction()));
                    },
                ) {
                    "Scrollable content"
                }
            }
        }
    }
}

#[test]
fn bottom_sheet_headless_e2e_detents_keyboard_and_dismiss() {
    let mut h = UiHarness::new(|| BottomSheetApp::builder().build());

    let sheet = h.find("sheet");
    assert_eq!(h.raw_str(sheet, "accessibilityRole"), Some("dialog"));
    assert_eq!(h.raw_str(sheet, "ariaModal"), Some("true"));
    assert_eq!(h.raw_str(sheet, "data-detent-fraction"), Some("0.50"));

    let handle = h.find("sheet-handle");
    assert_eq!(h.raw_str(handle, "accessibilityRole"), Some("slider"));
    assert_eq!(h.raw_str(handle, "ariaValueNow"), Some("50"));
    assert_eq!(h.raw_str(handle, "ariaValueMin"), Some("25"));
    assert_eq!(h.raw_str(handle, "ariaValueMax"), Some("92"));

    h.keydown("sheet-handle", "ArrowUp", false);
    assert_eq!(h.raw_str(h.find("sheet-handle"), "ariaValueNow"), Some("92"));
    assert_eq!(h.text_of("sheet-status"), "true|0.92");

    #[cfg(feature = "virtual-list")]
    h.scroll("sheet-scroll", 40.0);
    h.keydown("sheet-handle", "Home", false);
    assert_eq!(h.raw_str(h.find("sheet-handle"), "ariaValueNow"), Some("25"));
    assert_eq!(h.text_of("sheet-status"), "true|0.25");

    h.keydown("sheet-handle", "ArrowDown", false);
    assert!(h.maybe_find("sheet").is_none());
    assert_eq!(h.text_of("sheet-status"), "false|0.25");
}

#[test]
fn bottom_sheet_pointer_drag_snaps_and_dismisses_in_top_layer() {
    let mut h = UiHarness::new(|| BottomSheetApp::builder().build());
    let sheet = h.find("sheet");
    assert!(h.maybe_find("sheet-backdrop").is_none());
    assert_eq!(
        h.overlay_row(sheet),
        Some((
            nativeview_tables::tables::OverlayLayer::Modal,
            String::new(),
            nativeview_tables::tables::OverlayFlags::OPEN
                | nativeview_tables::tables::OverlayFlags::BACKDROP_SCRIM
                | nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS
                | nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE,
        ))
    );
    let handle = h.find("sheet-handle");
    assert_eq!(
        h.capture_mode(handle),
        Some(nativeview_tables::tables::PointerCaptureMode::OnPrimaryDown)
    );
    assert_eq!(
        h.cursor(handle),
        Some(nativeview_tables::interaction::CursorKind::Grab)
    );

    h.pointer_event(
        "sheet-handle",
        nativeview_abi::InteractionEvent::PointerDown,
        200.0,
        300.0,
        1,
        true,
    );
    h.pointer_event(
        "sheet-handle",
        nativeview_abi::InteractionEvent::PointerMove,
        200.0,
        560.0,
        1,
        true,
    );
    h.pointer_event(
        "sheet-handle",
        nativeview_abi::InteractionEvent::PointerUp,
        200.0,
        560.0,
        0,
        true,
    );
    assert!(h.maybe_find("sheet").is_none());
    assert_eq!(h.text_of("sheet-status"), "false|half");
}

#[component]
fn HoverTooltipAndRangeApp() -> impl View {
    let today = nativeview_i18n::CalendarDate::new(2026, 6, 15).expect("valid test date");
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Tooltip(
                    test_id: "hover-tip",
                    content: "Top-layer hint",
                    trigger: nativeview_ui::TooltipTrigger::Wrapper,
                    open_delay_ms: 40u32,
                    hover_grace_ms: 40u32,
                ) {
                    "Target"
                }
                DateRangePicker(
                    test_id: "hover-drp",
                    today: today,
                    default_open: true,
                )
            }
        }
    }
}

#[test]
fn tooltip_pointer_hover_and_date_range_hover_preview_work() {
    let mut h = UiHarness::new(|| HoverTooltipAndRangeApp::builder().build());
    assert!(h.maybe_find("hover-tip-bubble").is_none());

    let enter = nativeview_abi::InteractionEvent::PointerEnter;
    let leave = nativeview_abi::InteractionEvent::PointerLeave;
    h.pointer_event("hover-tip-trigger", enter, 10.0, 10.0, 0, false);
    assert!(h.maybe_find("hover-tip-bubble").is_none(), "open is delayed");
    h.pointer_event("hover-tip-trigger", leave, 50.0, 50.0, 0, false);
    h.advance_real_time(100);
    assert!(h.maybe_find("hover-tip-bubble").is_none(), "cancelled by leave");
    h.pointer_event("hover-tip-trigger", enter, 10.0, 10.0, 0, false);
    h.advance_real_time(100);
    let bubble = h.find("hover-tip-bubble");
    assert_eq!(h.raw_str(bubble, "id"), Some("hover-tip-bubble"));
    assert_eq!(
        h.overlay_row(bubble),
        Some((
            nativeview_tables::tables::OverlayLayer::Hint,
            "hover-tip-trigger".to_owned(),
            nativeview_tables::tables::OverlayFlags::OPEN
                | nativeview_tables::tables::OverlayFlags::FLIP
                | nativeview_tables::tables::OverlayFlags::SHIFT
                | nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE,
        ))
    );
    h.pointer_event("hover-tip-trigger", leave, 50.0, 50.0, 0, false);
    assert!(
        h.maybe_find("hover-tip-bubble").is_some(),
        "hover grace keeps it briefly"
    );
    h.advance_real_time(100);
    assert!(h.maybe_find("hover-tip-bubble").is_none());

    h.press("hover-drp-cell-2026-06-10");
    h.pointer_event(
        "hover-drp-cell-2026-06-14",
        nativeview_abi::InteractionEvent::PointerEnter,
        20.0,
        20.0,
        0,
        false,
    );
    assert_eq!(
        h.raw_str(h.find("hover-drp-cell-2026-06-12"), "data-in-range"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("hover-drp-cell-2026-06-14"), "data-range-end"),
        Some("true")
    );
}

#[component]
fn LoneTooltipApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Tooltip(
                test_id: "hover-tip",
                content: "Top-layer hint",
                trigger: nativeview_ui::TooltipTrigger::Wrapper,
                open_delay_ms: 40u32,
                hover_grace_ms: 40u32,
            ) {
                "Target"
            }
        }
    }
}

#[test]
fn pending_tooltip_escape_raises_the_close_request_and_visible_one_consumes_it() {
    let mut h = UiHarness::new(|| LoneTooltipApp::builder().build());
    let enter = nativeview_abi::InteractionEvent::PointerEnter;
    let leave = nativeview_abi::InteractionEvent::PointerLeave;
    h.pointer_event("hover-tip-trigger", enter, 10.0, 10.0, 0, false);
    h.keydown("hover-tip-trigger", "Escape", false);
    assert!(
        h.last_close_request,
        "a pending tooltip does not consume Escape"
    );
    h.advance_real_time(100);
    assert!(
        h.maybe_find("hover-tip-bubble").is_none(),
        "cancelled by Escape"
    );
    h.pointer_event("hover-tip-trigger", leave, 50.0, 50.0, 0, false);
    h.advance_real_time(100);
    h.pointer_event("hover-tip-trigger", enter, 10.0, 10.0, 0, false);
    h.advance_real_time(100);
    assert!(h.maybe_find("hover-tip-bubble").is_some());
    h.keydown("hover-tip-trigger", "Escape", false);
    assert!(!h.last_close_request, "a visible tooltip consumes Escape");
    assert!(h.maybe_find("hover-tip-bubble").is_none());
}
