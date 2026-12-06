//! End-to-end headless & SSR tests for generic Wave 3 UI primitives:
//! `Navbar`, `Toolbar`, `ToolbarGroup`, `Collapsible`, `HoverCard`, `AttributedText`,
//! interactive inline `TextSpan`, and redline `DiffSpan`.

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::UiHarness;
use nativeview_abi::InteractionEvent;
use nativeview_backend_web::WebBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::tables::{
    Display, FontStyle, Interaction, Layout, Overlay, OverlayLayer, TextDecoration, Typography,
    Visual,
};
use nativeview_ui::prelude::*;
use nativeview_ui::Orientation;
use nativeview_view::{view, AnyView, Text};

#[test]
fn navbar_and_toolbar_layout_landmarks_and_variants() {
    let mut h = UiHarness::new(|| {
        let elevated = Signal::new(false);
        let compact = Signal::new(false);
        let vertical = Signal::new(false);

        let brand = AnyView::new(Text("Brand").test_id("nav-brand"));
        let center = Text("Workspace").test_id("nav-center");
        let trailing = AnyView::new(view! {
            Button(test_id: "nav-action", on_press: move |()| elevated.update(|e| *e = !*e)) {
                Text("Toggle")
            }
        });
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col(gap: 12.0, padding: 8.0) {
                    Navbar(
                        test_id: "top-nav",
                        accessibility_label: "Primary Navigation",
                        elevated: elevated,
                        leading: brand,
                        trailing: trailing,
                    ) {
                        {center}
                    }
                    Toolbar(
                        test_id: "editor-toolbar",
                        accessibility_label: "Formatting",
                        orientation: move || if vertical.get() { Orientation::Vertical } else { Orientation::Horizontal },
                        variant: ToolbarVariant::Subtle,
                        compact: compact,
                    ) {
                        ToolbarGroup(test_id: "grp-style", accessibility_label: "Text style") {
                            Button(test_id: "tb-compact", on_press: move |()| compact.update(|c| *c = !*c)) {
                                Text("Compact")
                            }
                            Button(test_id: "tb-orient", on_press: move |()| vertical.update(|v| *v = !*v)) {
                                Text("Flip")
                            }
                        }
                    }
                }
            }
        }
    });

    let nav = h.find("top-nav");
    assert_eq!(h.raw_str(nav, "accessibilityRole"), Some("navigation"));
    assert_eq!(
        h.raw_str(nav, "accessibilityLabel"),
        Some("Primary Navigation")
    );
    let nav_rect = h.backend.layout_of(nav).expect("navbar laid out");
    assert!(nav_rect.width > 100.0);
    assert!(nav_rect.height >= 52.0);
    assert_eq!(h.text_of("nav-brand"), "Brand");
    assert_eq!(h.text_of("nav-center"), "Workspace");
    assert!(!h.has_box_shadow(nav));

    // Toggle elevated -> shadow appears
    h.press("nav-action");
    assert!(h.has_box_shadow(h.find("top-nav")));

    // Toolbar ARIA, roving_focus_group, orientation toggle
    let tb = h.find("editor-toolbar");
    assert_eq!(h.raw_str(tb, "accessibilityRole"), Some("group"));
    assert_eq!(h.raw_str(tb, "accessibilityLabel"), Some("Formatting"));
    assert_eq!(h.raw_str(tb, "ariaOrientation"), Some("horizontal"));
    assert!(
        h.surface
            .store()
            .try_row::<Interaction>(tb)
            .is_some_and(|i| i.roving_focus_group())
    );
    let grp = h.find("grp-style");
    assert_eq!(h.raw_str(grp, "accessibilityRole"), Some("group"));

    h.press("tb-orient");
    assert_eq!(
        h.raw_str(h.find("editor-toolbar"), "ariaOrientation"),
        Some("vertical")
    );

    // SSR output contains brand and center
    let html = WebBackend::new().render_html(h.surface.store());
    assert!(html.contains("Brand"));
    assert!(html.contains("Workspace"));
}

