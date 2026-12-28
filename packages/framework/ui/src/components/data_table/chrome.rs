//! Composable themed chrome parts for [`crate::components::data_table::DataTable`]:
//! - [`DataTableBulkActionBar`]: sticky bulk-action bar shown when rows are selected.
//! - [`DataTableColumnControls`]: column visibility toggles + auto-hidden indicator.
//! - [`DataTableFacetBar`]: live disjunctive faceted filter pills with incremental counts.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, FlexWrap};
use nativeview_view::{AriaProps, ChildrenFn, For, Node, OptTextProp, Show, Text, View, component};

use crate::components::actions::is_activation_key;
use crate::components::data_table::handle::{DataTableAction, DataTableHandle};
use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::theme::use_theme;

/// Composable sticky bulk-action bar appearing automatically whenever one or more rows are
/// selected in `table`. Uses a reusable [`ChildrenFn`] factory so repeated `Select -> Clear ->
/// Select` cycles always remount bulk actions cleanly.
#[component]
pub fn DataTableBulkActionBar(
    /// Bound table controller.
    table: DataTableHandle,
    /// Optional action notification callback.
    #[prop(optional, strip_option, into)]
    on_action: Option<Callback<DataTableAction>>,
    /// Optional `test_id`.
    #[prop(default)]
    test_id: OptTextProp,
    /// Reusable factory rendering bulk action buttons beside the selection count.
    children: ChildrenFn,
) -> impl View {
    let tid_opt = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);

    Show::new(
        move || {
            let _ = table.selection_rev_signal().get();
            table.selected_count() > 0
        },
        move || {
            let clear_selection = move || {
                if table.clear_selection()
                    && let Some(cb) = on_action
                {
                    let _ = cb.try_call(DataTableAction::RowSelectionChanged { selected_count: 0 });
                }
            };

            let mut bar = Node::new()
                .data_slot("data-table-bulk-bar")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Region)
                        .label("Bulk row actions"),
                )
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .position_sticky()
                        .inset_bottom_px(0.0)
                        .z_index(4)
                        .width_pct(100.0)
                        .min_height_px(theme.scaled_control_px(40.0))
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(theme.spacing.sm)
                        .padding_xy(theme.spacing.md, theme.spacing.xs)
                        .background(theme.status.accent.subtle)
                        .border_top_width(1.0)
                        .border_top_color(theme.status.accent.border)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(theme.spacing.sm)
                        })
                        .child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.label.size)
                                        .font_weight(600)
                                        .color(theme.status.accent.text)
                                })
                                .child(Text(move || {
                                    let _ = table.selection_rev_signal().get();
                                    let n = table.selected_count();
                                    if n == 1 {
                                        "1 row selected".to_owned()
                                    } else {
                                        format!("{n} rows selected")
                                    }
                                })),
                        )
                        .child(
                            Node::new()
                                .data_slot("data-table-bulk-clear")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label("Clear selection"),
                                )
                                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                                .on_press(move |_| clear_selection())
                                .on_key(InteractionEvent::KeyDown, move |cx| {
                                    if is_activation_key(cx.event()) {
                                        cx.prevent_default();
                                        cx.stop_propagation();
                                        clear_selection();
                                    }
                                })
                                .style(move || {
                                    let theme = use_theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                            .radius(theme.radius.sm)
                                            .background(theme.surface.base)
                                            .border(1.0, theme.border.default)
                                            .font_size(theme.typography.caption.size)
                                            .font_weight(500)
                                            .color(theme.text.primary)
                                            .cursor(CursorKind::Pointer),
                                        &theme,
                                        theme.surface.base,
                                        false,
                                    )
                                })
                                .child(Text("Clear")),
                        ),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(theme.spacing.xs)
                        })
                        .child(children.call()),
                );
            if let Some(ref tid) = tid_opt {
                bar = bar.test_id(tid.clone());
            }
            bar
        },
    )
}

/// Accessible column visibility toggle bar displaying each column's state and any container-width
/// auto-hidden indicators.
#[component]
pub fn DataTableColumnControls(
    /// Bound table controller.
    table: DataTableHandle,
    /// Optional action callback.
    #[prop(optional, strip_option, into)]
    on_action: Option<Callback<DataTableAction>>,
    /// Optional `test_id`.
    #[prop(default)]
    test_id: OptTextProp,
) -> impl View {
    let items = For::new(
        move || {
            let _ = table.columns_rev_signal().get();
            table
                .all_columns()
                .into_iter()
                .enumerate()
                .collect::<Vec<_>>()
        },
        |(idx, _)| *idx,
        move |entry| {
            let (spec_idx, spec) = entry.get();
            let col_id = spec.id.clone();
            let col_title = spec.title.clone();
            let hideable = spec.hideable;
            let toggle = {
                let col_id = col_id.clone();
                move || {
                    if table.toggle_column_visible(&col_id)
                        && let Some(cb) = on_action
                    {
                        let visible = !table.is_column_user_hidden(spec_idx);
                        let _ = cb.try_call(DataTableAction::ColumnVisibilityChanged {
                            col_id: col_id.clone(),
                            visible,
                        });
                    }
                }
            };
            let toggle_key = toggle.clone();

            Node::new()
                .data_slot("data-table-col-toggle")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Checkbox)
                        .label(format!("Toggle {col_title} column"))
                        .checked(move || {
                            let _ = table.columns_rev_signal().get();
                            Some(if table.is_column_user_hidden(spec_idx) {
                                AriaTriState::False
                            } else {
                                AriaTriState::True
                            })
                        }),
                )
                .with(
                    InteractionProps::new()
                        .focusable(hideable)
                        .disabled(!hideable)
                        .tab_index(0i16),
                )
                .on_press(move |_| toggle())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.prevent_default();
                        cx.stop_propagation();
                        toggle_key();
                    }
                })
                .style(move || {
                    let _ = table.columns_rev_signal().get();
                    let theme = use_theme();
                    let focus = theme.border.focus;
                    let hidden = table.is_column_user_hidden(spec_idx);
                    let auto_hidden = table.is_column_auto_hidden(spec_idx);
                    let (bg, fg, border) = if hidden {
                        (
                            theme.surface.sunken,
                            theme.text.tertiary,
                            theme.border.subtle,
                        )
                    } else if auto_hidden {
                        (
                            theme.status.warning.subtle,
                            theme.status.warning.text,
                            theme.status.warning.border,
                        )
                    } else {
                        (theme.surface.base, theme.text.primary, theme.border.default)
                    };
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(4.0)
                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                        .radius(theme.radius.sm)
                        .background(bg)
                        .border(1.0, border)
                        .font_size(theme.typography.caption.size)
                        .color(fg)
                        .cursor(if hideable {
                            CursorKind::Pointer
                        } else {
                            CursorKind::NotAllowed
                        })
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
                })
                .child(Text(move || {
                    let _ = table.columns_rev_signal().get();
                    if table.is_column_auto_hidden(spec_idx) {
                        format!("{col_title} (narrow)")
                    } else {
                        col_title.clone()
                    }
                }))
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("data-table-column-controls")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label("Column visibility"),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.xs)
                .padding_xy(theme.spacing.sm, theme.spacing.xs)
                .background(theme.surface.subtle)
                .border_bottom_width(1.0)
                .border_bottom_color(theme.border.subtle)
        })
        .child(items)
}

