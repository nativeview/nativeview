//! Inline issue detail, `<UiActionForm<RenameIssue>>`, and comments panel for `IssuesApp`.

use nativeview_example_issues_api::{
    AddComment, Comment, Issue, ListComments, RenameIssue,
};
use nativeview_query::QueryOptions;
use nativeview_query_view::prelude::*;
use nativeview_reactive::{Callback, Memo};
use nativeview_style::TypedStyle;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

use crate::action_form_ui::UiActionForm;
use crate::state_badge;

#[component]
pub(crate) fn IssueDetailPanel(
    issue: Issue,
    #[prop(into)] on_dismiss: Callback<()>,
    #[prop(into)] on_renamed: Callback<Issue>,
) -> impl View {
    let id_num = issue.id.0;
    let (badge_label, badge_variant) = state_badge(issue.state);
    let initial_title = issue.title.clone();

    let comments_query = use_query_with::<ListComments>(
        issue.id,
        QueryOptions::default().stale_time_ms(30_000),
    );
    let comments = Memo::new(move || {
        comments_query
            .data()
            .map(|arc| (*arc).clone())
            .unwrap_or_default()
    });

    view! {
        Card(
            test_id: "issue-detail-panel",
            variant: CardVariant::Elevated,
            padding: 18.0,
            gap: 14.0,
        ) {
            Row(justify: "space-between") {
                Row(gap: 8.0) {
                    Text(
                        format!("Issue #{id_num}"),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(16.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Badge(label: badge_label, variant: badge_variant)
                }
                Button(
                    test_id: "issue-detail-close-btn",
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    on_press: move |()| on_dismiss.call(()),
                ) {
                    Text("Done")
                }
            }

            UiActionForm::<RenameIssue>(
                test_id: "rename-issue-form",
                action: "/issues/rename",
                persist_key: format!("nv-issues-rename-{id_num}"),
                on_success: move |updated: Issue| {
                    on_renamed.call(updated);
                },
            ) {
                FormHiddenField(name: "id", value: id_num.to_string())
                FormField(
                    name: "title",
                    test_id: "rename-title-input",
                    label: "Title",
                    initial_value: initial_title,
                    required: true,
                )
                Row(justify: "flex-end") {
                    FormSubmitButton(
                        test_id: "rename-submit-btn",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                    ) {
                        Text("Save Title")
                    }
                }
            }

            Separator()

            Col(gap: 8.0) {
                Text(
                    move || format!("Comments ({})", comments.with(Vec::len)),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(theme.text.secondary)
                    },
                )
                if comments_query.is_loading() {
                    Text(
                        "Loading comments...",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(13.0)
                                .color(theme.text.secondary)
                        },
                    )
                } else if comments.with(Vec::is_empty) {
                    Text(
                        "No comments yet.",
                        test_id: "comments-empty",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(13.0)
                                .color(theme.text.secondary)
                        },
                    )
                } else {
                    for comment in comments key |c: &Comment| c.id.0 {
                        {
                            let cid = comment.peek().id.0;
                            view! {
                                Node(
                                    test_id: format!("comment-row-{cid}"),
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .padding(10.0)
                                            .radius(8.0)
                                            .border(1.0, theme.border.default)
                                            .bg(theme.surface.subtle)
                                            .flex_col()
                                            .gap(4.0)
                                    },
                                ) {
                                    Text(
                                        move || comment.with(|c| c.author.clone()),
                                        style: move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(12.0)
                                                .font_weight(600)
                                                .color(theme.text.secondary)
                                        },
                                    )
                                    Text(
                                        move || comment.with(|c| c.body.clone()),
                                        style: move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(14.0)
                                                .color(theme.text.primary)
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }

            UiActionForm::<AddComment>(
                test_id: "add-comment-form",
                action: "/issues/comment",
                persist_key: format!("nv-issues-comment-{id_num}"),
                reset_on_success: true,
            ) {
                FormHiddenField(name: "issue_id", value: id_num.to_string())
                FormField(
                    name: "body",
                    test_id: "comment-body-input",
                    label: "Add Comment",
                    placeholder: "Share an update...",
                    required: true,
                )
                Row(justify: "flex-end") {
                    FormSubmitButton(
                        test_id: "comment-submit-btn",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                    ) {
                        Text("Post Comment")
                    }
                }
            }
        }
    }
}
