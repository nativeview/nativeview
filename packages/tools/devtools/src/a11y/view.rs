//! Side-by-side Internal `SemanticTree` vs OS Accessibility Tree Comparison Panel + live
//! `devtools::a11y` findings with structured diagnostic IDs and clickable repair links.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_engine::devtools::{A11yAuditSnapshot, A11yIssueWire, A11ySeverity};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{IntoAnyView, Match, Node, Show, Text, View};

use crate::MONO_FONT;
use crate::a11y::{
    A11yComparisonRow, A11yParityStatus, OsA11yTreeSnapshot, compute_a11y_comparison,
    diagnostic_spec_for_code,
};
use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

/// Renders the Accessibility Comparison Panel (`A11y` tab).
pub(crate) fn a11y_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_snap = state.clone();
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
            move || {
                (
                    s_snap.a11y.get(),
                    s_snap.os_a11y.get(),
                    s_snap.a11y_diffs_only.get(),
                    s_snap.dark_mode.get(),
                )
            },
            move |(audit, os_tree, diffs_only, dark): &(
                A11yAuditSnapshot,
                OsA11yTreeSnapshot,
                bool,
                bool,
            )| {
                a11y_body_view(
                    state.clone(),
                    pal,
                    audit.clone(),
                    os_tree.clone(),
                    *diffs_only,
                    *dark,
                )
                .into_any_view()
            },
        ))
}

fn a11y_body_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    audit: A11yAuditSnapshot,
    os_tree: OsA11yTreeSnapshot,
    diffs_only: bool,
    dark_mode: bool,
) -> impl View + use<P> {
    let errors = audit.error_count;
    let warnings = audit.warning_count;
    let all_clean = audit.issues.is_empty();
    let rows = compute_a11y_comparison(&audit.nodes, &os_tree);
    let diff_count = rows.iter().filter(|r| r.status.is_diff()).count();
    let matched_count = rows
        .iter()
        .filter(|r| r.status == A11yParityStatus::Matched)
        .count();

    let summary_text = if os_tree.is_live {
        if all_clean && diff_count == 0 {
            format!(
                "All WCAG checks & live OS parity passed ({} semantic nodes)",
                audit.nodes.len()
            )
        } else {
            format!(
                "WCAG: {errors} err · {warnings} warn  |  OS Parity: {matched_count} match · {diff_count} diff"
            )
        }
    } else if all_clean {
        format!(
            "WCAG checks passed ({} nodes)  |  OS Parity: projected preview (no live nv.os_a11y)",
            audit.nodes.len()
        )
    } else {
        format!(
            "WCAG: {errors} err · {warnings} warn  |  OS Parity: projected preview (no live nv.os_a11y)"
        )
    };

    let s_all = state.clone();
    let s_diff = state.clone();

    let mut root = Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0))
        .child(
            Node::new()
                .test_id("nv-dt-a11y-summary")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0)
                        .padding_xy(8.0, 6.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(if errors > 0 {
                            p.error
                        } else if warnings > 0 || diff_count > 0 {
                            p.warn
                        } else if os_tree.is_live {
                            p.edited
                        } else {
                            p.border
                        })
                        .bg(if errors > 0 {
                            p.error_bg
                        } else if warnings > 0 || diff_count > 0 {
                            p.warn_bg
                        } else if os_tree.is_live {
                            p.edited_bg
                        } else {
                            p.bg_subtle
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
                                } else if warnings > 0 || diff_count > 0 {
                                    p.warn
                                } else if os_tree.is_live {
                                    p.edited
                                } else {
                                    p.text
                                })
                        })
                        .child(Text(summary_text)),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(4.0),
                        )
                        .child(
                            Node::new()
                                .test_id("nv-dt-a11y-os-badge")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .padding_xy(6.0, 2.0)
                                        .border_radius(4.0)
                                        .bg(p.bg_elevated)
                                        .font_family(MONO_FONT)
                                        .font_size(9.5)
                                        .text_color(p.text_muted)
                                })
                                .child(Text(if os_tree.is_live {
                                    format!("Live OS: {}", os_tree.platform)
                                } else {
                                    os_tree.platform.clone()
                                })),
                        )
                        .child(filter_chip(
                            "nv-dt-a11y-filter-all",
                            "All",
                            !diffs_only,
                            pal,
                            move || s_all.a11y_diffs_only.set(false),
                        ))
                        .child(filter_chip(
                            "nv-dt-a11y-filter-diffs",
                            format!("Diffs ({diff_count})"),
                            diffs_only,
                            pal,
                            move || s_diff.a11y_diffs_only.set(true),
                        )),
                ),
        );

    if !audit.issues.is_empty() {
        let mut issues_card = Node::new()
            .test_id("nv-dt-a11y-issues")
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_col()
                    .gap(5.0)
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
                    .child(Text(format!(
                        "Accessibility Findings ({})",
                        audit.issues.len()
                    ))),
            );
        for issue in &audit.issues {
            issues_card = issues_card.child(issue_row_view(state.clone(), pal, issue, dark_mode));
        }
        root = root.child(issues_card);
    }

    let visible_rows: Vec<(usize, &A11yComparisonRow)> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !diffs_only || r.status.is_diff())
        .collect();

    let mut compare_card = Node::new()
        .test_id("nv-dt-a11y-tree")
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
                .test_id("nv-dt-a11y-compare-header")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .padding_xy(6.0, 4.0),
                )
                .child(column_header("Internal SemanticTree", 44.0, pal))
                .child(column_header("Parity", 12.0, pal))
                .child(column_header(
                    if os_tree.is_live {
                        "Live OS A11y Tree"
                    } else {
                        "Projected OS A11y Preview"
                    },
                    44.0,
                    pal,
                )),
        );

    if visible_rows.is_empty() {
        compare_card = compare_card.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding(8.0)
                        .font_size(10.5)
                        .text_color(p.text_muted)
                })
                .child(Text(if diffs_only {
                    if os_tree.is_live {
                        "Zero divergences between internal SemanticTree and live OS accessibility tree."
                    } else {
                        "Live OS parity diff unavailable — host does not publish `nv.os_a11y`."
                    }
                } else {
                    "No semantic accessibility nodes reported."
                })),
        );
    } else {
        for (row_idx, row) in visible_rows {
            compare_card =
                compare_card.child(comparison_row_view(state.clone(), pal, row_idx, row));
        }
    }

    root.child(compare_card)
}

