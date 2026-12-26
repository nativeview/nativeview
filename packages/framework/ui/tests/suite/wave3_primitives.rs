//! End-to-end headless & SSR tests for generic Wave 3 UI primitives:
//! `Navbar`, `Toolbar`, `ToolbarGroup`, `Collapsible`, `HoverCard`, `AttributedText`,
//! interactive inline `TextSpan`, and redline `DiffSpan`.

use crate::common;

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
fn collapsible_trigger_placement_orders_content_before_trigger_for_end() {
    let mut h = UiHarness::new(|| {
        let start_trig = AnyView::new(Text("Top trigger"));
        let end_trig = AnyView::new(Text("See all 10 features"));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col(gap: 8.0) {
                    Collapsible(
                        test_id: "col-start",
                        default_open: true,
                        trigger_placement: CollapsibleTriggerPlacement::Start,
                        trigger: start_trig,
                    ) {
                        {Text("Start body")}
                    }
                    Collapsible(
                        test_id: "col-end",
                        default_open: true,
                        trigger_placement: CollapsibleTriggerPlacement::End,
                        trigger: end_trig,
                    ) {
                        {Text("End body")}
                    }
                    Collapsible(
                        test_id: "col-end-mounted",
                        default_open: false,
                        keep_mounted: true,
                        trigger_placement: CollapsibleTriggerPlacement::End,
                        trigger: AnyView::new(Text("Mounted end")),
                    ) {
                        {Text("Mounted end body")}
                    }
                }
            }
        }
    });

    let start_root = h.find("col-start");
    assert_eq!(
        h.surface.store().children(start_root),
        &[h.find("col-start-trigger"), h.find("col-start-content")]
    );

    let end_root = h.find("col-end");
    assert_eq!(
        h.surface.store().children(end_root),
        &[h.find("col-end-content"), h.find("col-end-trigger")]
    );
    assert_eq!(
        h.raw_str(h.find("col-end-trigger"), "ariaExpanded"),
        Some("true")
    );
    h.press("col-end-trigger");
    assert_eq!(
        h.raw_str(h.find("col-end-trigger"), "ariaExpanded"),
        Some("false")
    );
    assert!(h.maybe_find("col-end-content").is_none());

    // End placement with keep_mounted preserves content-before-trigger ordering while hidden.
    let end_mounted_root = h.find("col-end-mounted");
    assert_eq!(
        h.surface.store().children(end_mounted_root),
        &[
            h.find("col-end-mounted-content"),
            h.find("col-end-mounted-trigger")
        ]
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Layout>(h.find("col-end-mounted-content"))
            .map(|l| l.display()),
        Some(Display::None)
    );
    h.press("col-end-mounted-trigger");
    assert_ne!(
        h.surface
            .store()
            .try_row::<Layout>(h.find("col-end-mounted-content"))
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
        Some(OverlayLayer::Hint)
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

#[test]
fn text_span_hover_underline_has_zero_layout_jitter_and_web_css_parity() {
    let mut h = UiHarness::new(|| {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col(padding: 12.0) {
                    AttributedText(test_id: "hover-para") {
                        TextSpan(test_id: "s-prefix", text: "Read ")
                        TextSpan(
                            test_id: "s-subtle",
                            text: "Clause A",
                            on_press: move |()| {},
                        )
                        TextSpan(
                            test_id: "s-strike",
                            text: "Clause B",
                            strikethrough: true,
                            on_press: move |()| {},
                        )
                        TextSpan(
                            test_id: "s-none",
                            text: "Clause C",
                            indicator: SpanIndicator::None,
                            on_press: move |()| {},
                        )
                    }
                }
            }
        }
    });

    let para = h.find("hover-para");
    let subtle = h.find("s-subtle");
    let strike = h.find("s-strike");
    let none = h.find("s-none");

    // Helper: inspect the `:hover` TextDecoration patched on a node's StyleRules.
    let hover_dec_of = |store: &nativeview_store::NodeStore, id: nativeview_abi::NodeId| {
        let rid = store.try_row::<nativeview_tables::tables::Responsive>(id)?.style_rules();
        let rules = store.resource::<nativeview_tables::rules::StyleRules>(rid)?;
        let mut found = None;
        nativeview_tables::interaction::visit_state_style_rules_in_cascade(
            rules,
            InteractionState::HOVER,
            |pv| {
                if let Some(td) = pv.get_prop(Typography::TEXT_DECORATION) {
                    found = Some(td);
                }
            },
        );
        found
    };

    {
        let store = h.surface.store();
        assert_eq!(hover_dec_of(store, subtle), Some(TextDecoration::UNDERLINE));
        assert_eq!(
            hover_dec_of(store, strike),
            Some(TextDecoration::UNDERLINE.union(TextDecoration::LINE_THROUGH))
        );
        assert_eq!(hover_dec_of(store, none), None);
    }

    // Live hover at the inline span's visual rect updates `NvTextRun::text_decoration` to
    // `UNDERLINE` with ZERO layout jitter (`layout_hash` identical, `paint_hash` changed).
    let run_dec = |scene: &nativeview_layout::LaidOutScene<_>, store: &nativeview_store::NodeStore| {
        let pv = scene
            .paragraphs()
            .expect("paragraphs")
            .paragraph_view(store, para)
            .expect("paragraph view");
        nativeview_layout::paragraph_runs(&pv)
            .iter()
            .find(|r| r.node_id == subtle)
            .expect("subtle run")
            .text_decoration
    };

    let para_rect_before = h.backend.layout_of(para).expect("para laid out");
    let layout_hash_before = h
        .backend
        .scene()
        .paragraphs()
        .expect("paragraphs")
        .layout_hash(para);
    let paint_hash_before = h
        .backend
        .scene()
        .paragraphs()
        .expect("paragraphs")
        .paint_hash(para);
    assert_eq!(
        run_dec(h.backend.scene(), h.surface.store()),
        0,
        "base Subtle TextSpan must not be underlined before hover"
    );

    let subtle_rect = h
        .backend
        .scene()
        .visual_rect_of(h.surface.store(), subtle)
        .expect("inline TextSpan must resolve a live visual_rect_of");
    assert!(subtle_rect.width > 10.0 && subtle_rect.height > 10.0);

    let mut raw = nativeview_abi::EventBatchBuf::with_capacity(1, 0);
    let mut out = nativeview_abi::EventBatchBuf::with_capacity(8, 32);
    raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: nativeview_abi::SurfaceId::ROOT, timestamp: nativeview_abi::TimestampUs(7), event: InteractionEvent::PointerMove, x: subtle_rect.x + 4.0, y: subtle_rect.y + 4.0, pointer_id: 1, buttons: 0, pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE, flags: nativeview_abi::EventFlags::EMPTY });
    let ev = raw.as_validated().get(0).expect("raw pointer sample");
    let store = h.surface.store();
    let _ = h
        .backend
        .scene_mut()
        .resolve_pointer(store, &ev, &mut out)
        .expect("resolve_pointer");

    assert_eq!(
        h.backend.scene().interaction_tracker().hovered(),
        Some(subtle),
        "pointer inside inline TextSpan bounds must hover that span"
    );
    assert_eq!(
        run_dec(h.backend.scene(), store),
        TextDecoration::UNDERLINE.bits(),
        "hovering interactive TextSpan must apply UNDERLINE to NvTextRun::text_decoration"
    );
    let para_rect_after = h.backend.layout_of(para).expect("para laid out after hover");
    assert_eq!(para_rect_before, para_rect_after, "hover underline must never shift layout");
    let layout_hash_after = h
        .backend
        .scene()
        .paragraphs()
        .expect("paragraphs")
        .layout_hash(para);
    let paint_hash_after = h
        .backend
        .scene()
        .paragraphs()
        .expect("paragraphs")
        .paint_hash(para);
    assert_eq!(layout_hash_before, layout_hash_after, "paragraph layout_hash must stay identical");
    assert_ne!(paint_hash_before, paint_hash_after, "paragraph paint_hash must update on hover underline");

    // Web SSR emits `:hover` `text-decoration-line:underline;` in its stylesheet.
    let web = WebBackend::new();
    let ssr = web.render_ssr(store);
    assert!(
        ssr.style_css.contains(":hover") && ssr.style_css.contains("text-decoration-line:underline;"),
        "Web SSR CSS must emit hover underline for interactive TextSpan: {}",
        ssr.style_css
    );
}

