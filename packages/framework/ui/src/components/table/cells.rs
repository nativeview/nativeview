//! Semantic table header and data cell components ([`TableHeaderCell`], [`TableCell`]).

use nativeview_accessibility::TableSortDirection;
use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, component,
};

#[cfg(feature = "button")]
use crate::components::actions::Pressable;
#[cfg(not(feature = "button"))]
use crate::components::interactive::InteractionProps;
use crate::recipes::{TableRecipeProps, merge_slot_and_class};
use crate::theme::use_theme;

#[cfg(feature = "web-html")]
use crate::components::table::styles::{HtmlTableCellSpec, push_html_table_cell_mod};
use crate::components::table::styles::{
    TableAlign, TableHeaderScope, TableSemanticsSpec, TableTag, base_cell_style,
    push_numeric_data_mod, push_table_semantics_mod, push_tag_mod, sort_button_style, sort_glyph,
};
use crate::parts::{resolve_table_recipe, use_table_context, use_table_slots};

/// Semantic table header cell (`<th scope="...">` on Web, AccessKit `ColumnHeader` / `RowHeader`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TableHeaderCell(
    #[prop(default)] scope: Prop<TableHeaderScope>,
    #[prop(default)] align: Prop<TableAlign>,
    #[prop(default)] sort: OptProp<TableSortDirection>,
    #[prop(optional, strip_option, into)] on_sort: Option<Callback<()>>,
    #[prop(default)] row_index: OptProp<u32>,
    #[prop(default)] col_index: OptProp<u32>,
    #[prop(default)] col_span: OptProp<u16>,
    #[prop(default)] row_span: OptProp<u16>,
    #[prop(default)] headers: OptTextProp,
    #[prop(default)] abbr: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    let scope = scope.into_copy();
    let align = align.into_copy();
    let sort = sort.into_copy();
    let row_index = row_index.into_copy();
    let col_index = col_index.into_copy();
    let col_span = col_span.into_copy();
    let row_span = row_span.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_header_cell = use_table_slots().header_cell;

    let mut mods = ModifierList::new();
    push_tag_mod(&mut mods, TableTag::Th);
    #[cfg(feature = "web-html")]
    {
        let headers = headers.into_copy();
        let abbr = abbr.into_copy();
        push_html_table_cell_mod(
            &mut mods,
            Prop::Derived(Box::new(move || {
                HtmlTableCellSpec::new(
                    Some(scope.get()),
                    col_span.get(),
                    row_span.get(),
                    headers.get().map(std::borrow::Cow::into_owned),
                    abbr.get().map(std::borrow::Cow::into_owned),
                )
            })),
        );
    }
    #[cfg(not(feature = "web-html"))]
    let _ = (headers, abbr);

    push_table_semantics_mod(
        &mut mods,
        Prop::Derived(Box::new(move || TableSemanticsSpec {
            row_index: row_index.get().unwrap_or(0),
            col_index: col_index.get().unwrap_or(0),
            row_span: row_span.get().unwrap_or(0),
            col_span: col_span.get().unwrap_or(0),
            sort: sort.get(),
            ..Default::default()
        })),
    );
    mods.extend_list(with);

    let cell_style = move || {
        let theme = use_theme();
        let ctx = use_table_context();
        let cur_scope = scope.get();
        let cur_align = align.get();
        let cur_col_span = col_span.get();
        let (pad_x, pad_y) = if ctx.dense { (10.0, 5.0) } else { (12.0, 9.0) };
        let mut style = base_cell_style(cur_align, cur_col_span, pad_x, pad_y, theme.border.subtle)
            .font_size(theme.typography.ui.size)
            .font_weight(600)
            .line_height_ratio(theme.typography.ui.line_height)
            .color(theme.text.primary);
        if ctx.sticky_header
            && matches!(
                cur_scope,
                TableHeaderScope::Col | TableHeaderScope::ColGroup
            )
        {
            style = style
                .bg(theme.surface.subtle)
                .position_sticky()
                .inset_top_px(0.0)
                .z_index(1);
        }
        nv_style.with(|extra| style.merge_opt(extra.as_ref()))
    };

    let inner: AnyView = if let Some(handler) = on_sort {
        let mut btn_mods = ModifierList::new();
        push_tag_mod(&mut btn_mods, TableTag::Button);

        let glyph = Text(move || sort_glyph(sort.get()))
            .with(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                let glyph_color = match sort.get() {
                    Some(TableSortDirection::Ascending | TableSortDirection::Descending) => {
                        theme.status.accent.text
                    }
                    _ => theme.text.tertiary,
                };
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .color(glyph_color)
            });

        #[cfg(feature = "button")]
        {
            AnyView::new(
                Pressable::builder()
                    .button_type("button")
                    .with(btn_mods)
                    .nv_style(nativeview_view::OptProp::Derived(Box::new(move || {
                        let theme = use_theme();
                        Some(sort_button_style(&theme, align.get()))
                    })))
                    .on_press(handler)
                    .children((children, glyph))
                    .build(),
            )
        }
        #[cfg(not(feature = "button"))]
        {
            AnyView::new(
                Node::new()
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .with(InteractionProps::new().focusable(true))
                    .with(btn_mods)
                    .style(move || {
                        let theme = use_theme();
                        sort_button_style(&theme, align.get())
                    })
                    .on_press(move |_| {
                        let _ = handler.try_call(());
                    })
                    .on_key(nativeview_abi::InteractionEvent::KeyDown, move |cx| {
                        if crate::components::actions::is_activation_key(cx.event()) {
                            cx.stop_propagation();
                            let _ = handler.try_call(());
                        }
                    })
                    .child((children, glyph)),
            )
        }
    } else {
        children
    };

    Node::new()
        .test_id(test_id)
        .data_slot("table-header-cell")
        .with(AriaProps::new().role(move || {
            Some(match scope.get() {
                TableHeaderScope::Col | TableHeaderScope::ColGroup => AriaRole::ColumnHeader,
                TableHeaderScope::Row | TableHeaderScope::RowGroup => AriaRole::RowHeader,
            })
        }))
        .with(mods)
        .class(move || {
            let props = TableRecipeProps {
                dense: use_table_context().dense,
                ..TableRecipeProps::default()
            };
            merge_slot_and_class(
                resolve_table_recipe(&props).header_cell,
                slot_header_cell.clone(),
                class_copy.get(),
            )
        })
        .style(cell_style)
        .child(inner)
}

