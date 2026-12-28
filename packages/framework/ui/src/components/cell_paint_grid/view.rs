//! Composable [`CellPaintGrid`] 2D categorical brush-paint matrix view with pointer click/drag-paint,
//! Shift-arrow rectangular keyboard selection, numeric brush shortcuts, ARIA grid semantics & live
//! announcements, RTL navigation, Dynamic Type, and Light/Dark polarity.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_reactive::{Callback, LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, Match, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    Text, View, component,
};

use crate::components::cell_paint_grid::state::{
    CellBrush, CellPaintAction, CellPaintCoord, CellPaintGridHandle, CellPaintGridState,
    CellPaintTone, use_cell_paint_grid,
};
use crate::components::interactive::{InteractionProps, use_instance_id, with_pressable_states};
use crate::parts::use_is_rtl;
use crate::theme::use_theme;

/// Context passed to a custom [`CellPaintGrid`] `render_cell` callback.
#[derive(Clone)]
pub struct CellPaintRenderContext {
    /// Zero-based cell coordinate.
    pub coord: CellPaintCoord,
    /// Current brush value at this cell.
    pub value: u8,
    /// Whether this cell is currently inside the rectangular keyboard selection.
    pub selected: bool,
    /// Whether keyboard focus rests on this cell.
    pub focused: bool,
}

