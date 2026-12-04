//! Streaming [`QuerySuspense`] summary and featured-discussion panels for `IssuesApp`.
//!
//! Both panels run identically under SSR (`QueryMode::Ssr` out-of-order Declarative Shadow DOM),
//! Web WASM (mid-stream and post-stream hydration), and Native Skia desktop hosts.

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_example_issues_api::{
    GetWorkspaceStats, Issue, IssueId, IssueState, ListComments, StatsRequest, WorkspaceStats,
};
use nativeview_query::QueryOptions;
use nativeview_query_view::prelude::*;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

use crate::{state_badge, with_alpha};

/// Streaming workspace counters wrapped in `QuerySuspense(id = "stats")`.
#[component]
pub(crate) fn WorkspaceStatsSection() -> impl View {
    QuerySuspense::new(
        || view! { WorkspaceStatsContent() },
        move || {
            view! {
                Node(
                    test_id: "stats-skeleton",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .padding_xy(16.0, 14.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.base)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                    },
                ) {
                    Text(
                        "Loading workspace stats...",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(13.0)
                                .color(theme.text.secondary)
                        },
                    )
                }
            }
        },
    )
    .id("stats")
    .error_fallback(move |report: UiErrorReport, reset: ErrorBoundaryReset| {
        let msg = report.message;
        view! {
            Node(
                test_id: "stats-error-boundary",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding_xy(16.0, 14.0)
                        .radius(10.0)
                        .border(1.0, theme.status.danger.text)
                        .bg(theme.surface.base)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0)
                },
            ) {
                Text(
                    format!("Failed to load workspace stats: {msg}"),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(13.0)
                            .color(theme.status.danger.text)
                    },
                )
                Button(
                    test_id: "stats-error-retry",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| reset.reset(),
                ) {
                    Text("Retry")
                }
            }
        }
    })
}

#[component]
fn WorkspaceStatsContent() -> impl View {
    let stats_query = use_query_with::<GetWorkspaceStats>(
        StatsRequest::default(),
        QueryOptions::default().stale_time_ms(30_000),
    );

    stats_query.render_suspended(move |stats_arc| {
        let theme = use_theme();
        let border = theme.border.default;
        let surface = theme.surface.base;
        let fg = theme.text.primary;
        let muted = theme.text.secondary;

        let stats: WorkspaceStats = *stats_arc;
        let comments_badge = if stats.total_comments == 1 {
            "1 comment".to_owned()
        } else {
            format!("{} comments", stats.total_comments)
        };

        view! {
            Node(
                test_id: "stats-panel",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Stretch)
                    .gap(10.0),
            ) {
                StatMetricTile(
                    test_id: "stats-total",
                    label: "Total",
                    value: stats.total.to_string(),
                    border: border,
                    surface: surface,
                    fg: fg,
                    muted: muted,
                )
                StatMetricTile(
                    test_id: "stats-open",
                    label: "Open",
                    value: stats.open.to_string(),
                    border: border,
                    surface: surface,
                    fg: fg,
                    muted: muted,
                )
                StatMetricTile(
                    test_id: "stats-in-progress",
                    label: "In Progress",
                    value: stats.in_progress.to_string(),
                    border: border,
                    surface: surface,
                    fg: fg,
                    muted: muted,
                )
                StatMetricTile(
                    test_id: "stats-closed",
                    label: "Closed",
                    value: stats.closed.to_string(),
                    border: border,
                    surface: surface,
                    fg: fg,
                    muted: muted,
                )
                Node(
                    test_id: "stats-comments",
                    style: TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis_px(130.0)
                        .min_width_px(110.0)
                        .padding_xy(14.0, 12.0)
                        .radius(10.0)
                        .border(1.0, border)
                        .bg(surface)
                        .flex_col()
                        .justify_content(FlexJustify::Center)
                        .gap(4.0),
                ) {
                    Text(
                        "Discussion",
                        style: TypedStyle::new()
                            .font_size(11.0)
                            .font_weight(600)
                            .color(muted),
                    )
                    Text(
                        comments_badge,
                        style: TypedStyle::new()
                            .font_size(15.0)
                            .font_weight(700)
                            .color(fg),
                    )
                }
            }
        }
    })
}