#[test]
fn hover_card_and_popover_auto_anchor_live_rects_including_inline_text_spans() {
    let h = UiHarness::new(|| {
        let hc_open = Signal::new(true);
        let pop_open = Signal::new(true);
        let inline_hc_open = Signal::new(true);
        let trig_a = AnyView::new(Text("Block trigger").test_id("auto-hc-trig-label"));
        let trig_b = AnyView::new(Text("Inline host").test_id("inline-hc-trig-label"));

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col(padding: 24.0, gap: 16.0) {
                    // 1. HoverCard with ZERO manual anchor_rect/viewport -> auto-anchors to its trigger.
                    HoverCard(
                        test_id: "auto-hc",
                        trigger: trig_a,
                        open: hc_open,
                        placement: Placement::BottomStart,
                    ) {
                        {Text("Auto-anchored card").test_id("auto-hc-body")}
                    }

                    // 2. Popover with ZERO manual anchor_rect/viewport -> auto-anchors to its trigger.
                    Popover(
                        test_id: "auto-pop",
                        open: pop_open,
                        trigger_label: "Open menu",
                        placement: Placement::Bottom,
                    ) {
                        {Text("Auto-anchored popover").test_id("auto-pop-body")}
                    }

                    // 3. Inline TextSpan with `anchor_id` targeted by an external HoverCard!
                    AttributedText(test_id: "anchor-para") {
                        TextSpan(test_id: "anchor-prefix", text: "Compare with ")
                        TextSpan(
                            test_id: "anchor-inline-span",
                            anchor_id: "inline-cite-anchor",
                            text: "Reference 42",
                            on_press: move |()| {},
                        )
                    }
                    HoverCard(
                        test_id: "inline-hc",
                        trigger: trig_b,
                        open: inline_hc_open,
                        anchor_id: "inline-cite-anchor",
                        placement: Placement::BottomStart,
                    ) {
                        {Text("Anchored to inline span").test_id("inline-hc-body")}
                    }
                }
            }
        }
    });

    let store = h.surface.store();

    // 1. Block HoverCard resolved automatically via Overlay::anchor_id -> trigger NodeId.
    let hc_trig = h.find("auto-hc-trigger");
    let hc_content = h.find("auto-hc-content");
    let hc_trig_rect = h.backend.layout_of(hc_trig).expect("hc trigger rect");
    let hc_ro = h
        .backend
        .scene()
        .resolved_overlay(hc_content)
        .expect("auto-anchored HoverCard must resolve in LaidOutScene");
    assert_eq!(hc_ro.anchor, hc_trig);
    assert!(
        hc_ro.origin_y >= hc_trig_rect.y + hc_trig_rect.height - 1.0,
        "BottomStart HoverCard must sit below trigger: overlay={hc_ro:?}, trig={hc_trig_rect:?}"
    );

    // 2. Block Popover resolved automatically via Overlay::anchor_id -> trigger NodeId.
    let pop_trig = h.find("auto-pop-trigger");
    let pop_content = h.find("auto-pop-content");
    let pop_ro = h
        .backend
        .scene()
        .resolved_overlay(pop_content)
        .expect("auto-anchored Popover must resolve in LaidOutScene");
    assert_eq!(pop_ro.anchor, pop_trig);

    // 3. Inline TextSpan anchor resolved to exact run bounds (shifted right past "Compare with ").
    let para = h.find("anchor-para");
    let para_rect = h.backend.layout_of(para).expect("para rect");
    let span = h.find("anchor-inline-span");
    let span_rect = h
        .backend
        .scene()
        .visual_rect_of(store, span)
        .expect("inline TextSpan must have live visual_rect_of");
    assert!(
        span_rect.x > para_rect.x + 20.0,
        "second inline run must start past prefix text: span={span_rect:?}, para={para_rect:?}"
    );

    let inline_content = h.find("inline-hc-content");
    let inline_ro = h
        .backend
        .scene()
        .resolved_overlay(inline_content)
        .expect("HoverCard anchored to inline TextSpan must resolve in LaidOutScene");
    assert_eq!(inline_ro.anchor, span);
    assert!(
        (inline_ro.origin_x - span_rect.x).abs() < 2.0,
        "BottomStart HoverCard should align with inline span X: overlay={inline_ro:?}, span={span_rect:?}"
    );
    assert!(
        inline_ro.origin_y >= span_rect.y + span_rect.height - 1.0,
        "BottomStart HoverCard should sit below inline span: overlay={inline_ro:?}, span={span_rect:?}"
    );

    // Web SSR binds CSS Anchor Positioning (`anchor-name` / `position-anchor`) on the inline span.
    let web = WebBackend::new();
    let ssr = web.render_ssr(store);
    assert!(
        ssr.html.contains("id=\"inline-cite-anchor\"")
            && ssr.style_css.contains("anchor-name:")
            && ssr.style_css.contains("position-anchor:"),
        "Web SSR must bind CSS anchor-name & position-anchor for inline TextSpan: css={}",
        ssr.style_css
    );
}
