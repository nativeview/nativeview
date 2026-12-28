//! Interactive `view!` UI exercising ARIA semantics (`AriaRole`, `AriaLive`, `AriaTriState`),
//! `TableSemantics` (`AriaSortDirection`), `SetSemantics`, and live `AccessKitTreeBridge` auditing.

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
use nativeview_abi::InteractionEvent;
use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify};
use nativeview_accessibility::{AriaSortDirection, SetSemantics, TableSemantics};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
#[cfg(target_arch = "wasm32")]
use nativeview_tables::tables::Interaction;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, FlexWrap, TextAlign};
use nativeview_ui::{
    use_theme, Skin, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
#[cfg(target_arch = "wasm32")]
use nativeview_view::TypedEventModifier;
use nativeview_view::{component, table_effect, table_fn, view, AnyView, AriaProps, ModifierList, View};

use crate::state::{run_live_accesskit_audit, A11yShowcaseState};

#[cfg(target_arch = "wasm32")]
fn is_activation_keydown(ev: &nativeview_store::ValidatedEvent<'_>) -> bool {
    !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && (ev.key() == "Enter" || (!ev.shift() && matches!(ev.key(), " " | "Space")))
}

fn toggle_sort_state(state: LocalSignal<A11yShowcaseState>) {
    let mut next = state.get();
    next.sort = match next.sort {
        AriaSortDirection::Ascending => AriaSortDirection::Descending,
        _ => AriaSortDirection::Ascending,
    };
    next.action_count += 1;
    next.announcement = format!("Sorted latency column {}", next.sort.as_aria_str());
    state.set(next);
}

fn toggle_details_state(state: LocalSignal<A11yShowcaseState>) {
    let mut next = state.get();
    next.details_expanded = !next.details_expanded;
    next.action_count += 1;
    next.announcement = if next.details_expanded {
        "Expanded ARIA disclosure panel".to_owned()
    } else {
        "Collapsed ARIA disclosure panel".to_owned()
    };
    state.set(next);
}

/// On `wasm32`, `Button` renders `<button>` and skips Rust `KeyDown` so trusted browser
/// Enter/Space clicks do not double-fire. Attaching an explicit consuming `KeyDown` modifier
/// lets both real keyboard presses (`should_prevent_default_consumed_button_key` suppresses
/// duplicate browser click) and synthetic `KeyboardEvent` dispatches activate the button.
#[cfg(target_arch = "wasm32")]
fn wasm_button_keydown(action: impl Fn() + 'static) -> ModifierList {
    ModifierList::new().with(TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            if is_activation_keydown(cx.event()) {
                cx.stop_propagation();
                action();
            }
        }),
    })
}

/// Width of the right-aligned latency column, shared by its header and every row.
const LATENCY_COLUMN_PX: f32 = 150.0;

/// Layout of table column `col` (0-based), shared by the header row and every data row so the
/// cells of one column line up: Service and Status split the remaining width, Latency is a fixed
/// right-aligned column.
fn column_style(col: usize) -> TypedStyle {
    if col < 2 {
        TypedStyle::new().flex_1()
    } else {
        TypedStyle::new()
            .flex_basis_px(LATENCY_COLUMN_PX)
            .flex_shrink(0.0)
            .text_align(TextAlign::End)
    }
}