#[component]
fn StatMetricTile(
    test_id: &'static str,
    label: &'static str,
    value: String,
    border: ColorRgba,
    surface: ColorRgba,
    fg: ColorRgba,
    muted: ColorRgba,
) -> impl View {
    view! {
        Node(
            test_id: test_id,
            style: TypedStyle::new()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis_px(110.0)
                .min_width_px(96.0)
                .padding_xy(14.0, 12.0)
                .radius(10.0)
                .border(1.0, border)
                .bg(surface)
                .flex_col()
                .gap(4.0),
        ) {
            Text(
                label,
                style: TypedStyle::new()
                    .font_size(11.0)
                    .font_weight(600)
                    .color(muted),
            )
            Text(
                value,
                style: TypedStyle::new()
                    .font_size(20.0)
                    .font_weight(700)
                    .color(fg),
            )
        }
    }
}

/// Streaming featured issue comments panel wrapped in `QuerySuspense(id = "comments")`.
///
/// When pointed at a missing issue (e.g. `?comments_issue=999`), `ListComments` settles to
/// `ApiError::NotFound` after HTTP `200 OK` headers are flushed and renders the identical
/// `ErrorBoundary` fallback across 0-JS SSR and hydrated WASM.
#[component]
pub(crate) fn FeaturedCommentsSection(issue_id: IssueId) -> impl View {
    let id_num = issue_id.0;

    QuerySuspense::new(
        move || view! { FeaturedCommentsContent(issue_id: issue_id) },
        move || {
            view! {
                Node(
                    test_id: "comments-skeleton",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .padding(16.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.base)
                            .flex_col()
                            .gap(6.0)
                    },
                ) {
                    Text(
                        format!("Featured Discussion · Issue #{id_num}"),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(600)
                                .color(theme.text.secondary)
                        },
                    )
                    Text(
                        "Streaming comments...",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(13.0)
                                .color(theme.text.secondary)
                        },
                    )
                }
            }
        },
    )
    .id("comments")
    .error_fallback(move |report: UiErrorReport, reset: ErrorBoundaryReset| {
        let msg = report.message;
        view! {
            Node(
                test_id: "comments-error-boundary",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding(16.0)
                        .radius(10.0)
                        .border(1.0, theme.status.danger.text)
                        .bg(theme.surface.base)
                        .flex_col()
                        .gap(10.0)
                },
            ) {
                Row(
                    justify: "space-between",
                    nv_style: TypedStyle::new().flex_wrap(FlexWrap::Wrap).gap(8.0),
                ) {
                    Col(gap: 4.0, align: "flex-start") {
                        Text(
                            format!("Could not load discussion for Issue #{id_num}"),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .font_weight(700)
                                    .color(theme.status.danger.text)
                            },
                        )
                        Text(
                            msg,
                            test_id: "comments-error-message",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.secondary)
                            },
                        )
                    }
                    Button(
                        test_id: "comments-error-retry",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| reset.reset(),
                    ) {
                        Text("Retry")
                    }
                }
            }
        }
    })
}