#[test]
fn collapsible_uncontrolled_controlled_keyboard_disabled_and_keep_mounted() {
    let changes = Rc::new(Cell::new(0u32));
    let changes_cb = Rc::clone(&changes);

    let mut h = UiHarness::new(move || {
        let disabled = Signal::new(false);
        let controlled_open = Signal::new(false);
        let trig_a = AnyView::new(Text("Details").test_id("col-hdr"));
        let trig_b = AnyView::new(Text("Mounted"));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col(gap: 8.0) {
                    Collapsible(
                        test_id: "col-uncontrolled",
                        trigger: trig_a,
                        disabled: disabled,
                        on_open_change: move |_| changes_cb.set(changes_cb.get() + 1),
                    ) {
                        {Text("Hidden body").test_id("col-body")}
                    }
                    Collapsible(
                        test_id: "col-mounted",
                        trigger: trig_b,
                        open: controlled_open,
                        keep_mounted: true,
                        on_open_change: move |next| controlled_open.set(next),
                    ) {
                        {Text("Always mounted").test_id("mounted-body")}
                    }
                    Button(test_id: "toggle-dis", on_press: move |()| disabled.update(|d| *d = !*d)) {
                        Text("Disable")
                    }
                }
            }
        }
    });

    let trig = h.find("col-uncontrolled-trigger");
    assert_eq!(h.raw_str(trig, "accessibilityRole"), Some("button"));
    assert_eq!(h.raw_str(trig, "ariaExpanded"), Some("false"));
    assert!(h.maybe_find("col-body").is_none());

    // Click opens and mounts content
    h.press("col-uncontrolled-trigger");
    assert_eq!(
        h.raw_str(h.find("col-uncontrolled-trigger"), "ariaExpanded"),
        Some("true")
    );
    assert_eq!(h.text_of("col-body"), "Hidden body");
    assert_eq!(changes.get(), 1);

    // Keyboard Enter closes
    h.keydown("col-uncontrolled-trigger", "Enter", false);
    assert_eq!(
        h.raw_str(h.find("col-uncontrolled-trigger"), "ariaExpanded"),
        Some("false")
    );
    assert!(h.maybe_find("col-body").is_none());

    // Keyboard Space re-opens
    h.keydown("col-uncontrolled-trigger", " ", false);
    assert!(h.maybe_find("col-body").is_some());

    // Disable blocks further toggling
    h.press("toggle-dis");
    let trig = h.find("col-uncontrolled-trigger");
    assert_eq!(h.raw_bool(trig, "disabled"), Some(true));
    assert_eq!(h.raw_str(trig, "tabIndex"), Some("-1"));
    let before_changes = changes.get();
    h.press("col-uncontrolled-trigger");
    assert_eq!(changes.get(), before_changes);
    assert!(h.maybe_find("col-body").is_some());

    // keep_mounted keeps content node in store with Display::None while closed
    let mounted_panel = h.find("col-mounted-content");
    assert!(h.maybe_find("mounted-body").is_some());
    assert_eq!(
        h.surface
            .store()
            .try_row::<Layout>(mounted_panel)
            .map(|l| l.display()),
        Some(Display::None)
    );
    h.press("col-mounted-trigger");
    assert_ne!(
        h.surface
            .store()
            .try_row::<Layout>(h.find("col-mounted-content"))
            .map(|l| l.display()),
        Some(Display::None)
    );
}

