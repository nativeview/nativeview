//! Modular Kitchen Sink gallery sections and shared v2 stage primitives (`SectionHeader`,
//! `DemoStage`, responsive two-column grid helpers).

pub mod angular_drag_card;
pub mod animation_card;
mod effects;
pub mod camera;
pub mod desktop_menu_card;
pub mod drag_drop;
pub mod focus_shortcuts_card;
pub mod forms;
pub mod hero_zoom_card;
pub mod layout;
pub mod lists_card;
pub mod markdown;
pub mod motion;
pub mod overview;
pub mod overlays;
pub mod pocket_money;
pub mod portal_clip_card;
pub mod selection;
pub mod styling_card;
pub mod theme_studio_card;
pub mod truncation_card;
pub mod typography_card;
pub mod vector;
pub mod virtualization;

use nativeview_abi::Dimension;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator, Theme};
use nativeview_view::{
    component, table_effect, table_fn, view, AnyView, Modifier, ModifierList, Node, OptProp,
    OptTextProp, Text, TextProp, View,
};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

pub(crate) fn ui_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.primary)
}

pub(crate) fn ui_bold_style() -> TypedStyle {
    ui_text_style().font_weight(600)
}

pub(crate) fn ui_secondary_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.secondary)
}

pub(crate) fn ui_muted_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.tertiary)
}

pub(crate) fn caption_muted_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.caption.size)
        .line_height_ratio(theme.typography.caption.line_height)
        .color(theme.text.tertiary)
}

/// Attaches static HTML `data-*` attributes (such as `data-nv-focus-group`) through the uniform
/// `HtmlDataAttrs` table (live DOM + SSR parity).
pub(crate) fn tv_data_attrs(pairs: Vec<(&'static str, String)>) -> impl Modifier + 'static {
    table_fn(move |tx, node| {
        let entries = (!pairs.is_empty()).then(|| {
            DataAttrList::from_pairs(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
            )
        });
        tx.edit::<HtmlDataAttrs>(node).entries(entries.as_ref());
    })
}

/// Reactively attaches HTML `data-*` attributes (e.g. `data-nv-next-right` TV focus hints).
pub(crate) fn tv_data_attrs_reactive(
    pairs_fn: impl Fn() -> Vec<(&'static str, String)> + 'static,
) -> impl Modifier + 'static {
    table_effect(pairs_fn, |tx, node, pairs: &Vec<(&'static str, String)>| {
        let entries = (!pairs.is_empty()).then(|| {
            DataAttrList::from_pairs(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
            )
        });
        tx.edit::<HtmlDataAttrs>(node).entries(entries.as_ref());
    })
}

/// Marks a container as a named spatial-navigation shelf (`data-nv-focus-group="<name>"`) so
/// `nativeview-tv-web` preserves per-shelf focus memory when moving across rails and rows.
pub(crate) fn tv_focus_group(name: &'static str) -> impl Modifier + 'static {
    tv_data_attrs(vec![("data-nv-focus-group", name.to_owned())])
}

/// Makes a custom chrome control keyboard-focusable in document tab order.
pub(crate) fn focusable_mod() -> impl Modifier + 'static {
    table_fn(|tx, node| {
        tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
    })
}

/// Clean Kitchen Sink v2 section header: display title, concise subtitle, and a single bottom
/// hairline divider (zero cluttered badge chrome).
#[component]
pub fn SectionHeader(
    title: TextProp,
    subtitle: TextProp,
    #[prop(default)] tag: OptTextProp,
) -> impl View {
    let _ = tag;
    view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(6.0),
        ) {
            Text(
                title,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.heading.size)
                        .line_height_ratio(theme.typography.heading.line_height)
                        .font_weight(600)
                        .letter_spacing(-0.4)
                        .color(theme.text.primary)
                        .min_width_px(0.0)
                },
            )
            Text(
                subtitle,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .line_height_ratio(theme.typography.body.line_height)
                        .color(theme.text.secondary)
                        .min_width_px(0.0)
                },
            )
            Node(class: "w-full pt-2") {
                Separator(margin: 0.0)
            }
        }
    }
}

/// Shared single-hairline container style for [`DemoStage`]: flat elevated surface, 1px hairline
/// border, generous inner padding, zero nested double-bordered chrome.
pub fn demo_stage_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_col()
        .gap(14.0)
        .padding(20.0)
        .radius(theme.radius.lg)
        .bg(theme.surface.subtle)
        .border(1.0, theme.border.subtle)
}

/// Single clean hairline demonstration stage for Kitchen Sink v2 sections.
///
/// Renders an optional quiet title/description heading above one hairline-bordered stage surface
/// (never nested double-bordered cards).
#[component]
pub fn DemoStage(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(default)] with: ModifierList,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: AnyView,
) -> impl View {
    let title_copy = title.into_copy();
    let desc_copy = description.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let has_header = title_copy.with(|t| t.is_some()) || desc_copy.with(|d| d.is_some());

    let header = has_header.then(|| {
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(3.0))
            .child(
                title_copy.with(|t| t.is_some()).then(|| {
                    Text(move || title_copy.get().map(std::borrow::Cow::into_owned).unwrap_or_default())
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.body.size)
                                .font_weight(600)
                                .color(theme.text.primary)
                        })
                }),
            )
            .child(
                desc_copy.with(|d| d.is_some()).then(|| {
                    Text(move || desc_copy.get().map(std::borrow::Cow::into_owned).unwrap_or_default())
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .color(theme.text.secondary)
                        })
                }),
            )
    });

    Node::new()
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(10.0))
        .child(header)
        .child(
            Node::new()
                .test_id(test_id)
                .with(with)
                .style(move || {
                    let theme = use_theme();
                    demo_stage_style(&theme).merge_opt(nv_style_copy.get().as_ref())
                })
                .child(children),
        )
}

const ONE_COLUMN: MediaQuery = MediaQuery::max_width(767);

/// Reusable 2-column responsive grid that collapses to 1 column on viewports `< 768px` or at
/// `>= 2.0×` Dynamic Type so stages never crowd or horizontally overflow.
pub fn responsive_two_col(text_scale: f32) -> TypedStyle {
    if text_scale >= 2.0 {
        TypedStyle::new().width_pct(100.0).flex_col().gap(16.0)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .flex_row()
            .gap(16.0)
            .at(ONE_COLUMN, RowPatch::new().flex_col())
    }
}

/// Equal-width cell of [`responsive_two_col`]: `flex: 1 1 0%` shares the row, and the stacked
/// column restores `flex: 0 1 auto` (a zero basis there would be a zero *height*).
pub fn responsive_two_col_cell(text_scale: f32) -> TypedStyle {
    if text_scale >= 2.0 {
        TypedStyle::new().width_pct(100.0).min_width_px(0.0)
    } else {
        TypedStyle::new()
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .flex_basis_pct(0.0)
            .min_width_px(0.0)
            .at(
                ONE_COLUMN,
                RowPatch::new().flex_grow(0.0).flex_basis(Dimension::Auto),
            )
    }
}
