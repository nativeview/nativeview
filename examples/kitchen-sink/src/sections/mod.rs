//! Modular Kitchen Sink gallery sections.

pub mod camera_card;
pub mod core_controls_card;
pub mod desktop_menu_card;
pub mod drag_drop;
pub mod focus_shortcuts_card;
pub mod forms;
pub mod layout;
pub mod motion;
pub mod overview;
pub mod overlays;
pub mod selection;
pub mod vector;

use nativeview_abi::FlexAlign;
use nativeview_dioxus::prelude::*;
use nativeview_ui::{use_theme, Badge, BadgeVariant};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

/// Attaches HTML `data-*` attributes (such as `data-nv-focus-group` and `data-nv-next-*` TV
/// spatial-navigation hints) through the uniform `HtmlDataAttrs` table (live DOM + SSR parity).
pub(crate) fn tv_data_attrs(pairs: Vec<(&'static str, String)>) -> nativeview_dioxus::TableAttr {
    nativeview_dioxus::table_attr_fn(move |tx, node| {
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
pub(crate) fn tv_focus_group(name: &'static str) -> nativeview_dioxus::TableAttr {
    tv_data_attrs(vec![("data-nv-focus-group", name.to_owned())])
}

/// Reusable section heading banner shared across all 6 gallery sections.
#[component]
pub fn SectionHeader(title: String, subtitle: String, tag: String) -> Element {
    let theme = use_theme();

    rsx! {
        view {
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord)
                .flex_col()
                .gap(6.0),
            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(10.0),
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.heading.size)
                        .line_height_ratio(theme.typography.heading.line_height)
                        .font_weight(700)
                        .color(theme.text.primary)
                        .min_width_px(0.0),
                    "{title}"
                }
                Badge {
                    label: tag,
                    variant: BadgeVariant::Accent,
                }
            }
            text {
                nv_style: TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .line_height_ratio(theme.typography.ui.line_height)
                    .color(theme.text.tertiary),
                "{subtitle}"
            }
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