fn filter_chip(
    test_id: &'static str,
    label: impl Into<String>,
    active: bool,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl View {
    let text = label.into();
    Node::new()
        .test_id(test_id)
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(7.0, 2.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if active { p.accent } else { p.border })
                .bg(if active { p.accent } else { p.bg_elevated })
                .font_size(10.0)
                .font_weight(if active { 600 } else { 500 })
                .text_color(if active { p.accent_fg } else { p.text })
        })
        .on_press(move |_| on_press())
        .child(Text(text))
}

fn column_header<P: Fn() -> DevToolsPalette + Copy + 'static>(
    label: &'static str,
    grow: f32,
    pal: P,
) -> impl View + use<P> {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_grow(grow)
                .flex_basis_px(0.0)
                .font_size(10.5)
                .font_weight(700)
                .text_color(p.text_muted)
        })
        .child(Text(label))
}

fn issue_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    issue: &A11yIssueWire,
    dark_mode: bool,
) -> impl View + use<P> {
    let nid = issue.node_id.raw();
    let code = issue.code.clone();
    let spec = diagnostic_spec_for_code(&code, dark_mode);
    let is_err = issue.severity == A11ySeverity::Error;
    let sev_badge = format!("{} · {} · {}", spec.diag_id, spec.wcag, issue.code);
    let msg = issue.message.clone();
    let s_jump = state.clone();
    let s_repair = state;
    let repair_code = code.clone();
    let guide_line = if !spec.repair_table.is_empty() {
        format!(
            "Guide: {}  ·  target: {}.{}",
            spec.docs_ref, spec.repair_table, spec.repair_field
        )
    } else {
        format!("Guide: {}", spec.docs_ref)
    };

    Node::new()
        .test_id(format!("nv-dt-a11y-issue-{nid}-{code}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding_xy(8.0, 6.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if is_err { p.error } else { p.warn })
                .bg(if is_err { p.error_bg } else { p.warn_bg })
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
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
                        .child(Text(sev_badge)),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(5.0),
                        )
                        .child(
                            Node::new()
                                .test_id(format!("nv-dt-a11y-inspect-{nid}-{code}"))
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .cursor(CursorKind::Pointer)
                                        .padding_xy(6.0, 2.0)
                                        .border_radius(4.0)
                                        .border_width(1.0)
                                        .border_color(p.border)
                                        .bg(p.bg_elevated)
                                        .font_family(MONO_FONT)
                                        .font_size(9.5)
                                        .text_color(p.text)
                                })
                                .on_press(move |_| s_jump.jump_to_node(nid))
                                .child(Text(format!("Inspect #{nid}"))),
                        )
                        .child(
                            Node::new()
                                .test_id(format!("nv-dt-a11y-repair-{nid}-{code}"))
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .cursor(CursorKind::Pointer)
                                        .padding_xy(7.0, 2.0)
                                        .border_radius(4.0)
                                        .bg(p.accent)
                                        .font_size(10.0)
                                        .font_weight(600)
                                        .text_color(p.accent_fg)
                                })
                                .on_press(move |_| s_repair.repair_a11y_issue(nid, &repair_code))
                                .child(Text(format!("Repair: {} →", spec.repair_label))),
                        ),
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
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(9.5)
                        .text_color(p.text_muted)
                })
                .child(Text(guide_line)),
        )
}

