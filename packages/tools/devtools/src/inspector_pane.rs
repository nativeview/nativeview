//! Selected-node Styles, Box Model, Forced Pseudo-States, and Live Table/Field Override Editor.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    NodeDetailInfo, PSEUDO_ACTIVE, PSEUDO_DISABLED, PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE,
    PSEUDO_HOVER,
};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_ui::Input;
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::{view, IntoAnyView, Match, Node, Show, Text, View};

use crate::box_model::box_model_view;
use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;
use crate::tables_view::table_card_view;

const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

const PSEUDO_ITEMS: [(&str, &str, u8); 5] = [
    ("nv-dt-pseudo-hover", ":hover", PSEUDO_HOVER),
    ("nv-dt-pseudo-active", ":active", PSEUDO_ACTIVE),
    ("nv-dt-pseudo-focus", ":focus", PSEUDO_FOCUS),
    ("nv-dt-pseudo-fv", ":focus-visible", PSEUDO_FOCUS_VISIBLE),
    ("nv-dt-pseudo-disabled", ":disabled", PSEUDO_DISABLED),
];

/// Renders the scrollable Styles / Box Model / Table Field Inspector pane.
pub(crate) fn inspector_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_err = state.clone();
    let s_err_txt = state.clone();
    let s_note = state.clone();
    let s_note_txt = state.clone();
    let s_edit_box = state.clone();
    let s_detail = state.clone();

    let s_dock = state.clone();
    Node::new()
        .test_id("nv-devtools-inspector-pane")
        .style(move || {
            let p = pal();
            let horizontal = !matches!(s_dock.dock_mode.get(), crate::dock::DevToolsDockMode::Right);
            let base = TypedStyle::new()
                .flex_col()
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .min_width_px(0.0)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Auto)
                .padding(8.0)
                .gap(6.0)
                .bg(p.bg);
            if horizontal {
                base.flex_grow(54.0).height_pct(100.0)
            } else {
                base.flex_grow(62.0).width_pct(100.0)
            }
        })
        .child(Show::new(
            move || s_err.status_error.get().is_some(),
            move || {
                let s_t = s_err_txt.clone();
                Node::new()
                    .test_id("nv-dt-error")
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .padding_xy(8.0, 6.0)
                            .border_radius(5.0)
                            .border_width(1.0)
                            .border_color(p.error)
                            .bg(p.error_bg)
                            .font_size(11.0)
                            .text_color(p.error)
                    })
                    .child(Text(move || s_t.status_error.get().unwrap_or_default()))
            },
        ))
        .child(Show::new(
            move || s_note.status_note.get().is_some(),
            move || {
                let s_t = s_note_txt.clone();
                Node::new()
                    .test_id("nv-dt-note")
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .padding_xy(8.0, 4.0)
                            .border_radius(5.0)
                            .bg(p.edited_bg)
                            .font_family(MONO_FONT)
                            .font_size(10.5)
                            .text_color(p.edited)
                    })
                    .child(Text(move || s_t.status_note.get().unwrap_or_default()))
            },
        ))
        .child(inline_editor_bar(s_edit_box, pal))
        .child(Match::new(
            move || s_detail.detail.get(),
            move |opt_detail: &Option<NodeDetailInfo>| {
                let Some(detail) = opt_detail.as_ref() else {
                    return Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .padding(14.0)
                                .border_radius(6.0)
                                .bg(p.bg_subtle)
                                .text_color(p.text_muted)
                                .font_size(12.0)
                        })
                        .child(Text("Click any node in the tree or use Pick to inspect styles & box model."))
                        .into_any_view();
                };
                detail_body_view(s_detail.clone(), pal, detail.clone()).into_any_view()
            },
        ))
}

