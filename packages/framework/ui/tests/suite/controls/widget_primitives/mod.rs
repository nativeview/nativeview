//! Integration tests for Slice 1C (`nativeview-ui` widget primitives, `with: ModifierList`
//! passthrough, `PressAction`/`ToggleAction` wiring, inert `EVENT_CLICK` guarding, `nv.toggle`
//! attachment, and `AdaptiveColor` support in `TypedSurfaceStyle`/`TypedTextStyle`).

mod alloc;
mod lifecycle;

#[allow(dead_code)]
use crate::common;

use std::cell::RefCell;

use common::UiHarness;
use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent};
use nativeview_date_text::DateText as DateTextTable;
use nativeview_gauge::Gauge as GaugeTable;
use nativeview_linking::Link;
use nativeview_progress::Progress as ProgressTable;
use nativeview_reactive::Signal;
use nativeview_store::{Length, NodeId, Rgba, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Interaction, Layout, Position, TextAlign, Typography, Visual,
};
use nativeview_toggle::Toggle as ToggleTable;
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    AdaptiveColor, AdaptivePaint, AdaptiveStyleExt, AdaptiveSurfaceStyleExt, Badge, Button, Card,
    Col, DateText, DateTextMode, Gauge, GaugeStyle, IconButton, PressAction, Progress, Row,
    SemanticTone, Separator, Spacer, Stack, SurfaceStyleExt, Switch, SystemColor, Theme,
    ThemeProvider, ToggleAction, TypedSurfaceStyle, TypedTextStyle, ZStack,
};
use nativeview_view::{table_fn, view, AnyView, Modifier, ModifierList, Node, Text, View};

fn link_mod(href: &'static str) -> impl Modifier + 'static {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.edit::<Link>(node).href(href);
    })
}

fn link_list(href: &'static str) -> ModifierList {
    ModifierList::new().with(link_mod(href))
}

fn z_index_list(z: i32) -> ModifierList {
    ModifierList::new().with(table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.edit::<Visual>(node).z_index(Some(z));
    }))
}

fn has_click_listener(h: &UiHarness, id: NodeId) -> bool {
    h.surface
        .store()
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(InteractionEvent::Press))
}

fn has_keydown_listener(h: &UiHarness, id: NodeId) -> bool {
    h.surface
        .store()
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(InteractionEvent::KeyDown))
}

#[test]
fn zstack_spacer_and_layout_with_modifier_passthrough_work_without_wrapper_views() {
    fn app() -> impl View {
        let z_base = Node::new().test_id("z-base");
        let z_overlay = Node::new().test_id("z-overlay").style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(4.0)
                .inset_right_px(4.0),
        );

        view! {
            ThemeProvider(theme: Theme::default()) {
                Card(test_id: "card", with: link_list("nv://card")) {
                    Col(test_id: "col", with: link_list("nv://col")) {
                        Row(test_id: "row", with: link_list("nv://row")) {
                            Text("Left")
                            Spacer(
                                test_id: "spacer",
                                min_len_px: 12.0,
                                with: link_list("nv://spacer"),
                            )
                            Text("Right")
                        }
                        Stack(test_id: "stack", with: link_list("nv://stack")) {
                            Separator(test_id: "sep", with: link_list("nv://sep"))
                        }
                        ZStack(test_id: "zstack", with: link_list("nv://zstack")) {
                            {z_base}
                            {z_overlay}
                        }
                        Badge(
                            label: "Live",
                            test_id: "badge",
                            with: link_list("nv://badge"),
                        )
                    }
                }
            }
        }
    }

    let h = UiHarness::new(app);
    let store = h.surface.store();

    for (tid, expected_href) in [
        ("card", "nv://card"),
        ("col", "nv://col"),
        ("row", "nv://row"),
        ("spacer", "nv://spacer"),
        ("stack", "nv://stack"),
        ("sep", "nv://sep"),
        ("zstack", "nv://zstack"),
        ("badge", "nv://badge"),
    ] {
        let id = h.find(tid);
        let link = store
            .try_row::<Link>(id)
            .unwrap_or_else(|| panic!("missing Link table on {tid}"));
        assert_eq!(link.href(), expected_href, "with passthrough on {tid}");
    }

    let zstack_id = h.find("zstack");
    assert_eq!(
        store
            .try_row::<Layout>(zstack_id)
            .expect("ZStack Layout")
            .position(),
        Position::Relative
    );
    assert_eq!(
        h.children_of(zstack_id),
        vec![h.find("z-base"), h.find("z-overlay")],
        "ZStack must host children directly with zero wrapper views"
    );

    let spacer_id = h.find("spacer");
    assert_eq!(
        h.children_of(spacer_id).len(),
        0,
        "Spacer must be an empty view"
    );
    let spacer_layout = store.try_row::<Layout>(spacer_id).expect("Spacer Layout");
    assert_eq!(spacer_layout.flex_grow(), 1.0);
    assert_eq!(
        spacer_layout.flex_shrink(),
        0.0,
        "Spacer with min_len_px must not shrink"
    );
    assert_eq!(spacer_layout.flex_basis(), Length::points(12.0));
}