fn data_row_view(row_idx: usize, state: LocalSignal<A11yShowcaseState>) -> AnyView {
    let aria_row = u32::try_from(row_idx + 2).unwrap_or(2);
    let row_test_id = format!("a11y-table-row-{row_idx}");
    let svc_test_id = format!("a11y-cell-{row_idx}-service");
    let status_test_id = format!("a11y-cell-{row_idx}-status");
    let latency_test_id = format!("a11y-cell-{row_idx}-latency");

    let row_meta = table_fn(move |tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(aria_row));
    });
    let col1_meta = table_fn(move |tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(aria_row))
            .col_index(nativeview_accessibility::AriaTableIndex(1));
    });
    let col2_meta = table_fn(move |tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(aria_row))
            .col_index(nativeview_accessibility::AriaTableIndex(2));
    });
    let col3_meta = table_fn(move |tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(aria_row))
            .col_index(nativeview_accessibility::AriaTableIndex(3));
    });

    AnyView::new(view! {
        Node(
            test_id: row_test_id,
            aria: AriaProps::new().role(AriaRole::Row),
            with: row_meta,
            style: TypedStyle::row()
                .width_pct(100.0)
                .justify(FlexJustify::SpaceBetween)
                .align(FlexAlign::Center)
                .gap(8.0),
        ) {
            Text(
                move || state.get().sorted_rows()[row_idx].service,
                test_id: svc_test_id,
                aria: AriaProps::new().role(AriaRole::Cell),
                with: col1_meta,
                style: move || {
                    let t = use_theme();
                    column_style(0).font_size(12.0).color(t.text.primary)
                },
            )
            Text(
                move || state.get().sorted_rows()[row_idx].status,
                test_id: status_test_id,
                aria: AriaProps::new().role(AriaRole::Cell),
                with: col2_meta,
                style: move || {
                    let t = use_theme();
                    column_style(1).font_size(12.0).color(t.text.secondary)
                },
            )
            Text(
                move || format!("{} ms", state.get().sorted_rows()[row_idx].latency_ms),
                test_id: latency_test_id,
                aria: AriaProps::new().role(AriaRole::Cell),
                with: col3_meta,
                style: move || {
                    let t = use_theme();
                    column_style(2).font_size(12.0).color(t.text.primary)
                },
            )
        }
    })
}