/// Composable 2D categorical matrix supporting click/drag-paint, Shift-arrow rectangular keyboard
/// selection, numeric brush shortcuts (`0`–`9`), ARIA grid roles/announcements, and RTL navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CellPaintGrid(
    /// Optional external [`CellPaintGridHandle`] from [`use_cell_paint_grid`].
    #[prop(optional, strip_option)]
    handle: Option<CellPaintGridHandle>,
    /// Row count when `handle` is omitted.
    #[prop(default = 5)]
    rows: Prop<usize>,
    /// Column count when `handle` is omitted.
    #[prop(default = 7)]
    cols: Prop<usize>,
    /// Categorical brush definitions when `handle` is omitted.
    #[prop(default)]
    brushes: OptProp<Vec<CellBrush>>,
    /// Optional row header labels.
    #[prop(default)]
    row_labels: OptProp<Vec<String>>,
    /// Optional column header labels.
    #[prop(default)]
    col_labels: OptProp<Vec<String>>,
    /// Whether to display the interactive brush palette toolbar above the grid.
    #[prop(default = true)]
    show_palette: Prop<bool>,
    /// Optional explicit layout direction (`Ltr` / `Rtl`); inherits ambient locale when omitted.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Accessible label for the grid.
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked whenever one or more cells are painted or restored via undo/redo.
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<Vec<u8>>>,
    /// Optional custom cell content renderer.
    #[prop(optional, strip_option, into)]
    render_cell: Option<Callback<CellPaintRenderContext, AnyView>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let rows_copy = rows.into_copy();
    let cols_copy = cols.into_copy();
    let brushes_copy = brushes.into_copy();
    let row_lbls_copy = row_labels.into_copy();
    let col_lbls_copy = col_labels.into_copy();
    let show_pal_copy = show_palette.into_copy();
    let dir_copy = direction.into_copy();
    let aria_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let grid = handle.unwrap_or_else(|| {
        untrack(|| {
            let h = use_cell_paint_grid(
                rows_copy.get(),
                cols_copy.get(),
                brushes_copy.get().unwrap_or_default(),
            );
            if let Some(rl) = row_lbls_copy.get() {
                h.update(|s| s.row_labels = rl);
            }
            if let Some(cl) = col_lbls_copy.get() {
                h.update(|s| s.col_labels = cl);
            }
            h
        })
    });

    let grid_aria = OptTextProp::Derived(Box::new(move || {
        Some(aria_copy.get().unwrap_or(Cow::Borrowed("Cell paint grid")))
    }));

    let (row_count, col_count, brush_list, row_hdrs, col_hdrs) = untrack(|| {
        grid.with_state(|s| {
            (
                s.rows(),
                s.cols(),
                s.brushes.clone(),
                s.row_labels.clone(),
                s.col_labels.clone(),
            )
        })
    });

    // Optional reactive brush palette toolbar with numeric shortcut badges.
    let palette_bar = Show::new(
        move || show_pal_copy.get(),
        move || {
            let mut bar = Node::new()
                .data_slot("cell-paint-palette")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Group)
                        .label("Brush palette"),
                )
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .gap(t.spacing.xs)
                        .align_items(FlexAlign::Center)
                });
            for b in &brush_list {
                let b_val = b.value;
                let b_tone = b.tone;
                let label = match b.shortcut {
                    Some(ch) => format!("[{ch}] {}", b.label),
                    None => b.label.clone(),
                };
                bar = bar.child(
                    Node::new()
                        .test_id(format!("cell-paint-brush-{b_val}"))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(label.clone())
                                .pressed(move || {
                                    Some(if grid.active_brush() == b_val {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }),
                        )
                        .with(InteractionProps::new().focusable(true))
                        .on_press(move |_| {
                            let _ = grid.set_active_brush(b_val);
                        })
                        .style(move || {
                            let t = use_theme();
                            let active = grid.active_brush() == b_val;
                            let (bg, border) = b_tone.colors(&t);
                            with_pressable_states(
                                TypedStyle::new()
                                    .min_height_px(t.scaled_control_px(30.0))
                                    .padding_xy(t.spacing.sm, t.spacing.xs)
                                    .radius(t.radius.sm)
                                    .bg(bg)
                                    .border(1.0, if active { t.border.focus } else { border })
                                    .outline(if active { 2.0 } else { 0.0 }, t.border.focus)
                                    .justify_content(FlexJustify::Center)
                                    .align_items(FlexAlign::Center),
                                &t,
                                bg,
                                false,
                            )
                        })
                        .child(Text(label).style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .color(t.text.primary)
                                .font_size(t.typography.caption.size)
                                .line_height_ratio(t.typography.caption.line_height)
                                .font_weight(if grid.active_brush() == b_val {
                                    600
                                } else {
                                    500
                                })
                        })),
                );
            }
            bar
        },
    );

    // Main ARIA grid (`role="grid"` -> `role="row"` -> `role="gridcell"`).
    // Single focusable grid container with inner cells body owning pointer capture & geometry.
    let active_pointer: LocalSignal<Option<u32>> = LocalSignal::new(None);
    let body_rect: LocalSignal<(f32, f32, f32, f32)> = LocalSignal::new((0.0, 0.0, 0.0, 0.0));
    let row_hdr_widths: LocalSignal<Vec<f32>> = LocalSignal::new(vec![0.0; row_count]);
    let has_row_hdrs = !row_hdrs.is_empty();
    let inst_id = use_instance_id("cell-paint", None);
    let active_inst = inst_id.clone();
    let mut matrix = Node::new()
        .data_slot("cell-paint-matrix")
        .aria(
            AriaProps::new()
                .role(AriaRole::Grid)
                .label(grid_aria)
                .active_descendant(move || {
                    grid.with_state(|s| {
                        s.selection.map(|sel| {
                            format!("{active_inst}-cell-{}-{}", sel.focus.row, sel.focus.col)
                        })
                    })
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.alt() || ev.in_text_input() {
                return;
            }
            let is_rtl = untrack(|| use_is_rtl(dir_copy.get()));
            let act = grid.handle_key(ev.key(), ev.shift(), ev.ctrl() || ev.meta(), is_rtl);
            if !matches!(act, CellPaintAction::None) {
                cx.stop_propagation();
                if matches!(
                    act,
                    CellPaintAction::Painted { .. } | CellPaintAction::HistoryRestored
                ) && let Some(cb) = on_change
                {
                    let _ = cb.try_call(grid.cells());
                }
            }
        })
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(2.0)
                .width_pct(100.0)
                .padding(t.spacing.xs)
                .bg(t.surface.base)
                .border(1.0, t.border.subtle)
                .radius(t.radius.md)
        });

    // Optional column header row.
    if !col_hdrs.is_empty() {
        let mut hdr_row = Node::new()
            .aria(AriaProps::new().role(AriaRole::Row))
            .style(move || {
                let is_rtl = use_is_rtl(dir_copy.get());
                TypedStyle::new()
                    .flex_direction(if is_rtl {
                        FlexDirection::RowReverse
                    } else {
                        FlexDirection::Row
                    })
                    .gap(2.0)
                    .width_pct(100.0)
            });
        if !row_hdrs.is_empty() {
            hdr_row = hdr_row.child(Node::new().style(move || {
                let t = use_theme();
                let unified = row_hdr_widths.with(|ws| ws.iter().copied().fold(0.0f32, f32::max));
                TypedStyle::new()
                    .min_width_px(unified.max(t.scaled_control_px(64.0)))
                    .flex_shrink(0.0)
            }));
        }
        for c in 0..col_count {
            let lbl = col_hdrs.get(c).cloned().unwrap_or_default();
            hdr_row = hdr_row.child(
                Node::new()
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::ColumnHeader)
                            .label(lbl.clone()),
                    )
                    .style(move || {
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .min_width_px(0.0)
                            .justify_content(FlexJustify::Center)
                            .align_items(FlexAlign::Center)
                    })
                    .child(Text(lbl).style(move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .color(t.text.tertiary)
                            .font_size(t.typography.caption.size)
                            .line_height_ratio(t.typography.caption.line_height)
                            .font_weight(600)
                    })),
            );
        }
        matrix = matrix.child(hdr_row);
    }

    // Inner cells body container owns pointer capture & measured geometry (excluding headers/padding).
    let mut cells_body = Node::new()
        .test_id("cell-paint-body")
        .data_slot("cell-paint-body")
        .on_layout(move |cx| {
            let ev = cx.event();
            if ev.width() > 1.0 && ev.height() > 1.0 {
                let _ = body_rect.try_set((ev.x(), ev.y(), ev.width(), ev.height()));
            }
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            let ev = cx.event();
            if ev.pointer_button() != 0 || active_pointer.peek().is_some() {
                return;
            }
            let _ = active_pointer.try_set(Some(ev.pointer_id()));
            let _ = cx.set_pointer_capture(cx.current_target());
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let ev = cx.event();
            if active_pointer.peek() != Some(ev.pointer_id()) || row_count == 0 || col_count == 0 {
                return;
            }
            let (bx, by, bw, bh) = body_rect.peek();
            let is_rtl = untrack(|| use_is_rtl(dir_copy.get()));
            let hdr_offset = if has_row_hdrs {
                let measured =
                    untrack(|| row_hdr_widths.with(|ws| ws.iter().copied().fold(0.0f32, f32::max)));
                if measured > 1.0 {
                    let min_hdr = untrack(|| use_theme().scaled_control_px(64.0));
                    measured.max(min_hdr) + 2.0
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let cells_w = (bw - hdr_offset).max(0.0);
            let norm = if cells_w > 1.0 && bh > 1.0 {
                let cells_x = if is_rtl { bx } else { bx + hdr_offset };
                if let (Some(raw_nx), Some(ny)) = (ev.target_norm_x(), ev.target_norm_y()) {
                    let px_x = raw_nx * bw;
                    let nx = (px_x - if is_rtl { 0.0 } else { hdr_offset }) / cells_w;
                    Some((nx, ny))
                } else {
                    Some(((ev.x() - cells_x) / cells_w, (ev.y() - by) / bh))
                }
            } else if let (Some(nx), Some(ny)) = (ev.target_norm_x(), ev.target_norm_y()) {
                Some((nx, ny))
            } else {
                None
            };
            if let Some((nx, ny)) = norm {
                let r = ((ny.clamp(0.0, 0.9999)) * row_count as f32).floor() as usize;
                let raw_c = ((nx.clamp(0.0, 0.9999)) * col_count as f32).floor() as usize;
                let c = if is_rtl { col_count - 1 - raw_c } else { raw_c };
                let act = grid.update(|s| s.drag_paint_to(r, c));
                if matches!(act, CellPaintAction::Painted { changed, .. } if changed > 0)
                    && let Some(cb) = on_change
                {
                    let _ = cb.try_call(grid.cells());
                }
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            if active_pointer.peek() == Some(cx.event().pointer_id()) {
                let _ = active_pointer.try_set(None);
                let _ = cx.release_pointer_capture(cx.current_target());
                grid.update(CellPaintGridState::end_paint);
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            if active_pointer.peek() == Some(cx.event().pointer_id()) {
                let _ = active_pointer.try_set(None);
                let _ = cx.release_pointer_capture(cx.current_target());
                grid.update(CellPaintGridState::end_paint);
            }
        })
        .style(move || {
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(2.0)
                .width_pct(100.0)
        });

    // Body rows.
    for r in 0..row_count {
        let mut row_node = Node::new()
            .aria(AriaProps::new().role(AriaRole::Row))
            .style(move || {
                let is_rtl = use_is_rtl(dir_copy.get());
                TypedStyle::new()
                    .flex_direction(if is_rtl {
                        FlexDirection::RowReverse
                    } else {
                        FlexDirection::Row
                    })
                    .gap(2.0)
                    .width_pct(100.0)
            });

        if !row_hdrs.is_empty() {
            let rl = row_hdrs.get(r).cloned().unwrap_or_default();
            let row_hdr_node = Node::new()
                .aria(AriaProps::new().role(AriaRole::RowHeader).label(rl.clone()))
                .style(move || {
                    let t = use_theme();
                    let unified =
                        row_hdr_widths.with(|ws| ws.iter().copied().fold(0.0f32, f32::max));
                    TypedStyle::new()
                        .min_width_px(unified.max(t.scaled_control_px(64.0)))
                        .flex_shrink(0.0)
                        .justify_content(FlexJustify::FlexStart)
                        .align_items(FlexAlign::Center)
                })
                .child(
                    Node::new()
                        .test_id(format!("cell-paint-row-hdr-{r}"))
                        .on_layout(move |cx| {
                            let w = cx.event().width();
                            if w > 0.0 {
                                row_hdr_widths.with_mut(|ws| {
                                    if let Some(slot) = ws.get_mut(r)
                                        && (*slot - w).abs() > 0.5
                                    {
                                        *slot = w;
                                    }
                                });
                            }
                        })
                        .child(Text(rl).style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .color(t.text.secondary)
                                .font_size(t.typography.caption.size)
                                .line_height_ratio(t.typography.caption.line_height)
                                .font_weight(500)
                        })),
                );
            row_node = row_node.child(row_hdr_node);
        }

        for c in 0..col_count {
            let coord = CellPaintCoord::new(r, c);
            let cell_aria = OptTextProp::Derived(Box::new(move || {
                let (val, b_lbl) = grid.with_state(|s| {
                    let v = s.get(r, c).unwrap_or(0);
                    let lbl = s.brush(v).map_or("Empty", |b| b.label.as_str()).to_owned();
                    (v, lbl)
                });
                Some(Cow::Owned(format!(
                    "Row {} Column {}: {b_lbl} ({val})",
                    r + 1,
                    c + 1
                )))
            }));

            let cell_dom_id = format!("{inst_id}-cell-{r}-{c}");
            let mut cell = Node::new()
                .debug_id(cell_dom_id)
                .test_id(format!("cell-paint-{r}-{c}"))
                .data_slot("cell-paint-cell")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::GridCell)
                        .label(cell_aria)
                        .selected(move || {
                            let sel = grid
                                .with_state(|s| s.selection.is_some_and(|rng| rng.contains(r, c)));
                            Some(if sel {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(false))
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    let ev = cx.event();
                    if ev.pointer_button() != 0 || active_pointer.peek().is_some() {
                        return;
                    }
                    let act = grid.update(|s| s.begin_paint(r, c));
                    if matches!(act, CellPaintAction::Painted { .. })
                        && let Some(cb) = on_change
                    {
                        let _ = cb.try_call(grid.cells());
                    }
                })
                .on_pointer(InteractionEvent::PointerEnter, move |cx| {
                    if active_pointer.peek() != Some(cx.event().pointer_id()) {
                        return;
                    }
                    let act = grid.update(|s| s.drag_paint_to(r, c));
                    if matches!(act, CellPaintAction::Painted { changed, .. } if changed > 0)
                        && let Some(cb) = on_change
                    {
                        let _ = cb.try_call(grid.cells());
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let (tone, in_sel, is_focus) = grid.with_state(|s| {
                        let v = s.get(r, c).unwrap_or(0);
                        let tone = s.brush(v).map_or(CellPaintTone::Empty, |b| b.tone);
                        let in_sel = s.selection.is_some_and(|rng| rng.contains(r, c));
                        let is_focus = s.selection.is_some_and(|rng| rng.focus == coord);
                        (tone, in_sel, is_focus)
                    });
                    let (bg, border) = tone.colors(&t);
                    let eff_border = if is_focus || in_sel {
                        t.border.focus
                    } else {
                        border
                    };
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(t.scaled_control_px(28.0))
                        .min_height_px(t.scaled_control_px(28.0))
                        .radius(t.radius.sm)
                        .bg(bg)
                        .border(1.0, eff_border)
                        .outline(if is_focus { 2.0 } else { 0.0 }, t.border.focus)
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center)
                });

            if let Some(custom) = render_cell {
                let cell_view = Match::new(
                    move || {
                        grid.with_state(|s| {
                            (
                                s.get(r, c).unwrap_or(0),
                                s.selection.is_some_and(|rng| rng.contains(r, c)),
                                s.selection.is_some_and(|rng| rng.focus == coord),
                            )
                        })
                    },
                    move |&(value, selected, focused)| {
                        custom
                            .try_render(CellPaintRenderContext {
                                coord,
                                value,
                                selected,
                                focused,
                            })
                            .unwrap_or_else(|| Node::new().into_any_view())
                    },
                );
                cell = cell.child(cell_view);
            }
            row_node = row_node.child(cell);
        }
        cells_body = cells_body.child(row_node);
    }
    matrix = matrix.child(cells_body);

    let live_region = Node::new()
        .data_slot("cell-paint-live-region")
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Polite),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .color(t.text.tertiary)
                .font_size(t.typography.caption.size)
                .line_height_ratio(t.typography.caption.line_height)
        })
        .child(Text(move || {
            grid.with_state(|s| s.last_announcement.clone())
        }));

    Node::new()
        .test_id(test_id)
        .data_slot("cell-paint-grid")
        .with(with)
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .width_pct(100.0)
                .min_width_px(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(palette_bar)
        .child(matrix)
        .child(live_region)
}
