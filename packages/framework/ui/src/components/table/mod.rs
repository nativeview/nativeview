//! Semantic cross-platform data table components: [`Table`], [`TableHead`], [`TableBody`],
//! [`TableFoot`], [`TableRow`], [`TableHeaderCell`], and [`TableCell`].
//!
//! Emits genuine HTML5 `<table>`/`<caption>`/`<thead>`/`<tbody>`/`<tfoot>`/`<tr>`/`<th>`/`<td>`
//! with `HtmlTableCell` (`scope`, `colspan`, `rowspan`, `headers`, `abbr`) on Web while preserving
//! native CSS table layout (`display: table / table-row / table-cell`, `width: auto`), and pairs
//! every table/row/cell with sparse [`nativeview_accessibility::TableSemantics`] + WAI-ARIA roles for
//! full AccessKit and Skia/Taffy layout parity.

pub mod cells;
pub mod styles;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{
    Callback, LocalSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, Scroll, ScrollAxes};
use nativeview_tables::{CursorKind, StylePatchExt};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, Show, Text,
    WhenTableModifier, component,
};

use crate::components::interactive::{InteractionProps, active_bg, hover_bg};
use crate::recipes::{
    TableRecipe, TableRecipeProps, TableSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::{composite, use_theme};

pub use cells::{TableCell, TableHeaderCell};
pub use styles::{TableAlign, TableHeaderScope};

use styles::{
    TableSemanticsSpec, TableTag, push_table_semantics_mod, push_tag_mod, table_scroll_style,
    table_wrapper_style,
};

/// Shared reactive layout context provided by [`Table`] to its section, row, and cell descendants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TableContext {
    /// Compact row/cell padding mode.
    pub dense: bool,
    /// Alternating body row striping.
    pub striped: bool,
    /// Sticky header positioning mode.
    pub sticky_header: bool,
}

/// Active table section provided by [`TableHead`], [`TableBody`], and [`TableFoot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableSectionKind {
    /// Table header section (`<thead>`).
    Head,
    /// Table body section (`<tbody>`).
    #[default]
    Body,
    /// Table footer section (`<tfoot>`).
    Foot,
}

/// Reads the enclosing [`Table`]'s reactive [`TableContext`].
pub fn use_table_context() -> TableContext {
    try_use_context::<LocalSignal<TableContext>>().map_or_default(LocalSignal::get)
}

/// Reads the enclosing [`Table`]'s slot overrides.
pub fn use_table_slots() -> TableSlots {
    try_use_context::<TableSlots>().unwrap_or_default()
}

/// Resolves [`TableRecipe`] through the active [`crate::RecipeTheme`] if mounted.
pub fn resolve_table_recipe(props: &TableRecipeProps) -> TableSlots {
    match try_use_recipe_theme() {
        Some(sig) => sig.with(|rt| rt.resolve_table(props)),
        None => TableRecipe.resolve_slots(props),
    }
}