/// Root `view!` showcase exercising `Accessibility`, `TableSemantics`, `SetSemantics`, and
/// `AccessKitTreeBridge`.
#[component]
pub fn AccessibilityShowcaseApp() -> impl View {
    let state = LocalSignal::new(A11yShowcaseState::default());
    let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);

    let table_bounds = table_fn(|tx, node| {
        tx.edit::<TableSemantics>(node).row_count(4).col_count(3);
    });
    let header_row_meta = table_fn(|tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(1));
    });
    let svc_col_meta = table_fn(|tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(1))
            .col_index(nativeview_accessibility::AriaTableIndex(1));
    });
    let status_col_meta = table_fn(|tx, node| {
        tx.edit::<TableSemantics>(node)
            .row_index(nativeview_accessibility::AriaTableIndex(1))
            .col_index(nativeview_accessibility::AriaTableIndex(2));
    });
    let latency_col_meta = table_effect(
        move || state.get().sort,
        |tx, node, &sort| {
            tx.edit::<TableSemantics>(node)
                .row_index(nativeview_accessibility::AriaTableIndex(1))
                .col_index(nativeview_accessibility::AriaTableIndex(3))
                .sort(Some(sort));
        },
    );
    let active_rank_set = table_effect(
        move || state.get().sort,
        |tx, node, &sort| {
            let pos = match sort {
                AriaSortDirection::Descending => 3,
                _ => 1,
            };
            tx.edit::<SetSemantics>(node).pos_in_set(pos).set_size(3);
        },
    );

    let data_rows: Vec<AnyView> = (0..3).map(|i| data_row_view(i, state)).collect();

    #[cfg(target_arch = "wasm32")]
    let col_sort_btn_with = move || wasm_button_keydown(move || toggle_sort_state(state));
    #[cfg(not(target_arch = "wasm32"))]
    let col_sort_btn_with = ModifierList::new;

    #[cfg(target_arch = "wasm32")]
    let sort_btn_with = move || wasm_button_keydown(move || toggle_sort_state(state));
    #[cfg(not(target_arch = "wasm32"))]
    let sort_btn_with = ModifierList::new;

    #[cfg(target_arch = "wasm32")]
    let details_btn_with = move || wasm_button_keydown(move || toggle_details_state(state));
    #[cfg(not(target_arch = "wasm32"))]
    let details_btn_with = ModifierList::new;

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "a11y-showcase-root",
                aria: AriaProps::new()
                    .role(AriaRole::Main)
                    .label("Accessibility Showcase"),
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .min_height_pct(100.0)
                        .max_width_px(760.0)
                        .padding(18.0)
                        .gap(14.0)
                        .bg(t.surface.base)
                        .radius(14.0)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "Accessibility & AccessKit Bridge Showcase",
                        test_id: "a11y-title",
                        aria: AriaProps::new().role(AriaRole::Heading).level(1),
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(18.0).color(t.text.primary)
                        },
                    )
                    Badge(
                        label: move || format!("Sort: {}", state.get().sort.as_aria_str()),
                        variant: BadgeVariant::default(),
                    )
                }

                Node(
                    test_id: "a11y-inspector",
                    aria: AriaProps::new()
                        .role(AriaRole::Region)
                        .label("Accessibility status and live announcements")
                        .live(move || {
                            if state.get().high_priority_live {
                                AriaLive::Assertive
                            } else {
                                AriaLive::Polite
                            }
                        }),
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        move || {
                            let s = state.get();
                            format!(
                                "Sort: {} | Details: {} | Live: {} | Actions: {}",
                                s.sort.as_aria_str(),
                                if s.details_expanded { "expanded" } else { "collapsed" },
                                if s.high_priority_live { "assertive" } else { "polite" },
                                s.action_count
                            )
                        },
                        test_id: "a11y-status-line",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || state.get().announcement,
                        test_id: "a11y-announcement",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || state.get().probe_summary,
                        test_id: "a11y-probe-summary",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.tertiary)
                        },
                    )
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .padding(14.0)
                            .gap(8.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Button(
                        test_id: "action-toggle-sort",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        accessibility_label: move || {
                            format!(
                                "Toggle latency column sort, currently {}",
                                state.get().sort.as_aria_str()
                            )
                        },
                        with: sort_btn_with,
                        on_press: move |()| toggle_sort_state(state),
                    ) { Text("Toggle Column Sort") }

                    Button(
                        test_id: "action-toggle-details",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        accessibility_label: "Toggle ARIA disclosure panel",
                        aria_expanded: move || {
                            if state.get().details_expanded {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            }
                        },
                        aria_controls: "a11y-disclosure-body",
                        with: details_btn_with,
                        on_press: move |()| toggle_details_state(state),
                    ) { Text("Toggle Disclosure") }

                    Button(
                        test_id: "action-toggle-live",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Outline,
                        accessibility_label: move || {
                            if state.get().high_priority_live {
                                "Switch live region to polite"
                            } else {
                                "Escalate live region to assertive"
                            }
                        },
                        on_press: move |()| {
                            let mut next = state.get();
                            next.high_priority_live = !next.high_priority_live;
                            next.action_count += 1;
                            next.announcement = if next.high_priority_live {
                                "Live region escalated to assertive".to_owned()
                            } else {
                                "Live region set to polite".to_owned()
                            };
                            state.set(next);
                        },
                    ) { Text("Toggle Live Priority") }

                    Button(
                        test_id: "action-run-audit",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        accessibility_label: "Run live AccessKit tree projection audit",
                        on_press: move |()| {
                            let mut next = state.get();
                            let audit = run_live_accesskit_audit(next.sort);
                            next.action_count += 1;
                            next.probe_summary = format!(
                                "AccessKit nodes={} sort={:?} click={} stale_rejected={}",
                                audit.full_node_count,
                                audit.table_sort_projected,
                                audit.click_translated_ok,
                                audit.stale_epoch_rejected
                            );
                            next.announcement = "Completed live AccessKitTreeBridge audit".to_owned();
                            state.set(next);
                        },
                    ) { Text("Run AccessKit Audit") }
                }

                // WAI-ARIA 1.2 compliant `role="table"` containing only `role="row"` children
                // matching `aria-rowcount="4"` (1 header row + 3 data rows with `role="cell"`).
                Node(
                    test_id: "a11y-table",
                    aria: AriaProps::new()
                        .role(AriaRole::Table)
                        .label("Release Matrix Latency Table"),
                    with: table_bounds,
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Node(
                        test_id: "a11y-table-header",
                        aria: AriaProps::new().role(AriaRole::Row),
                        with: header_row_meta,
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Text(
                            "Service",
                            test_id: "a11y-col-service",
                            aria: AriaProps::new()
                                .role(AriaRole::ColumnHeader)
                                .label("Service"),
                            with: svc_col_meta,
                            style: move || {
                                let t = use_theme();
                                column_style(0).font_size(12.0).color(t.text.secondary)
                            },
                        )
                        Text(
                            "Status",
                            test_id: "a11y-col-status",
                            aria: AriaProps::new()
                                .role(AriaRole::ColumnHeader)
                                .label("Status"),
                            with: status_col_meta,
                            style: move || {
                                let t = use_theme();
                                column_style(1).font_size(12.0).color(t.text.secondary)
                            },
                        )
                        Node(
                            test_id: "a11y-col-latency",
                            aria: AriaProps::new()
                                .role(AriaRole::ColumnHeader)
                                .label("Latency (ms)"),
                            with: latency_col_meta,
                            style: column_style(2)
                                .flex_direction(FlexDirection::Row)
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::FlexEnd),
                        ) {
                            Button(
                                test_id: "a11y-col-latency-sort",
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Ghost,
                                accessibility_label: move || {
                                    format!(
                                        "Sort by Latency (ms), currently {}",
                                        state.get().sort.as_aria_str()
                                    )
                                },
                                with: col_sort_btn_with,
                                on_press: move |()| toggle_sort_state(state),
                            ) {
                                Text(
                                    move || format!("Latency ({})", state.get().sort.as_aria_str()),
                                    style: move || {
                                        let t = use_theme();
                                        TypedStyle::new().font_size(12.0).color(t.text.primary)
                                    },
                                )
                            }
                        }
                    }
                    {data_rows}
                }

                // Sibling metadata & disclosure panel outside `role="table"` so ARIA required
                // owned-child hierarchies stay valid (`table -> row`, `list -> listitem`,
                // named `region`).
                Node(
                    test_id: "a11y-details-panel",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(8.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        move || {
                            let rows = state.get().sorted_rows();
                            format!(
                                "Top row: {} ({} ms) | Last row: {} ({} ms)",
                                rows[0].service,
                                rows[0].latency_ms,
                                rows[2].service,
                                rows[2].latency_ms
                            )
                        },
                        test_id: "a11y-table-summary",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Node(
                        test_id: "a11y-rank-list",
                        aria: AriaProps::new()
                            .role(AriaRole::List)
                            .label("Sorted latency rankings"),
                        style: TypedStyle::col().width_pct(100.0).gap(4.0),
                    ) {
                        Text(
                            move || {
                                let rank = match state.get().sort {
                                    AriaSortDirection::Descending => 3,
                                    _ => 1,
                                };
                                format!("Android ICU position in sorted set: {rank} of 3")
                            },
                            test_id: "a11y-active-rank",
                            aria: AriaProps::new().role(AriaRole::ListItem),
                            with: active_rank_set,
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.secondary)
                            },
                        )
                    }
                    Text(
                        move || {
                            if state.get().details_expanded {
                                "Disclosure details: AccessKitTreeBridge projects NodeStore with O(dirty) XXH64 hashing and StoreEpoch action validation."
                            } else {
                                "Disclosure collapsed — press Toggle Disclosure to inspect bridge contract."
                            }
                        },
                        debug_id: "a11y-disclosure-body",
                        test_id: "a11y-disclosure-body",
                        aria: AriaProps::new()
                            .role(AriaRole::Region)
                            .label("Bridge contract details")
                            .hidden(move || !state.get().details_expanded),
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                }
            }
        }
    }
}