fn inline_editor_bar(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_has = state.clone();
    Show::new(
        move || s_has.editing.get().is_some(),
        move || {
            let s_lbl = state.clone();
            let s_val = state.clone();
            let s_gen = state.clone();
            let s_chg = state.clone();
            let s_sub = state.clone();
            let s_apply = state.clone();
            let s_cancel = state.clone();

            Node::new()
                .test_id("nv-dt-inline-editor")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .gap(5.0)
                        .padding(8.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(p.accent)
                        .bg(p.bg_subtle)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .font_weight(600)
                                .text_color(p.accent)
                        })
                        .child(Text(move || {
                            s_lbl
                                .editing
                                .get()
                                .map(|e| format!("Edit {}.{}", e.table, e.field))
                                .unwrap_or_default()
                        })),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0))
                                .child(view! {
                                    Input(
                                        test_id: "nv-dt-edit-input",
                                        placeholder: "e.g. #ff0055, 16px, 50%, none",
                                        value: move || {
                                            s_val
                                                .editing
                                                .get()
                                                .map(|e| e.draft)
                                                .unwrap_or_default()
                                        },
                                        value_gen: move || s_gen.edit_gen.get(),
                                        on_change: move |v: String| s_chg.update_edit_draft(v),
                                        on_submit: move |v: String| {
                                            if let Some(e) = untrack(|| s_sub.editing.get()) {
                                                s_sub.apply_override(&e.table, &e.field, &v);
                                            }
                                        },
                                    )
                                }),
                        )
                        .child(
                            Node::new()
                                .test_id("nv-dt-edit-apply")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .cursor(CursorKind::Pointer)
                                        .padding_xy(9.0, 5.0)
                                        .border_radius(5.0)
                                        .bg(p.accent)
                                        .text_color(p.accent_fg)
                                        .font_size(11.0)
                                        .font_weight(600)
                                })
                                .on_press(move |_| {
                                    if let Some(e) = untrack(|| s_apply.editing.get()) {
                                        s_apply.apply_override(&e.table, &e.field, &e.draft);
                                    }
                                })
                                .child(Text("Apply")),
                        )
                        .child(
                            Node::new()
                                .test_id("nv-dt-edit-cancel")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .cursor(CursorKind::Pointer)
                                        .padding_xy(7.0, 5.0)
                                        .border_radius(5.0)
                                        .border_width(1.0)
                                        .border_color(p.border)
                                        .bg(p.bg_elevated)
                                        .text_color(p.text_muted)
                                        .font_size(11.0)
                                })
                                .on_press(move |_| s_cancel.cancel_edit())
                                .child(Text("Cancel")),
                        ),
                )
        },
    )
}