/// Root semantic table container (`<table>` on Web, AccessKit `Role::Table` on native) wrapped in
/// a rounded border container (horizontally scrollable unless `sticky_header` is enabled: a native
/// horizontal scroll container on every host, which a sticky header must not get between it and
/// the page scroller).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Table(
    #[prop(default)] caption: OptTextProp,
    #[prop(default)] dense: Prop<bool>,
    #[prop(default)] striped: Prop<bool>,
    #[prop(default)] sticky_header: Prop<bool>,
    /// Soft fading scroll-edge width (in logical px) on the inner horizontal scroll viewport.
    /// No-op when `sticky_header` is `true` because sticky headers disable the horizontal scroll
    /// container so `<thead>`/`<th>` can stick against the enclosing scrollport.
    #[prop(default = 0.0)] fading_edge_length: Prop<f32>,
    #[prop(default)] row_count: OptProp<u32>,
    #[prop(default)] col_count: OptProp<u32>,
    #[prop(default)] aria_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: TableSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] wrapper_test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    let caption = caption.into_copy();
    let dense = dense.into_copy();
    let striped = striped.into_copy();
    let sticky_header = sticky_header.into_copy();
    let fade_copy = fading_edge_length.into_copy();
    let row_count = row_count.into_copy();
    let col_count = col_count.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_wrapper = slots.wrapper.clone();
    let slot_table = slots.table.clone();
    let slot_caption = slots.caption.clone();
    provide_context(slots);

    let ctx_sig = LocalSignal::new(untrack(|| TableContext {
        dense: dense.get(),
        striped: striped.get(),
        sticky_header: sticky_header.get(),
    }));
    provide_context(ctx_sig);

    create_effect(move || {
        let next = TableContext {
            dense: dense.get(),
            striped: striped.get(),
            sticky_header: sticky_header.get(),
        };
        if untrack(|| ctx_sig.get()) != next {
            ctx_sig.set(next);
        }
    });

    let mut table_mods = ModifierList::new();
    push_tag_mod(&mut table_mods, TableTag::Table);
    push_table_semantics_mod(
        &mut table_mods,
        Prop::Derived(Box::new(move || TableSemanticsSpec {
            row_count: row_count.get().unwrap_or(0),
            col_count: col_count.get().unwrap_or(0),
            ..Default::default()
        })),
    );
    table_mods.extend_list(with);

    // On Web with `web-html`, native `<caption>` names the `<table>` directly; avoid duplicating it
    // into `aria-label`. Without `web-html`, fall back to `caption` as `accessibility_label`.
    #[cfg(feature = "web-html")]
    let effective_label = aria_label;
    #[cfg(not(feature = "web-html"))]
    let effective_label = {
        let aria_label = aria_label.into_copy();
        OptTextProp::Derived(Box::new(move || aria_label.get().or_else(|| caption.get())))
    };

    let caption_view = Show::new(
        move || caption.with(Option::is_some),
        move || {
            let mut cap_mods = ModifierList::new();
            push_tag_mod(&mut cap_mods, TableTag::Caption);
            let scap = slot_caption.clone();
            Node::new()
                .data_slot("table-caption")
                .with(cap_mods)
                .class(move || {
                    let props = TableRecipeProps {
                        dense: dense.get(),
                        ..TableRecipeProps::default()
                    };
                    resolve_table_recipe(&props).caption.merge(scap.clone())
                })
                .child(Text(move || caption.get().unwrap_or_default()))
        },
    );

    // Outer `table-wrapper` keeps rounded borders and background unmasked; inner `table-scroll`
    // owns horizontal scrolling and any fading-edge mask (disabled when `sticky_header` is true).
    Node::new()
        .test_id(wrapper_test_id)
        .data_slot("table-wrapper")
        .class(move || {
            let props = TableRecipeProps {
                dense: dense.get(),
                ..TableRecipeProps::default()
            };
            resolve_table_recipe(&props)
                .wrapper
                .merge(slot_wrapper.clone())
        })
        .style(move || {
            let theme = use_theme();
            table_wrapper_style(&theme, sticky_header.get())
        })
        .child(
            Node::new()
                .data_slot("table-scroll")
                .style(move || table_scroll_style(sticky_header.get()))
                // `overflow-x: auto` alone scrolls on Web and Skia; retained native views (UIKit,
                // AppKit, Android, GTK, …) realize a scroll view only for a `Scroll` row.
                .with(WhenTableModifier::<Scroll, _, _>::new(
                    move || !sticky_header.get(),
                    move || {
                        ScrollProps::new()
                            .axes(ScrollAxes::Horizontal)
                            .fading_edge_length(Prop::Derived(Box::new(move || {
                                let v = fade_copy.get();
                                if v.is_finite() { v.max(0.0) } else { 0.0 }
                            })))
                    },
                ))
                .child(
                    Node::new()
                        .test_id(test_id)
                        .data_slot("table")
                        .with(
                            AriaProps::new()
                                .role(AriaRole::Table)
                                .label(effective_label),
                        )
                        .with(table_mods)
                        .class(move || {
                            let props = TableRecipeProps {
                                dense: dense.get(),
                                ..TableRecipeProps::default()
                            };
                            merge_slot_and_class(
                                resolve_table_recipe(&props).table,
                                slot_table.clone(),
                                class_copy.get(),
                            )
                        })
                        .style(move || {
                            let base = TypedStyle::new().width_pct(100.0);
                            nv_style.with(|extra| base.merge_opt(extra.as_ref()))
                        })
                        .child((caption_view, children)),
                ),
        )
}

/// Semantic table header section (`<thead>` on Web).
#[component]
pub fn TableHead(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    provide_context(TableSectionKind::Head);
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_head = use_table_slots().head;
    let mut mods = ModifierList::new();
    push_tag_mod(&mut mods, TableTag::Thead);
    mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .data_slot("table-head")
        .with(mods)
        .class(move || {
            let props = TableRecipeProps {
                dense: use_table_context().dense,
                ..TableRecipeProps::default()
            };
            merge_slot_and_class(
                resolve_table_recipe(&props).head,
                slot_head.clone(),
                class_copy.get(),
            )
        })
        .style(move || {
            let ctx = use_table_context();
            let mut style = TypedStyle::new();
            if ctx.sticky_header {
                style = style.position_sticky().inset_top_px(0.0).z_index(1);
            }
            nv_style.with(|extra| style.merge_opt(extra.as_ref()))
        })
        .child(children)
}

/// Semantic table body section (`<tbody>` on Web).
#[component]
pub fn TableBody(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    provide_context(TableSectionKind::Body);
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_body = use_table_slots().body;
    let mut mods = ModifierList::new();
    push_tag_mod(&mut mods, TableTag::Tbody);
    mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .data_slot("table-body")
        .with(mods)
        .class(move || {
            let props = TableRecipeProps {
                dense: use_table_context().dense,
                ..TableRecipeProps::default()
            };
            merge_slot_and_class(
                resolve_table_recipe(&props).body,
                slot_body.clone(),
                class_copy.get(),
            )
        })
        .style(move || nv_style.with(|extra| TypedStyle::new().merge_opt(extra.as_ref())))
        .child(children)
}