#[test]
fn gauge_progress_and_date_text_attach_tables_and_compose_with_modifiers() {
    fn app() -> impl View {
        let tint = ColorRgba::rgb(52, 199, 89);
        view! {
            ThemeProvider(theme: Theme::default()) {
                Gauge(
                    test_id: "gauge",
                    value: 72.0,
                    min: 0.0,
                    max: 100.0,
                    style: GaugeStyle::LinearCapacity,
                    label: "Battery",
                    value_text: "72%",
                    tint: tint,
                    with: link_list("nv://gauge"),
                )
                Progress(
                    test_id: "progress-det",
                    value: 40.0,
                    total: 100.0,
                    tint: tint,
                    with: link_list("nv://progress"),
                )
                Progress(
                    test_id: "progress-timer",
                    indeterminate: false,
                    timer_start_s: 1_700_000_000,
                    timer_end_s: 1_700_000_600,
                )
                DateText(
                    test_id: "date-text",
                    start_epoch_s: 1_700_000_000,
                    target_epoch_s: 1_700_000_125,
                    mode: DateTextMode::BoundedCountdown,
                    fallback: "0:00",
                    with: link_list("nv://date"),
                )
            }
        }
    }

    let h = UiHarness::new(app);
    let store = h.surface.store();
    let expected_tint = Some(Rgba::rgb(52, 199, 89));

    let gauge_id = h.find("gauge");
    let g = store
        .try_row::<GaugeTable>(gauge_id)
        .expect("nv.gauge attached");
    assert_eq!(g.value(), 72.0);
    assert_eq!(g.min(), 0.0);
    assert_eq!(g.max(), 100.0);
    assert_eq!(g.style(), GaugeStyle::LinearCapacity);
    assert_eq!(g.label(), "Battery");
    assert_eq!(g.value_text(), "72%");
    assert_eq!(g.tint(), expected_tint);
    assert_eq!(
        store
            .try_row::<Accessibility>(gauge_id)
            .and_then(|a| a.role()),
        Some(AriaRole::Meter),
        "Gauge must expose a canonical accessibility_role"
    );
    assert_eq!(
        store.try_row::<Link>(gauge_id).expect("chained Link").href(),
        "nv://gauge"
    );

    let prog_id = h.find("progress-det");
    let p = store
        .try_row::<ProgressTable>(prog_id)
        .expect("nv.progress attached");
    assert_eq!(p.value(), 40.0);
    assert_eq!(p.total(), 100.0);
    assert!(!p.indeterminate());
    assert_eq!(p.tint(), expected_tint);
    assert_eq!(
        store.try_row::<Link>(prog_id).expect("chained Link").href(),
        "nv://progress"
    );

    let timer_id = h.find("progress-timer");
    let pt = store
        .try_row::<ProgressTable>(timer_id)
        .expect("timer nv.progress");
    assert_eq!(pt.timer_start_s(), 1_700_000_000);
    assert_eq!(pt.timer_end_s(), 1_700_000_600);

    let date_id = h.find("date-text");
    let dt = store
        .try_row::<DateTextTable>(date_id)
        .expect("nv.date_text attached");
    assert_eq!(dt.start_epoch_s(), 1_700_000_000);
    assert_eq!(dt.target_epoch_s(), 1_700_000_125);
    assert_eq!(dt.mode(), DateTextMode::BoundedCountdown);
    assert_eq!(dt.fallback(), "0:00");
    assert!(
        store.try_row::<Typography>(date_id).is_some(),
        "DateText carries themed Typography"
    );
    assert_eq!(
        store.try_row::<Link>(date_id).expect("chained Link").href(),
        "nv://date"
    );
}

