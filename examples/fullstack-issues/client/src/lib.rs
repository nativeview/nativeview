//! Cross-platform fullstack issue-tracker UI (`IssuesApp`) built purely on `nativeview-query-view`,
//! `nativeview-view`, and `nativeview-ui` with zero platform-specific code.
//!
//! Runs identically over `nativeview-http-web::FetchTransport` (Web WASM cookie auth),
//! `nativeview-http-hyper::HyperTransport::with_background_runtime()` (Native Skia Bearer auth),
//! and `nativeview-server::DirectTransport` (SSR / headless tests).

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

/// The issues family's web table plugins (`nativeview-web-html` only: no canvas), registered identically
/// by the SSR server and the browser shell so Frame-0 tags and placement checks match.
#[cfg(feature = "web")]
pub fn register_web_systems(registry: &mut nativeview_backend_web::WebTableRegistry) {
    nativeview_web_html_web::register_web_html_systems(registry);
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    nativeview_linking_web::register_linking_web_tables(registry);
    registry.register(nativeview_image_web::ImageWebSystem::new());
    registry.register(nativeview_text_input_web::TextInputWebSystem::new());
}

mod action_form_ui;
mod detail;
mod panels;
pub mod query_stream_state;
#[cfg(all(target_arch = "wasm32", feature = "browser"))]
pub mod wasm_query_stream;
#[cfg(all(target_arch = "wasm32", feature = "browser"))]
pub mod browser;
#[cfg(all(target_arch = "wasm32", feature = "browser-probes"))]
pub mod wasm_probe;

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_example_issues_api::{
    CloseIssue, CloseIssueInput, CreateIssue, Issue, IssueFilter, IssueId, IssueState, ListIssues,
};
use nativeview_query::QueryOptions;
use nativeview_query_view::prelude::*;
use nativeview_reactive::{create_effect, Callback, LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Overflow};
use nativeview_ui::prelude::*;
pub(crate) use nativeview_ui::with_alpha;
use nativeview_view::{
    component, define_split_view, use_safe_area_insets, view, LazyView, ScrollProps, View,
};

use crate::action_form_ui::UiActionForm;
use crate::detail::IssueDetailPanel;
use crate::panels::{FeaturedCommentsSection, IssueRowItem, WorkspaceStatsSection};

define_split_view!(
    issue_detail_split,
    "issue_detail",
    |issue: Issue, on_dismiss: Callback<()>, on_renamed: Callback<Issue>| {
        view! {
            IssueDetailPanel(
                issue: issue,
                on_dismiss: move |()| on_dismiss.call(()),
                on_renamed: move |updated: Issue| on_renamed.call(updated),
            )
        }
    }
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterTab {
    All,
    Open,
    InProgress,
    Closed,
}

impl FilterTab {
    const ALL: [Self; 4] = [Self::All, Self::Open, Self::InProgress, Self::Closed];

    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Open => "Open",
            Self::InProgress => "In Progress",
            Self::Closed => "Closed",
        }
    }

    const fn test_id(self) -> &'static str {
        match self {
            Self::All => "filter-all",
            Self::Open => "filter-open",
            Self::InProgress => "filter-in-progress",
            Self::Closed => "filter-closed",
        }
    }

    const fn to_state(self) -> Option<IssueState> {
        match self {
            Self::All => None,
            Self::Open => Some(IssueState::Open),
            Self::InProgress => Some(IssueState::InProgress),
            Self::Closed => Some(IssueState::Closed),
        }
    }
}

pub(crate) fn state_badge(state: IssueState) -> (&'static str, BadgeVariant) {
    match state {
        IssueState::Open => ("Open", BadgeVariant::Accent),
        IssueState::InProgress => ("In Progress", BadgeVariant::Warning),
        IssueState::Closed => ("Closed", BadgeVariant::Success),
        IssueState::Unknown(_) => ("Unknown", BadgeVariant::Neutral),
    }
}

/// Top-level portable issue-tracker application wrapping [`IssuesWorkspace`] in
/// [`ThemeProvider`] and [`QueryClientProvider`].
#[component]
pub fn IssuesApp(
    client: ErasedQueryClient,
    #[prop(optional, strip_option)] sleep: Option<SleepHandle>,
    #[prop(default = IssueId(1))] featured_issue_id: IssueId,
) -> impl View {
    let mut provider = QueryClientProvider::new(client, move || {
        view! {
            IssuesWorkspace(featured_issue_id: featured_issue_id)
        }
    });
    if let Some(s) = sleep {
        provider = provider.sleep(s);
    }
    view! {
        ThemeProvider(theme: Theme::DARK) {
            {provider}
        }
    }
}