fn comparison_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    row_idx: usize,
    row: &A11yComparisonRow,
) -> impl View + use<P> {
    let nid = row.node_id;
    let status = row.status;
    let is_diff = status.is_diff();
    let is_projected = status == A11yParityStatus::Projected;
    let is_missing = matches!(
        status,
        A11yParityStatus::MissingInOs | A11yParityStatus::RoleMismatch
    );
    let has_internal = row.internal.is_some();
    let has_os = row.os.is_some();
    let test_id = if has_internal && nid != 0 {
        format!("nv-dt-a11y-node-{nid}")
    } else {
        format!("nv-dt-a11y-os-row-{row_idx}")
    };

    let left_text = match &row.internal {
        Some(n) => {
            let role = match n.level {
                Some(lvl) => format!("[{} h{lvl}]", n.role),
                None => format!("[{}]", n.role),
            };
            let name = if n.name.is_empty() { String::new() } else { format!(" {:?}", n.name) };
            let mut flags = n.states.clone();
            if n.focusable { flags.push("focusable".to_owned()); }
            if n.disabled { flags.push("disabled".to_owned()); }
            let fl = if flags.is_empty() { String::new() } else { format!(" ({})", flags.join(", ")) };
            format!("#{} {role}{name}{fl}", n.node_id.raw())
        }
        None => "— (not in SemanticTree)".to_owned(),
    };
    let left_depth = row.internal.as_ref().map_or(0, |n| n.depth);

    let right_text = match &row.os {
        Some(o) => {
            let name = if o.name.is_empty() { String::new() } else { format!(" {:?}", o.name) };
            let fl = if o.traits.is_empty() { String::new() } else { format!(" ({})", o.traits.join(", ")) };
            format!("{} ({}){name}{fl}", o.os_role, o.normalized_role)
        }
        None => "— (missing from OS tree)".to_owned(),
    };
    let right_depth = row.os.as_ref().map_or(0, |o| o.depth);

    Node::new()
        .test_id(test_id)
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(if nid != 0 { CursorKind::Pointer } else { CursorKind::Default })
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if is_missing {
                    p.error
                } else if is_diff {
                    p.warn
                } else {
                    ColorRgba::TRANSPARENT
                })
                .bg(if is_missing {
                    p.error_bg
                } else if is_diff {
                    p.warn_bg
                } else {
                    p.bg_elevated
                })
        })
        .on_press(move |_| {
            if nid != 0 {
                state.jump_to_node(nid);
            }
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_grow(44.0)
                        .flex_basis_px(0.0)
                        .min_width_px(0.0)
                        .padding_left(f32::from(left_depth.min(10)) * 10.0)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(if has_internal { p.tag } else { p.text_muted })
                })
                .child(Text(left_text)),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_grow(12.0)
                        .flex_basis_px(0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center),
                )
                .child(Show::new(true, move || {
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .padding_xy(5.0, 1.0)
                                .border_radius(3.0)
                                .bg(if is_missing {
                                    p.error_bg
                                } else if is_diff {
                                    p.warn_bg
                                } else if is_projected {
                                    p.bg_subtle
                                } else {
                                    p.edited_bg
                                })
                                .font_family(MONO_FONT)
                                .font_size(8.5)
                                .font_weight(700)
                                .text_color(if is_missing {
                                    p.error
                                } else if is_diff {
                                    p.warn
                                } else if is_projected {
                                    p.text_muted
                                } else {
                                    p.edited
                                })
                        })
                        .child(Text(status.badge()))
                })),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_grow(44.0)
                        .flex_basis_px(0.0)
                        .min_width_px(0.0)
                        .padding_left(f32::from(right_depth.min(10)) * 10.0)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(if has_os { p.text } else { p.error })
                })
                .child(Text(right_text)),
        )
}
