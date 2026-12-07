//! Interactive `view!` UI exercising ARIA semantics (`AriaRole`, `AriaLive`, `AriaExpanded`),
//! `TableSemantics` (`AriaSortDirection`), and live `AccessKitTreeBridge` auditing.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_accessibility::AriaSortDirection;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, FlexWrap};
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AriaProps, View};

use crate::state::{run_live_accesskit_audit, A11yShowcaseState};

/// Root `view!` showcase exercising `Accessibility`, `TableSemantics`, and `AccessKitTreeBridge`.
#[component]
pub fn AccessibilityShowcaseApp() -> impl View {
    let state = LocalSignal::new(A11yShowcaseState::default());
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "a11y-showcase-root",
                aria: AriaProps::new().role(AriaRole::Main),
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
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
                    aria: AriaProps::new().role(AriaRole::Region).live(AriaLive::Polite),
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
                        on_press: move |()| {
                            let mut next = state.get();
                            next.sort = match next.sort {
                                AriaSortDirection::Ascending => AriaSortDirection::Descending,
                                _ => AriaSortDirection::Ascending,
                            };
                            next.action_count += 1;
                            next.announcement = format!(
                                "Sorted latency column {}",
                                next.sort.as_aria_str()
                            );
                            state.set(next);
                        },
                    ) { Text("Toggle Column Sort") }

                    Button(
                        test_id: "action-toggle-details",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| {
                            let mut next = state.get();
                            next.details_expanded = !next.details_expanded;
                            next.action_count += 1;
                            next.announcement = if next.details_expanded {
                                "Expanded ARIA disclosure panel".to_owned()
                            } else {
                                "Collapsed ARIA disclosure panel".to_owned()
                            };
                            state.set(next);
                        },
                    ) { Text("Toggle Disclosure") }

                    Button(
                        test_id: "action-toggle-live",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Outline,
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

                Node(
                    test_id: "a11y-table",
                    aria: AriaProps::new().role(AriaRole::Table),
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
                    Text(
                        move || {
                            if state.get().details_expanded {
                                "Disclosure details: AccessKitTreeBridge projects NodeStore with O(dirty) XXH64 hashing and StoreEpoch action validation."
                            } else {
                                "Disclosure collapsed — press Toggle Disclosure to inspect bridge contract."
                            }
                        },
                        test_id: "a11y-disclosure-body",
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