fn detail_body_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    detail: NodeDetailInfo,
) -> impl View {
    let title = format!("#{} <{}>", detail.node_id, detail.primary_table);
    let comp_line = detail.component_stack.join(" > ");
    let source_text = detail
        .source
        .as_ref()
        .map(|s| format!("{}:{}:{} (<{}>)", s.file, s.line, s.col, s.tag));
    let source_coords = detail
        .source
        .as_ref()
        .map(|s| (s.file.clone(), s.line, s.col));
    let authored_class = detail
        .source
        .as_ref()
        .and_then(|s| s.authored_class.clone());
    let heat_line = if detail.dirty_commits > 0 || detail.paint_reemits > 0 || detail.layout_commits > 0 {
        Some(format!(
            "heat: dirty={}  paint={}  layout={}",
            detail.dirty_commits, detail.paint_reemits, detail.layout_commits
        ))
    } else {
        None
    };
    let has_overrides = !detail.overridden_fields.is_empty();
    let overridden_set: Vec<(u64, String)> = detail.overridden_fields.clone();
    let forced_pseudo = detail.forced_pseudo;
    let tables = detail.tables.clone();

    let s_src = state.clone();
    let s_reset_one = state.clone();
    let s_reset_all = state.clone();
    let s_defaults = state.clone();
    let s_defaults_lbl = state.clone();

    let mut root = Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0))
        .child(
            // Header card
            Node::new()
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
                                        .font_size(12.0)
                                        .font_weight(700)
                                        .text_color(p.tag)
                                })
                                .child(Text(title)),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_row().gap(4.0))
                                .child(Show::new(has_overrides, move || {
                                    let s_r = s_reset_one.clone();
                                    Node::new()
                                        .test_id("nv-dt-reset-node")
                                        .style(move || {
                                            let p = pal();
                                            TypedStyle::new()
                                                .cursor(CursorKind::Pointer)
                                                .padding_xy(6.0, 2.0)
                                                .border_radius(4.0)
                                                .border_width(1.0)
                                                .border_color(p.edited)
                                                .bg(p.edited_bg)
                                                .font_size(10.0)
                                                .font_weight(600)
                                                .text_color(p.edited)
                                        })
                                        .on_press(move |_| s_r.reset_overrides(false))
                                        .child(Text("Reset node"))
                                }))
                                .child(
                                    Node::new()
                                        .test_id("nv-dt-reset-all")
                                        .style(move || {
                                            let p = pal();
                                            TypedStyle::new()
                                                .cursor(CursorKind::Pointer)
                                                .padding_xy(6.0, 2.0)
                                                .border_radius(4.0)
                                                .border_width(1.0)
                                                .border_color(p.border)
                                                .bg(p.bg_elevated)
                                                .font_size(10.0)
                                                .text_color(p.text_muted)
                                        })
                                        .on_press(move |_| s_reset_all.reset_overrides(true))
                                        .child(Text("Reset all")),
                                ),
                        ),
                )
                .child(Show::new(!comp_line.is_empty(), move || {
                    let c = comp_line.clone();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(p.component)
                        })
                        .child(Text(c))
                }))
                .child(Show::new(source_text.is_some(), move || {
                    let txt = source_text.clone().unwrap_or_default();
                    let coords = source_coords.clone();
                    let s_open = s_src.clone();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(p.accent)
                        })
                        .on_press(move |_| {
                            if let Some((ref f, l, c)) = coords {
                                s_open.open_source(f, l, c);
                            }
                        })
                        .child(Text(txt))
                }))
                .child(Show::new(authored_class.is_some(), move || {
                    let cls = format!("class: {:?}", authored_class.clone().unwrap_or_default());
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .padding_xy(6.0, 2.0)
                                .border_radius(4.0)
                                .bg(p.bg_elevated)
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.attr)
                        })
                        .child(Text(cls))
                }))
                .child(Show::new(heat_line.is_some(), move || {
                    let h = heat_line.clone().unwrap_or_default();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.text_muted)
                        })
                        .child(Text(h))
                })),
        )
        .child(box_model_view(state.clone(), pal, &detail))
        .child(pseudo_bar_view(state.clone(), pal, forced_pseudo))
        .child(
            // Tables section header + Authored/All toggle
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding_xy(2.0, 2.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(p.text_muted)
                        })
                        .child(Text(format!("Tables ({})", tables.len()))),
                )
                .child(
                    Node::new()
                        .test_id("nv-dt-toggle-defaults")
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .padding_xy(7.0, 2.0)
                                .border_radius(4.0)
                                .border_width(1.0)
                                .border_color(p.border)
                                .bg(p.bg_elevated)
                                .font_size(10.5)
                                .text_color(p.text)
                        })
                        .on_press(move |_| s_defaults.toggle_show_defaults())
                        .child(Text(move || {
                            if s_defaults_lbl.show_defaults.get() {
                                "Showing: All fields"
                            } else {
                                "Showing: Authored"
                            }
                        })),
                ),
        );

    for table in tables {
        root = root.child(table_card_view(state.clone(), pal, table, &overridden_set));
    }
    let plugin_sections = untrack(|| state.node_plugin_frames.get());
    for (plugin_id, title, frame) in plugin_sections {
        let frame_sig = LocalSignal::new(Some(frame));
        let pid = plugin_id.clone();
        let s_ev = state.clone();
        root = root.child(
            Node::new()
                .test_id(format!("nv-dt-node-plugin-{plugin_id}"))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .flex_shrink(0.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_subtle)
                        .overflow(Overflow::Hidden)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .padding_xy(8.0, 4.0)
                                .bg(p.bg_elevated)
                                .font_size(10.5)
                                .font_weight(600)
                                .text_color(p.component)
                        })
                        .child(Text(title)),
                )
                .child(
                    PluginSurfaceView::new(
                        format!("nv-dt-node-plugin-surface-{plugin_id}"),
                        frame_sig,
                        move |ev| s_ev.dispatch_plugin_event(&pid, ev),
                    )
                    .inline_section(),
                ),
        );
    }
    root
}

fn pseudo_bar_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    forced_mask: u8,
) -> impl View {
    let mut row = Node::new()
        .test_id("nv-dt-pseudo-bar")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(4.0)
                .padding_xy(6.0, 5.0)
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
                        .font_size(10.0)
                        .font_weight(600)
                        .text_color(p.text_muted)
                })
                .child(Text("Force state:")),
        );
    for (tid, label, bit) in PSEUDO_ITEMS {
        let on = (forced_mask & bit) != 0;
        let s = state.clone();
        row = row.child(
            Node::new()
                .test_id(tid)
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(6.0, 2.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(if on { p.accent } else { p.border })
                        .bg(if on { p.accent } else { p.bg_elevated })
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .font_weight(if on { 600 } else { 500 })
                        .text_color(if on { p.accent_fg } else { p.text })
                })
                .on_press(move |_| s.toggle_forced_pseudo(bit))
                .child(Text(label)),
        );
    }
    row
}