#[test]
fn hover_card_opens_on_hover_bridges_grace_and_handles_inner_actions_and_escape() {
    let clicks = Rc::new(Cell::new(0u32));
    let clicks_cb = Rc::clone(&clicks);
    let open_events = Rc::new(Cell::new(0u32));
    let open_events_cb = Rc::clone(&open_events);

    let mut h = UiHarness::new(move || {
        let on_inner_click = nativeview_reactive::Callback::new(move |()| {
            clicks_cb.set(clicks_cb.get() + 1);
        });
        let trig = AnyView::new(Text("Inspect node").test_id("hc-label"));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col(padding: 16.0) {
                    HoverCard(
                        test_id: "hc",
                        trigger: trig,
                        open_delay_ms: 0u32,
                        close_delay_ms: 80u32,
                        open_on_click: true,
                        anchor_rect: Rect::new(40.0, 40.0, 120.0, 24.0),
                        viewport: Viewport::new(800.0, 600.0),
                        on_open_change: move |_| open_events_cb.set(open_events_cb.get() + 1),
                    ) {
                        Col(gap: 6.0) {
                            {Text("Preview details").test_id("hc-body")}
                            Button(test_id: "hc-inner-btn", on_press: on_inner_click) {
                                Text("Open")
                            }
                        }
                    }
                }
            }
        }
    });

    assert!(h.maybe_find("hc-content").is_none());
    let trig = h.find("hc-trigger");
    assert_eq!(h.raw_str(trig, "ariaExpanded"), Some("false"));

    // Hover trigger -> opens immediately (open_delay_ms = 0)
    h.pointer_event("hc-trigger", InteractionEvent::PointerEnter, 50.0, 50.0, 0, false);
    let content = h.find("hc-content");
    assert_eq!(h.text_of("hc-body"), "Preview details");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Overlay>(content)
            .map(|o| o.layer()),
        Some(OverlayLayer::Popover)
    );
    assert!(h.raw_str(content, "data-placement").is_some());

    // Leave trigger, then enter card content before close_delay_ms -> stays open (hover grace)
    h.pointer_event("hc-trigger", InteractionEvent::PointerLeave, 50.0, 50.0, 0, false);
    h.pointer_event("hc-content", InteractionEvent::PointerEnter, 60.0, 80.0, 0, false);
    h.advance_real_time(100);
    assert!(
        h.maybe_find("hc-content").is_some(),
        "hover-grace bridge must keep card open while pointer is inside card"
    );

    // Interactive button inside HoverCard fires on_press
    h.press("hc-inner-btn");
    assert_eq!(clicks.get(), 1);

    // Escape closes HoverCard
    h.keydown("hc-trigger", "Escape", false);
    assert!(h.maybe_find("hc-content").is_none());

    // open_on_click toggles open
    h.press("hc-trigger");
    assert!(h.maybe_find("hc-content").is_some());
    assert!(open_events.get() >= 3);
}

