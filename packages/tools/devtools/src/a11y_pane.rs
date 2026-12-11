//! Live semantic Accessibility tree & WCAG 2.x audit pane (`A11y` DevTools tab).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{A11yAuditSnapshot, A11yIssueWire, A11yNodeWire, A11ySeverity};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{IntoAnyView, Match, Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

/// Renders the live Accessibility audit issues and semantic tree pane.
pub(crate) fn a11y_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_a11y = state.clone();
    Node::new()
        .test_id("nv-devtools-a11y-pane")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Auto)
                .padding(8.0)
                .gap(8.0)
                .bg(p.bg)
        })
        .child(Match::new(
            move || s_a11y.a11y.get(),
            move |audit: &A11yAuditSnapshot| {
                a11y_body_view(state.clone(), pal, audit.clone()).into_any_view()
            },
        ))
}

fn a11y_body_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    audit: A11yAuditSnapshot,
) -> impl View + use<P> {
    let errors = audit.error_count;
    let warnings = audit.warning_count;
    let all_clean = audit.issues.is_empty();

    let mut root = Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0))
        .child(
            // Audit summary banner
            Node::new()
                .test_id("nv-dt-a11y-summary")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding_xy(8.0, 6.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(if errors > 0 {
                            p.error
                        } else if warnings > 0 {
                            p.warn
                        } else {
                            p.edited
                        })
                        .bg(if errors > 0 {
                            p.error_bg
                        } else if warnings > 0 {
                            p.warn_bg
                        } else {
                            p.edited_bg
                        })
                })
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(if errors > 0 {
                                    p.error
                                } else if warnings > 0 {
                                    p.warn
                                } else {
                                    p.edited
                                })
                        })
                        .child(Text(if all_clean {
                            format!("All WCAG checks passed ({} semantic nodes)", audit.nodes.len())
                        } else {
                            format!(
                                "WCAG Audit: {errors} error(s), {warnings} warning(s) across {} nodes",
                                audit.nodes.len()
                            )
                        })),
                ),
        );

    if !audit.issues.is_empty() {
        let mut issues_card = Node::new()
            .test_id("nv-dt-a11y-issues")
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_col()
                    .gap(4.0)
                    .padding(8.0)
                    .border_radius(6.0)
                    .border_width(1.0)
                    .border_color(p.border)
                    .bg(p.bg_subtle)
            })
            .child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .font_size(11.0)
                            .font_weight(700)
                            .text_color(p.text_muted)
                    })
                    .child(Text(format!("Issues ({})", audit.issues.len()))),
            );
        for issue in &audit.issues {
            issues_card = issues_card.child(issue_row_view(state.clone(), pal, issue));
        }
        root = root.child(issues_card);
    }

    let mut tree_card = Node::new()
        .test_id("nv-dt-a11y-tree")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("Semantic A11y Tree ({})", audit.nodes.len()))),
        );
    for node in &audit.nodes {
        tree_card = tree_card.child(a11y_node_row(state.clone(), pal, node));
    }
    root = root.child(tree_card);
    root
}

fn issue_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    issue: &A11yIssueWire,
) -> impl View + use<P> {
    let nid = issue.node_id;
    let is_err = issue.severity == A11ySeverity::Error;
    let badge = format!("{} · {}", issue.severity.as_str(), issue.code);
    let msg = issue.message.clone();

    Node::new()
        .test_id(format!("nv-dt-a11y-issue-{nid}-{}", issue.code))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_col()
                .gap(2.0)
                .padding_xy(7.0, 5.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if is_err { p.error } else { p.warn })
                .bg(if is_err { p.error_bg } else { p.warn_bg })
        })
        .on_press(move |_| state.jump_to_node(nid))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .font_weight(700)
                                .text_color(if is_err { p.error } else { p.warn })
                        })
                        .child(Text(badge)),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.text_muted)
                        })
                        .child(Text(format!("Node #{nid}"))),
                ),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(10.5).text_color(p.text)
                })
                .child(Text(msg)),
        )
}

fn a11y_node_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    node: &A11yNodeWire,
) -> impl View + use<P> {
    let nid = node.node_id;
    let depth = node.depth;
    let role = match node.level {
        Some(lvl) => format!("[{} h{lvl}]", node.role),
        None => format!("[{}]", node.role),
    };
    let name = node.name.clone();
    let has_name = !name.is_empty();
    let mut flags = node.states.clone();
    if node.focusable {
        flags.push("focusable".to_owned());
    }
    if node.disabled {
        flags.push("disabled".to_owned());
    }
    let flags_str = flags.join(", ");

    Node::new()
        .test_id(format!("nv-dt-a11y-node-{nid}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(5.0)
                .padding_y(3.0)
                .padding_left(6.0 + f32::from(depth.min(16)) * 12.0)
                .padding_right(6.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .on_press(move |_| state.jump_to_node(nid))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("#{nid}"))),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .font_weight(600)
                        .text_color(p.tag)
                })
                .child(Text(role)),
        )
        .child(Show::new(has_name, move || {
            let n = format!("{:?}", name);
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(10.5).text_color(p.text)
                })
                .child(Text(n))
        }))
        .child(Show::new(!flags_str.is_empty(), move || {
            let f = flags_str.clone();
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(9.5)
                        .text_color(p.attr)
                })
                .child(Text(f))
        }))
}
