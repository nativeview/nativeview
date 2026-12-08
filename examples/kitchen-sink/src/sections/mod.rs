//! Modular Kitchen Sink gallery sections.

pub mod camera_card;
pub mod core_controls_card;
pub mod desktop_menu_card;
pub mod drag_drop;
pub mod focus_shortcuts_card;
pub mod forms;
pub mod forms_extras;
pub mod layout;
pub mod motion;
pub mod native_controls_card;
pub mod overview;
pub mod overlays;
pub mod portal_clip_card;
pub mod selection;
pub mod vector;

use nativeview_abi::{Dimension, FlexAlign};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, OverflowWrap};
use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Badge, BadgeVariant};
use nativeview_view::{component, table_effect, table_fn, view, Modifier, TextProp, View};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

pub(crate) fn title_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.title.size)
        .line_height_ratio(theme.typography.title.line_height)
        .font_weight(700)
        .color(theme.text.primary)
}

pub(crate) fn ui_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.primary)
}

pub(crate) fn ui_bold_style() -> TypedStyle {
    ui_text_style().font_weight(700)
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

/// Reusable section heading banner shared across all 7 gallery sections.
#[component]
pub fn SectionHeader(title: TextProp, subtitle: TextProp, tag: TextProp) -> impl View {
    view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord)
                .flex_col()
                .gap(6.0),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(10.0),
            ) {
                Text(
                    title,
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.heading.size)
                            .line_height_ratio(theme.typography.heading.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                            .min_width_px(0.0)
                    },
                )
                Badge(label: tag, variant: BadgeVariant::Accent)
            }
            Text(
                subtitle,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .color(theme.text.tertiary)
                },
            )
        }
    }
}

const ONE_COLUMN: MediaQuery = MediaQuery::max_width(767);

/// Reusable 2-column responsive grid that collapses to 1 column on viewports `< 768px` or at
/// `>= 2.0×` Dynamic Type so cards never crowd or horizontally overflow.
pub fn responsive_two_col(text_scale: f32) -> TypedStyle {
    if text_scale >= 2.0 {
        TypedStyle::new().width_pct(100.0).flex_col().gap(14.0)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .flex_row()
            .gap(14.0)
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