/// Semantic table data cell (`<td>` on Web, AccessKit `Role::Cell` on native).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TableCell(
    #[prop(default)] align: OptProp<TableAlign>,
    #[prop(default)] row_index: OptProp<u32>,
    #[prop(default)] col_index: OptProp<u32>,
    #[prop(default)] col_span: OptProp<u16>,
    #[prop(default)] row_span: OptProp<u16>,
    #[prop(default)] headers: OptTextProp,
    #[prop(default)] numeric: Prop<bool>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    let align = align.into_copy();
    let row_index = row_index.into_copy();
    let col_index = col_index.into_copy();
    let col_span = col_span.into_copy();
    let row_span = row_span.into_copy();
    let numeric = numeric.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_cell = use_table_slots().cell;

    let mut mods = ModifierList::new();
    push_tag_mod(&mut mods, TableTag::Td);
    #[cfg(feature = "web-html")]
    {
        let headers = headers.into_copy();
        push_html_table_cell_mod(
            &mut mods,
            Prop::Derived(Box::new(move || {
                HtmlTableCellSpec::new(
                    None,
                    col_span.get(),
                    row_span.get(),
                    headers.get().map(std::borrow::Cow::into_owned),
                    None,
                )
            })),
        );
    }
    #[cfg(not(feature = "web-html"))]
    let _ = headers;

    push_table_semantics_mod(
        &mut mods,
        Prop::Derived(Box::new(move || TableSemanticsSpec {
            row_index: row_index.get().unwrap_or(0),
            col_index: col_index.get().unwrap_or(0),
            row_span: row_span.get().unwrap_or(0),
            col_span: col_span.get().unwrap_or(0),
            ..Default::default()
        })),
    );
    push_numeric_data_mod(&mut mods, Prop::Derived(Box::new(move || numeric.get())));
    mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .data_slot("table-cell")
        .with(AriaProps::new().role(AriaRole::Cell))
        .with(mods)
        .class(move || {
            let props = TableRecipeProps {
                dense: use_table_context().dense,
                ..TableRecipeProps::default()
            };
            merge_slot_and_class(
                resolve_table_recipe(&props).cell,
                slot_cell.clone(),
                class_copy.get(),
            )
        })
        .style(move || {
            let theme = use_theme();
            let ctx = use_table_context();
            let is_num = numeric.get();
            let resolved_align = align.get().unwrap_or(if is_num {
                TableAlign::Right
            } else {
                TableAlign::Left
            });
            let (pad_x, pad_y) = if ctx.dense { (10.0, 4.0) } else { (12.0, 8.0) };
            let base = base_cell_style(
                resolved_align,
                col_span.get(),
                pad_x,
                pad_y,
                theme.border.subtle,
            )
            .font_size(theme.typography.ui.size)
            .line_height_ratio(theme.typography.ui.line_height)
            .color(theme.text.primary);
            nv_style.with(|extra| base.merge_opt(extra.as_ref()))
        })
        .child(children)
}