#[component]
fn FeaturedCommentsContent(issue_id: IssueId) -> impl View {
    let id_num = issue_id.0;
    let comments_query = use_query_with::<ListComments>(
        issue_id,
        QueryOptions::default().stale_time_ms(30_000),
    );

    comments_query.render_suspended(move |comments| {
        let theme = use_theme();
        let border = theme.border.default;
        let surface = theme.surface.base;
        let subtle_bg = theme.surface.subtle;
        let fg = theme.text.primary;
        let muted = theme.text.secondary;
        let comments_vec = (*comments).clone();
        let badge_label = if comments_vec.len() == 1 {
            "1 comment".to_owned()
        } else {
            format!("{} comments", comments_vec.len())
        };
        let is_empty = comments_vec.is_empty();

        view! {
            Node(
                test_id: "featured-comments-panel",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .padding(16.0)
                    .radius(10.0)
                    .border(1.0, border)
                    .bg(surface)
                    .flex_col()
                    .gap(10.0),
            ) {
                Row(justify: "space-between") {
                    Text(
                        format!("Featured Discussion · Issue #{id_num}"),
                        style: TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(muted),
                    )
                    Badge(
                        test_id: "featured-comments-count",
                        label: badge_label,
                        variant: BadgeVariant::Neutral,
                    )
                }
                if is_empty {
                    Text(
                        "No comments on this issue yet.",
                        test_id: "featured-comments-empty",
                        style: TypedStyle::new().font_size(13.0).color(muted),
                    )
                } else {
                    for comment in comments_vec.clone() {
                        Node(
                            test_id: format!("featured-comment-{}", comment.id.0),
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .padding_xy(12.0, 10.0)
                                .radius(8.0)
                                .border(1.0, border)
                                .bg(subtle_bg)
                                .flex_col()
                                .gap(4.0),
                        ) {
                            Text(
                                comment.author,
                                style: TypedStyle::new()
                                    .font_size(12.0)
                                    .font_weight(600)
                                    .color(muted),
                            )
                            Text(
                                comment.body,
                                style: TypedStyle::new().font_size(14.0).color(fg),
                            )
                        }
                    }
                }
            }
        }
    })
}

#[component]
pub(crate) fn IssueRowItem(
    issue_id: IssueId,
    row: ReadSignal<(usize, Issue)>,
    selected_id: LocalSignal<Option<IssueId>>,
    on_select: Callback<IssueId>,
    on_close: Callback<IssueId>,
) -> impl View {
    let id_num = issue_id.0;

    view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Stretch),
        ) {
            if row.with(|(idx, _)| *idx > 0) {
                Separator()
            }
            Node(
                test_id: format!("issue-row-{id_num}"),
                style: move || {
                    let theme = use_theme();
                    let is_selected = selected_id.get() == Some(issue_id);
                    let selected_bg = if is_selected {
                        theme.state.selected
                    } else {
                        with_alpha(theme.state.selected, 0)
                    };
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0)
                        .padding(14.0)
                        .bg(selected_bg)
                },
            ) {
                Col(
                    gap: 6.0,
                    align: "flex-start",
                    nv_style: TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis(Dimension::Points(260.0))
                        .min_width_px(0.0),
                ) {
                    Row(
                        gap: 8.0,
                        nv_style: TypedStyle::new().flex_wrap(FlexWrap::Wrap),
                    ) {
                        Text(
                            format!("#{id_num}"),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_weight(600)
                                    .color(theme.text.secondary)
                            },
                        )
                        Text(
                            move || row.with(|(_, it)| it.title.clone()),
                            test_id: format!("issue-title-{id_num}"),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(15.0)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            },
                        )
                    }
                    Row(gap: 8.0) {
                        Badge(
                            test_id: format!("issue-state-{id_num}"),
                            label: move || row.with(|(_, it)| state_badge(it.state).0),
                            variant: move || row.with(|(_, it)| state_badge(it.state).1),
                        )
                        Text(
                            move || {
                                row.with(|(_, it)| {
                                    if it.comment_count == 1 {
                                        "1 comment".to_owned()
                                    } else {
                                        format!("{} comments", it.comment_count)
                                    }
                                })
                            },
                            test_id: format!("issue-comments-count-{id_num}"),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.secondary)
                            },
                        )
                    }
                }
                Row(gap: 8.0) {
                    Button(
                        test_id: format!("issue-select-{id_num}"),
                        variant: move || {
                            if selected_id.get() == Some(issue_id) {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| on_select.call(issue_id),
                    ) {
                        Text(move || {
                            if selected_id.get() == Some(issue_id) {
                                "Editing"
                            } else {
                                "Edit"
                            }
                        })
                    }
                    if row.with(|(_, it)| it.state != IssueState::Closed) {
                        Button(
                            test_id: format!("issue-close-{id_num}"),
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Sm,
                            on_press: move |()| on_close.call(issue_id),
                        ) {
                            Text("Close")
                        }
                    }
                }
            }
        }
    }
}