#[test]
fn attributed_text_interactive_spans_and_diff_redlines() {
    let hovered = Rc::new(Cell::new(false));
    let hovered_cb = Rc::clone(&hovered);
    let pressed = Rc::new(Cell::new(0u32));
    let pressed_cb = Rc::clone(&pressed);

    let mut h = UiHarness::new(move || {
        let dark = Signal::new(false);
        let diff_mode = LocalSignal::new(DiffSpanKind::Inserted);

        view! {
            ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
                Col(gap: 8.0) {
                    AttributedText(test_id: "rich-para") {
                        TextSpan(test_id: "span-plain", text: "See ")
                        TextSpan(
                            test_id: "span-ref",
                            text: "Section 12",
                            bold: true,
                            indicator: SpanIndicator::Underline,
                            on_press: move |()| pressed_cb.set(pressed_cb.get() + 1),
                            on_hover: move |over| hovered_cb.set(over),
                        )
                        TextSpan(test_id: "span-code", text: " code ", monospace: true, italic: true, highlight: true)
                        DiffSpan(test_id: "span-ins", text: "added text", kind: diff_mode)
                        DiffSpan(test_id: "span-del", text: "removed text", kind: DiffSpanKind::Deleted)
                    }
                    Button(test_id: "switch-dark", on_press: move |()| dark.update(|d| *d = !*d)) {
                        Text("Dark")
                    }
                    Button(test_id: "flip-diff", on_press: move |()| diff_mode.set(DiffSpanKind::Unchanged)) {
                        Text("Unchanged")
                    }
                }
            }
        }
    });

    // AttributedText establishes a genuine engine inline formatting context (NvParagraphSpan root)
    let para = h.find("rich-para");
    assert!(
        h.surface.store().is_inline_context_root(para),
        "AttributedText must establish a native inline formatting context root"
    );

    // Interactive TextSpan carries link/underline/bold/cursor/focusable/StateRules
    let ref_span = h.find("span-ref");
    assert_eq!(h.raw_str(ref_span, "accessibilityRole"), Some("button"));
    assert_eq!(h.cursor(ref_span), Some(CursorKind::Pointer));
    assert!(h.has_state_rule(ref_span, InteractionState::HOVER));
    assert!(h.has_state_rule(ref_span, InteractionState::ACTIVE));
    {
        let store = h.surface.store();
        let ref_typo = store.try_row::<Typography>(ref_span).expect("ref typo");
        assert_eq!(ref_typo.font_weight(), 600);
        assert!(ref_typo.text_decoration().contains(TextDecoration::UNDERLINE));
        let ref_inter = store.try_row::<Interaction>(ref_span).expect("ref interaction");
        assert!(ref_inter.focusable());

        // Monospace + italic + highlight span
        let code_span = h.find("span-code");
        let code_typo = store.try_row::<Typography>(code_span).expect("code typo");
        assert_eq!(code_typo.font_style(), FontStyle::Italic);
        assert!(store.try_row::<Visual>(code_span).is_some_and(|v| v.background().a() > 0));
    }

    // DiffSpan Inserted vs Deleted decorations, colors, and data-diff attributes
    let ins_span = h.find("span-ins");
    let del_span = h.find("span-del");
    let ins_bg_light = {
        let store = h.surface.store();
        let ins_typo = store.try_row::<Typography>(ins_span).expect("ins typo");
        let del_typo = store.try_row::<Typography>(del_span).expect("del typo");
        assert!(ins_typo.text_decoration().contains(TextDecoration::UNDERLINE));
        assert!(del_typo.text_decoration().contains(TextDecoration::LINE_THROUGH));
        let bg = store.try_row::<Visual>(ins_span).expect("ins vis").background();
        assert!(bg.a() > 0);
        bg
    };
    assert_eq!(h.raw_str(ins_span, "data-diff"), Some("inserted"));
    assert_eq!(h.raw_str(del_span, "data-diff"), Some("deleted"));

    // Hover & press & keyboard activation on inline TextSpan
    h.pointer_event("span-ref", InteractionEvent::PointerEnter, 10.0, 10.0, 0, false);
    assert!(hovered.get());
    h.pointer_event("span-ref", InteractionEvent::PointerLeave, 0.0, 0.0, 0, false);
    assert!(!hovered.get());

    h.press("span-ref");
    assert_eq!(pressed.get(), 1);
    h.keydown("span-ref", "Enter", false);
    assert_eq!(pressed.get(), 2);

    // Theme switch to dark updates DiffSpan background token
    h.press("switch-dark");
    let ins_bg_dark = h
        .surface
        .store()
        .try_row::<Visual>(h.find("span-ins"))
        .expect("ins vis dark")
        .background();
    assert_ne!(ins_bg_light, ins_bg_dark);

    // Reactive DiffSpanKind transition to Unchanged updates data-diff
    h.press("flip-diff");
    assert_eq!(h.raw_str(h.find("span-ins"), "data-diff"), Some("unchanged"));

    // SSR output preserves all inline runs
    let html = WebBackend::new().render_html(h.surface.store());
    assert!(html.contains("Section 12"));
    assert!(html.contains("added text"));
    assert!(html.contains("removed text"));
}