/// Semantic table footer section (`<tfoot>` on Web).
#[component]
pub fn TableFoot(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    provide_context(TableSectionKind::Foot);
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_foot = use_table_slots().foot;
    let mut mods = ModifierList::new();
    push_tag_mod(&mut mods, TableTag::Tfoot);
    mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .data_slot("table-foot")
        .with(mods)
        .class(move || {
            let props = TableRecipeProps {
                dense: use_table_context().dense,
                ..TableRecipeProps::default()
            };
            merge_slot_and_class(
                resolve_table_recipe(&props).foot,
                slot_foot.clone(),
                class_copy.get(),
            )
        })
        .style(move || nv_style.with(|extra| TypedStyle::new().merge_opt(extra.as_ref())))
        .child(children)
}

/// Semantic table row (`<tr>` on Web, AccessKit `Role::Row` on native).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TableRow(
    #[prop(default)] row_index: OptProp<u32>,
    #[prop(default)] even: OptProp<bool>,
    #[prop(default)] selected: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl nativeview_view::View {
    let section = try_use_context::<TableSectionKind>().unwrap_or_default();
    let row_index = row_index.into_copy();
    let even = even.into_copy();
    let selected = selected.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let slot_row = use_table_slots().row;

    let mut mods = ModifierList::new();
    push_tag_mod(&mut mods, TableTag::Tr);
    push_table_semantics_mod(
        &mut mods,
        Prop::Derived(Box::new(move || TableSemanticsSpec {
            row_index: row_index.get().unwrap_or(0),
            ..Default::default()
        })),
    );
    mods.extend_list(with);

    let has_press = on_press.is_some();
    let row_style = move || {
        let theme = use_theme();
        let ctx = use_table_context();
        let cur_selected = selected.get();
        let cur_row_index = row_index.get();
        let cur_even = even.get();

        // Only `TableBody` rows are striped (never `TableHead` or `TableFoot`). Callers may pass
        // `even` explicitly (e.g. headerless tables); otherwise 1-based `row_index` stripes
        // alternating body rows (header = 1, body = 2, 3, ... -> odd > 1).
        let is_striped_row = ctx.striped
            && section == TableSectionKind::Body
            && cur_even.unwrap_or_else(|| cur_row_index.is_some_and(|i| i > 1 && i % 2 == 1));
        let base_bg = if cur_selected {
            composite(theme.state.selected, theme.surface.base)
        } else if is_striped_row {
            theme.surface.canvas
        } else {
            ColorRgba::TRANSPARENT
        };

        // Reserve a 1px transparent border on every row (matching interactive focus-visible ring
        // geometry without drawing double borders around cells on Skia/Taffy).
        let mut style = TypedStyle::new()
            .flex_row()
            .border(1.0, ColorRgba::TRANSPARENT)
            .margin_top(-1.0);
        if base_bg.a > 0 {
            style = style.bg(base_bg);
        }
        if has_press {
            let hover = hover_bg(&theme, base_bg);
            let active = active_bg(&theme, base_bg);
            let focus_border = theme.border.focus;
            style = style
                .cursor(CursorKind::Pointer)
                .on_hover_with(|p| p.bg(hover))
                .on_active_with(|p| p.bg(active))
                .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(-2.0));
        }
        nv_style.with(|extra| style.merge_opt(extra.as_ref()))
    };

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("table-row")
        .with(
            AriaProps::new()
                .role(AriaRole::Row)
                .selected(move || selected.get().then_some(AriaTriState::True)),
        )
        .with(mods)
        .class(move || {
            let ctx = use_table_context();
            let cur_row_index = row_index.get();
            let cur_even = even.get();
            let is_striped_row = ctx.striped
                && section == TableSectionKind::Body
                && cur_even.unwrap_or_else(|| cur_row_index.is_some_and(|i| i > 1 && i % 2 == 1));
            let props = TableRecipeProps {
                dense: ctx.dense,
                striped: is_striped_row,
                selected: selected.get(),
                interactive: has_press,
            };
            merge_slot_and_class(
                resolve_table_recipe(&props).row,
                slot_row.clone(),
                class_copy.get(),
            )
        })
        .style(row_style);

    if let Some(handler) = on_press {
        node = node
            .with(InteractionProps::new().tab_index(Some(0i16)))
            .on_press(move |_| {
                let _ = handler.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if crate::components::inputs::actions::is_activation_key(cx.event()) {
                    cx.stop_propagation();
                    let _ = handler.try_call(());
                }
            });
    }

    node.child(children)
}