#[test]
fn button_guards_inert_event_click_and_composes_press_action_with_modifiers() {
    thread_local! {
        static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }
    LOG.with(|l| l.borrow_mut().clear());

    fn app() -> impl View {
        let action_both = PressAction::new(|| link_mod("nv://action-both"), |()| {
            LOG.with(|l| l.borrow_mut().push("action-both"));
        });
        let action_table_only = PressAction::from_modifier(|| link_mod("nv://table-only"));
        let icon_action = PressAction::new(|| link_mod("nv://icon-action"), |()| {
            LOG.with(|l| l.borrow_mut().push("icon-action"));
        });

        view! {
            ThemeProvider(theme: Theme::default()) {
                Button(test_id: "btn-inert") {
                    Text("Inert")
                }
                Button(
                    test_id: "btn-table-only",
                    action: action_table_only,
                    with: || z_index_list(7),
                ) {
                    Text("Declarative")
                }
                Button(
                    test_id: "btn-both",
                    on_press: move |()| LOG.with(|l| l.borrow_mut().push("on-press")),
                    action: action_both,
                    with: || z_index_list(9),
                ) {
                    Text("Run")
                }
                Button(
                    test_id: "btn-disabled",
                    disabled: true,
                    action: PressAction::new(|| link_mod("nv://disabled"), |()| {
                        LOG.with(|l| l.borrow_mut().push("disabled"));
                    }),
                ) {
                    Text("Disabled")
                }
                IconButton(
                    test_id: "icon-btn",
                    accessibility_label: "Refresh",
                    icon: "R",
                    action: icon_action,
                    with: z_index_list(5),
                )
            }
        }
    }

    let mut h = UiHarness::new(app);

    // Inert & table-only buttons MUST have EVENT_CLICK == false (no empty closure attached).
    let inert_id = h.find("btn-inert");
    assert!(
        !has_click_listener(&h, inert_id),
        "inert Button must have EVENT_CLICK == false"
    );
    assert!(
        !has_keydown_listener(&h, inert_id),
        "inert Button must not attach onkeydown"
    );

    let table_only_id = h.find("btn-table-only");
    assert!(
        !has_click_listener(&h, table_only_id),
        "table-only PressAction Button must have EVENT_CLICK == false"
    );
    assert!(!has_keydown_listener(&h, table_only_id));
    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(table_only_id)
            .expect("action table")
            .href(),
        "nv://table-only"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(table_only_id)
            .expect("caller modifier")
            .z_index(),
        Some(7)
    );

    // Dual-mode Button composes action.modifier + with and invokes both on_press & action.
    let both_id = h.find("btn-both");
    assert!(
        has_click_listener(&h, both_id),
        "interactive Button must have EVENT_CLICK == true"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(both_id)
            .expect("action table")
            .href(),
        "nv://action-both"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(both_id)
            .expect("caller modifier")
            .z_index(),
        Some(9)
    );

    // Disabled interactive Button MUST NOT register EVENT_CLICK or KeyDown.
    let disabled_id = h.find("btn-disabled");
    assert!(
        !has_click_listener(&h, disabled_id),
        "disabled Button must not register InteractionEvent::Press"
    );
    assert!(
        !has_keydown_listener(&h, disabled_id),
        "disabled Button must not register InteractionEvent::KeyDown"
    );

    h.press("btn-both");
    h.keydown("btn-both", "Enter", false);
    h.keydown("btn-both", " ", false);
    let mut disabled_batch = EventBatchBuf::new();
    h.push_press(&mut disabled_batch, "btn-disabled");
    assert!(
        !h.dispatch_events(disabled_batch.as_validated()),
        "press on disabled Button must not dispatch to any listener"
    );
    h.press("icon-btn");

    let recorded = LOG.with(|l| l.borrow().clone());
    assert_eq!(
        recorded,
        vec![
            "on-press",
            "action-both",
            "on-press",
            "action-both",
            "on-press",
            "action-both",
            "icon-action",
        ]
    );

    let icon_id = h.find("icon-btn");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(icon_id)
            .expect("IconButton action table")
            .href(),
        "nv://icon-action"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(icon_id)
            .expect("IconButton modifier")
            .z_index(),
        Some(5)
    );
}