/// Live disjunctive faceted filter bar displaying each facet's options alongside real-time
/// incremental counts computed without quadratic rescans.
#[component]
pub fn DataTableFacetBar(
    /// Bound table controller with an attached [`nativeview_primitives::data_table::FacetFilterEngine`].
    table: DataTableHandle,
    /// Optional action callback.
    #[prop(optional, strip_option, into)]
    on_action: Option<Callback<DataTableAction>>,
    /// Optional `test_id`.
    #[prop(default)]
    test_id: OptTextProp,
) -> impl View {
    let tid_opt = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);

    Show::new(
        move || {
            let _ = table.facet_rev_signal().get();
            table.has_facets()
        },
        move || {
            let facet_groups = For::new(
                move || {
                    let _ = table.facet_rev_signal().get();
                    table
                        .facet_defs()
                        .into_iter()
                        .enumerate()
                        .collect::<Vec<_>>()
                },
                |(f_idx, _)| *f_idx,
                move |f_sig| {
                    let (facet_idx, def) = f_sig.get();
                    let label = def.label.clone();
                    let options = def.options.clone();
                    let chips = For::new(
                        move || options.clone().into_iter().enumerate().collect::<Vec<_>>(),
                        |(v_idx, _)| *v_idx,
                        move |v_sig| {
                            let (value_id, opt_label) = v_sig.get();
                            let opt_aria = opt_label.clone();
                            let toggle = move || {
                                if let Some(selected) = table.toggle_facet(facet_idx, value_id)
                                    && let Some(cb) = on_action
                                {
                                    let _ = cb.try_call(DataTableAction::FacetChanged {
                                        facet_idx,
                                        value_id,
                                        selected,
                                    });
                                }
                            };
                            Node::new()
                                .data_slot("data-table-facet-chip")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label(opt_aria)
                                        .pressed(move || {
                                            let _ = table.facet_rev_signal().get();
                                            Some(if table.is_facet_selected(facet_idx, value_id) {
                                                AriaTriState::True
                                            } else {
                                                AriaTriState::False
                                            })
                                        }),
                                )
                                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                                .on_press(move |_| toggle())
                                .on_key(InteractionEvent::KeyDown, move |cx| {
                                    if is_activation_key(cx.event()) {
                                        cx.prevent_default();
                                        cx.stop_propagation();
                                        toggle();
                                    }
                                })
                                .style(move || {
                                    let _ = table.facet_rev_signal().get();
                                    let theme = use_theme();
                                    let focus = theme.border.focus;
                                    let active = table.is_facet_selected(facet_idx, value_id);
                                    let (bg, fg, border) = if active {
                                        (
                                            theme.status.accent.subtle,
                                            theme.status.accent.text,
                                            theme.status.accent.border,
                                        )
                                    } else {
                                        (
                                            theme.surface.base,
                                            theme.text.primary,
                                            theme.border.default,
                                        )
                                    };
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(4.0)
                                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                        .radius(theme.radius.full)
                                        .background(bg)
                                        .border(1.0, border)
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(if active { 600 } else { 400 })
                                        .color(fg)
                                        .cursor(CursorKind::Pointer)
                                        .on_focus_visible_with(|p| {
                                            p.outline(2.0, focus).outline_offset(2.0)
                                        })
                                })
                                .child(Text(move || {
                                    let _ = table.facet_rev_signal().get();
                                    let count = table.facet_count_of(facet_idx, value_id);
                                    format!("{opt_label} ({count})")
                                }))
                        },
                    );

                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(theme.spacing.xs)
                        })
                        .child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(600)
                                        .color(theme.text.secondary)
                                })
                                .child(Text(label)),
                        )
                        .child(chips)
                },
            );

            let mut bar = Node::new()
                .data_slot("data-table-facet-bar")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Region)
                        .label("Facet filters"),
                )
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.md)
                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                        .background(theme.surface.subtle)
                        .border_bottom_width(1.0)
                        .border_bottom_color(theme.border.subtle)
                })
                .child(facet_groups);
            if let Some(ref tid) = tid_opt {
                bar = bar.test_id(tid.clone());
            }
            bar
        },
    )
}