/// Interactive issue-tracker workspace (must be mounted inside [`QueryClientProvider`] and
/// [`ThemeProvider`]).
#[component]
pub fn IssuesWorkspace(#[prop(default = IssueId(1))] featured_issue_id: IssueId) -> impl View {
    let active_tab = LocalSignal::new(FilterTab::All);
    let selected_id = LocalSignal::new(Option::<IssueId>::None);
    let status_banner = LocalSignal::new(Option::<String>::None);

    let filter_opts = QueryOptions::default()
        .stale_time_ms(30_000)
        .keep_previous_data(true);
    let issues_query = use_query_with::<ListIssues>(
        IssueFilter {
            state: active_tab.peek().to_state(),
            query: None,
        },
        filter_opts,
    );
    create_effect(move || {
        let tab = active_tab.get();
        issues_query.rebind(
            IssueFilter {
                state: tab.to_state(),
                query: None,
            },
            filter_opts,
        );
    });
    let close_action = use_action::<CloseIssue>();

    let issues_list = Memo::new(move || {
        issues_query
            .data()
            .map(|arc| (*arc).clone())
            .unwrap_or_default()
    });
    let issues_indexed = Memo::new(move || {
        issues_list.with(|list| {
            list.iter()
                .enumerate()
                .map(|(idx, issue)| (idx, issue.clone()))
                .collect::<Vec<_>>()
        })
    });
    let selected_issue = Memo::new(move || {
        let sel = selected_id.get()?;
        issues_list.with(|list| list.iter().find(|it| it.id == sel).cloned())
    });

    let on_select_cb = Callback::new(move |id: IssueId| {
        selected_id.set(Some(id));
    });
    let on_close_cb = Callback::new(move |id: IssueId| {
        status_banner.set(Some(format!("Closing issue #{}...", id.0)));
        close_action.run_optimistic(CloseIssueInput { id }, move |tx| {
            tx.update_each::<ListIssues>(move |list| {
                list.iter()
                    .map(|item| {
                        if item.id == id {
                            let mut next = item.clone();
                            next.state = IssueState::Closed;
                            next
                        } else {
                            item.clone()
                        }
                    })
                    .collect()
            });
        });
    });

    view! {
        Node(
            test_id: "issues-root",
            with: ScrollProps::new(),
            style: move || {
                let theme = use_theme();
                let safe = use_safe_area_insets();
                TypedStyle::new()
                    .flex_1()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .overflow_y(Overflow::Auto)
                    .bg(theme.surface.subtle)
                    .padding_insets(EdgeInsets {
                        top: 16.0 + safe.top,
                        right: 16.0 + safe.right,
                        bottom: 16.0 + safe.bottom,
                        left: 16.0 + safe.left,
                    })
                    .align_items(FlexAlign::Center)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .max_width_px(880.0)
                    .flex_col()
                    .align_items(FlexAlign::Stretch)
                    .gap(16.0),
            ) {
                // Header row
                Row(
                    justify: "space-between",
                    nv_style: TypedStyle::new().flex_wrap(FlexWrap::Wrap).gap(12.0),
                ) {
                    Row(gap: 10.0) {
                        Text(
                            "Issue Tracker",
                            test_id: "issues-heading",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(22.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Badge(
                            test_id: "issues-count-badge",
                            label: move || {
                                let len = issues_list.with(Vec::len);
                                if len == 1 {
                                    "1 issue".to_owned()
                                } else {
                                    format!("{len} issues")
                                }
                            },
                            variant: BadgeVariant::Neutral,
                        )
                        Badge(
                            test_id: "issues-sync-badge",
                            label: move || {
                                if issues_query.is_fetching() {
                                    "Syncing..."
                                } else {
                                    "Synced"
                                }
                            },
                            variant: move || {
                                if issues_query.is_fetching() {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Success
                                }
                            },
                        )
                    }
                    Button(
                        test_id: "issues-refresh-btn",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            issues_query.refetch();
                        },
                    ) {
                        Text("Refresh")
                    }
                }

                // Streaming workspace summary counters (`<QuerySuspense id="stats">`)
                WorkspaceStatsSection()

                // Filter tabs
                Row(
                    gap: 8.0,
                    nv_style: TypedStyle::new().flex_wrap(FlexWrap::Wrap),
                ) {
                    for tab in FilterTab::ALL {
                        Button(
                            test_id: tab.test_id(),
                            variant: move || {
                                if active_tab.get() == tab {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                active_tab.set(tab);
                            },
                        ) {
                            Text(tab.label())
                        }
                    }
                }

                // Create Issue progressive ActionForm
                Card(
                    variant: CardVariant::Outlined,
                    padding: 16.0,
                    gap: 10.0,
                ) {
                    Text(
                        "Create Issue",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(600)
                                .color(theme.text.secondary)
                        },
                    )
                    UiActionForm::<CreateIssue>(
                        test_id: "create-issue-form",
                        action: "/issues/create",
                        persist_key: "nv-issues-create-draft",
                        reset_on_success: true,
                        on_success: move |created: Issue| {
                            status_banner.set(Some(format!(
                                "Created #{}: {}",
                                created.id.0, created.title
                            )));
                            selected_id.set(Some(created.id));
                        },
                    ) {
                        Row(
                            gap: 10.0,
                            align: "flex-start",
                            nv_style: TypedStyle::new()
                                .flex_wrap(FlexWrap::Wrap)
                                .width_pct(100.0),
                        ) {
                            Node(
                                style: TypedStyle::new()
                                    .flex_grow(1.0)
                                    .flex_shrink(1.0)
                                    .flex_basis_px(280.0)
                                    .min_width_px(200.0),
                            ) {
                                FormField(
                                    name: "title",
                                    test_id: "create-title-input",
                                    placeholder: "New issue title...",
                                    required: true,
                                    nv_style: TypedStyle::new().width_pct(100.0),
                                )
                            }
                            FormSubmitButton(
                                test_id: "create-submit-btn",
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Md,
                            ) {
                                Text("Create Issue")
                            }
                        }
                    }
                }

                if let Some(banner) = status_banner.get() {
                    Node(
                        test_id: "issues-status-banner",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding(12.0)
                                .radius(8.0)
                                .border(1.0, theme.border.default)
                                .bg(theme.surface.base)
                        },
                    ) {
                        Text(
                            banner,
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .color(theme.text.primary)
                            },
                        )
                    }
                }

                if let Some(err_msg) = issues_query.error().map(|e| e.to_string()) {
                    Node(
                        test_id: "issues-query-error",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding(12.0)
                                .radius(8.0)
                                .border(1.0, theme.status.danger.text)
                                .bg(theme.surface.base)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .gap(12.0)
                        },
                    ) {
                        Text(
                            format!("Failed to load issues: {err_msg}"),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .color(theme.status.danger.text)
                            },
                        )
                        Button(
                            test_id: "issues-retry-btn",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| issues_query.refetch(),
                        ) {
                            Text("Retry")
                        }
                    }
                }

                if let Some(err_msg) = close_action.error().map(|e| e.to_string()) {
                    Node(
                        test_id: "issues-close-error",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding(12.0)
                                .radius(8.0)
                                .border(1.0, theme.status.danger.text)
                                .bg(theme.surface.base)
                        },
                    ) {
                        Text(
                            format!("Close failed (rolled back): {err_msg}"),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .color(theme.status.danger.text)
                            },
                        )
                    }
                }

                // Issue list surface
                Node(
                    test_id: "issues-list",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .align_items(FlexAlign::Stretch)
                            .border(1.0, theme.border.default)
                            .radius(10.0)
                            .bg(theme.surface.base)
                            .overflow_mode(Overflow::Hidden)
                    },
                ) {
                    if issues_query.is_loading() {
                        Node(
                            test_id: "issues-loading",
                            style: TypedStyle::new().padding(24.0),
                        ) {
                            Text(
                                "Loading issues...",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .color(theme.text.secondary)
                                },
                            )
                        }
                    } else if issues_list.with(Vec::is_empty) {
                        Node(
                            test_id: "issues-empty",
                            style: TypedStyle::new().padding(24.0),
                        ) {
                            Text(
                                "No issues match this filter.",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .color(theme.text.secondary)
                                },
                            )
                        }
                    } else {
                        for row in issues_indexed key |(_, issue): &(usize, Issue)| issue.id.0 {
                            {
                                let issue_id = row.peek().1.id;
                                view! {
                                    IssueRowItem(
                                        issue_id: issue_id,
                                        row: row,
                                        selected_id: selected_id,
                                        on_select: on_select_cb,
                                        on_close: on_close_cb,
                                    )
                                }
                            }
                        }
                    }
                }

                // Streaming featured discussion (`<QuerySuspense id="comments">`)
                FeaturedCommentsSection(issue_id: featured_issue_id)

                // Selected issue inline editor + comments (lazy-split on wasm32; Frame 0 sync on native)
                if let Some(issue) = selected_issue.get() {
                    {
                        let on_dismiss = Callback::new(move |()| selected_id.set(None));
                        let on_renamed = Callback::new(move |updated: Issue| {
                            status_banner.set(Some(format!(
                                "Renamed #{} to {}",
                                updated.id.0, updated.title
                            )));
                        });
                        LazyView::from_split(issue_detail_split(issue, on_dismiss, on_renamed))
                    }
                }
            }
        }
    }
}