#[test]
fn switch_attaches_toggle_table_preserves_fallback_and_composes_toggle_action() {
    thread_local! {
        static TOGGLES: RefCell<Vec<(&'static str, bool)>> = const { RefCell::new(Vec::new()) };
    }
    TOGGLES.with(|t| t.borrow_mut().clear());

    fn app() -> impl View {
        let checked = Signal::new(false);
        let toggle_tint = ColorRgba::rgb(52, 199, 89);

        let dual_action = ToggleAction::new(|| link_mod("nv://toggle-dual"), move |next: bool| {
            TOGGLES.with(|t| t.borrow_mut().push(("action", next)));
        });
        let table_only_action = ToggleAction::from_modifier(|| link_mod("nv://toggle-only"));

        let sw_dual = Switch::builder()
            .test_id("sw-dual")
            .checked(checked)
            .label("Airplane Mode")
            .tint(toggle_tint)
            .on_change(move |next: bool| {
                TOGGLES.with(|t| t.borrow_mut().push(("on_change", next)));
                checked.set(next);
            })
            .action(dual_action)
            .with(|| z_index_list(11))
            .build();

        #[cfg(feature = "overlays")]
        let dual_switch = Tooltip::builder()
            .content("Toggle airplane mode")
            .open(true)
            .test_id("sw-tip")
            .children(AnyView::new(sw_dual))
            .build();
        #[cfg(not(feature = "overlays"))]
        let dual_switch = sw_dual;

        let sw_inert = Switch::builder()
            .test_id("sw-inert")
            .checked(true)
            .label("Read only")
            .build();
        let sw_table_only = Switch::builder()
            .test_id("sw-table-only")
            .checked(true)
            .disabled(true)
            .label("Widget toggle")
            .on_change(move |next: bool| {
                TOGGLES.with(|t| t.borrow_mut().push(("disabled-switch", next)));
            })
            .action(table_only_action)
            .with(|| z_index_list(4))
            .build();

        ThemeProvider::builder()
            .theme(Theme::default())
            .children(AnyView::new((dual_switch, sw_inert, sw_table_only)))
            .build()
    }

    let mut h = UiHarness::new(app);

    // Inert & table-only switches keep EVENT_CLICK == false while still attaching nv.toggle.
    let inert_id = h.find("sw-inert");
    assert!(
        !has_click_listener(&h, inert_id),
        "inert Switch must have EVENT_CLICK == false"
    );
    let inert_row = h
        .surface
        .store()
        .try_row::<ToggleTable>(inert_id)
        .expect("nv.toggle on inert");
    assert!(inert_row.checked());
    assert!(!inert_row.disabled());
    assert_eq!(inert_row.label(), "Read only");

    let table_only_id = h.find("sw-table-only");
    assert!(
        !has_click_listener(&h, table_only_id),
        "disabled Switch must have EVENT_CLICK == false even with on_change"
    );
    assert!(
        !has_keydown_listener(&h, table_only_id),
        "disabled Switch must not register InteractionEvent::KeyDown"
    );
    let to_row = h
        .surface
        .store()
        .try_row::<ToggleTable>(table_only_id)
        .expect("nv.toggle");
    assert!(to_row.checked());
    assert!(to_row.disabled());
    assert_eq!(to_row.label(), "Widget toggle");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(table_only_id)
            .expect("ToggleAction table")
            .href(),
        "nv://toggle-only"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(table_only_id)
            .expect("caller modifier")
            .z_index(),
        Some(4)
    );

    // Interactive switch: nv.toggle + action.modifier + with + fallback children + tooltip aria-describedby.
    let sw_id = h.find("sw-dual");
    assert!(has_click_listener(&h, sw_id));
    assert!(has_keydown_listener(&h, sw_id));
    let sw_children = h.children_of(sw_id);
    assert!(
        sw_children.len() >= 2,
        "Switch must preserve track/thumb + label fallback children"
    );
    let track_id = sw_children[0];
    assert_ne!(
        h.surface
            .store()
            .try_row::<Visual>(track_id)
            .expect("track Visual")
            .background(),
        Rgba::rgb(52, 199, 89),
        "unchecked Switch track must use theme off background, not tint"
    );
    #[cfg(feature = "overlays")]
    assert_eq!(h.raw_str(sw_id, "ariaDescribedBy"), Some("sw-tip-bubble"));

    let sw_row = h
        .surface
        .store()
        .try_row::<ToggleTable>(sw_id)
        .expect("nv.toggle on sw-dual");
    assert!(!sw_row.checked());
    assert_eq!(sw_row.label(), "Airplane Mode");
    assert_eq!(sw_row.tint(), Some(Rgba::rgb(52, 199, 89)));
    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(sw_id)
            .expect("action table")
            .href(),
        "nv://toggle-dual"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(sw_id)
            .expect("caller modifier")
            .z_index(),
        Some(11)
    );

    // Press toggles false -> true and invokes both on_change and action.invoke; checked fallback track uses tint.
    h.press("sw-dual");
    assert!(
        h.surface
            .store()
            .try_row::<ToggleTable>(sw_id)
            .expect("updated nv.toggle")
            .checked(),
        "nv.toggle checked updates reactively"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(track_id)
            .expect("checked track Visual")
            .background(),
        Rgba::rgb(52, 199, 89),
        "checked Switch fallback track must apply tint background"
    );

    // Space key toggles true -> false.
    h.keydown("sw-dual", " ", false);
    assert!(
        !h.surface
            .store()
            .try_row::<ToggleTable>(sw_id)
            .expect("updated nv.toggle")
            .checked(),
        "Space toggles back to false"
    );

    let toggles = TOGGLES.with(|t| t.borrow().clone());
    assert_eq!(
        toggles,
        vec![
            ("on_change", true),
            ("action", true),
            ("on_change", false),
            ("action", false),
        ]
    );
}

#[test]
fn typed_surface_and_text_style_support_adaptive_colors_with_zero_overhead_for_fixed() {
    let light_bg = ColorRgba::rgb(255, 255, 255);
    let dark_bg = ColorRgba::rgb(24, 24, 27);
    let light_fg = ColorRgba::rgb(15, 23, 42);
    let dark_fg = ColorRgba::rgb(248, 250, 252);

    // Fixed ColorRgba call sites allocate zero AdaptivePaintSpec.
    let fixed_surface = TypedStyle::new().surface(TypedSurfaceStyle {
        background: light_bg,
        border_width: 1.0,
        border_color: dark_bg,
        border_radius: 8.0,
        opacity: 1.0,
        box_shadow: None,
    });
    assert!(fixed_surface.adaptive_paint().is_none());

    let fixed_text = TypedStyle::new().text_style(TypedTextStyle {
        color: light_fg,
        font_size: 14.0,
        font_weight: 500,
        text_align: TextAlign::Left,
        opacity: 1.0,
    });
    assert!(fixed_text.adaptive_paint().is_none());

    // SystemColor directly in TypedSurfaceStyle & TypedTextStyle.
    let sys_surface = TypedStyle::new().adaptive_surface(TypedSurfaceStyle {
        background: SystemColor::SurfaceElevated,
        border_width: 1.0,
        border_color: SystemColor::BorderSubtle,
        border_radius: 12.0,
        opacity: 1.0,
        box_shadow: None,
    });
    let sys_ap = sys_surface
        .adaptive_paint()
        .expect("system surface adaptive paint");
    assert_eq!(sys_ap.bg_system, SystemColor::SurfaceElevated);
    assert_eq!(sys_ap.border_system, SystemColor::BorderSubtle);

    // Fluent mixed builder: Dynamic pair background + fixed transparent border.
    let mixed = TypedStyle::new()
        .adaptive_surface(
            TypedSurfaceStyle::adaptive()
                .background(AdaptiveColor::pair_with_tone(
                    light_bg,
                    dark_bg,
                    SemanticTone::Accent,
                ))
                .border(1.0, ColorRgba::TRANSPARENT)
                .border_radius(10.0),
        )
        .adaptive_text_style(
            TypedTextStyle::adaptive(AdaptiveColor::pair(light_fg, dark_fg), 15.0).font_weight(600),
        );
    let mixed_ap = mixed.adaptive_paint().expect("mixed adaptive paint");
    assert_eq!(mixed_ap.bg_system, SystemColor::None);
    assert_eq!(mixed_ap.bg_tone, SemanticTone::Accent);
    assert_eq!(mixed_ap.dark_bg, Some(dark_bg.into()));
    assert_eq!(mixed_ap.dark_border, None);
    assert_eq!(mixed_ap.dark_fg, Some(dark_fg.into()));

    // Verify end-to-end rendering into NodeStore writes AdaptivePaint row.
    fn adaptive_app() -> impl View {
        let style = TypedStyle::new()
            .adaptive_surface(
                TypedSurfaceStyle::adaptive()
                    .background(SystemColor::SurfaceBase)
                    .border(1.0, SystemColor::BorderSubtle)
                    .border_radius(8.0),
            )
            .adaptive_text_style(TypedTextStyle::adaptive(SystemColor::LabelPrimary, 14.0));
        ThemeProvider::builder()
            .theme(Theme::default())
            .children(AnyView::new(
                Text("Hello").test_id("adaptive-node").style(style),
            ))
            .build()
    }

    let h = UiHarness::new(adaptive_app);
    let node = h.find("adaptive-node");
    let ap = h
        .surface
        .store()
        .try_row::<AdaptivePaint>(node)
        .expect("AdaptivePaint written to NodeStore");
    assert_eq!(ap.bg_system(), SystemColor::SurfaceBase);
    assert_eq!(ap.border_system(), SystemColor::BorderSubtle);
    assert_eq!(ap.fg_system(), SystemColor::LabelPrimary);
}
