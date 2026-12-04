//! Sidebar navigation item for `KitchenSinkShell`.

use dioxus_core::EventHandler;
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{use_theme, Badge, BadgeVariant};

use crate::i18n_copy::copy;
use crate::sections;
use crate::state::GallerySection;

#[component]
pub(crate) fn SidebarNavItem(
    section: GallerySection,
    active: bool,
    pseudo: bool,
    on_select: EventHandler<()>,
) -> Element {
    let theme = use_theme();
    let bg = if active {
        theme.status.accent.solid
    } else {
        ColorRgba::TRANSPARENT
    };
    let hover_bg = if active {
        theme.status.accent.solid
    } else {
        theme.surface.subtle
    };
    let fg = if active {
        theme.status.accent.on_solid
    } else {
        theme.text.primary
    };

    let nav_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::SpaceBetween)
        .gap(6.0)
        .padding_xy(10.0, 9.0)
        .radius(8.0)
        .bg(bg)
        .cursor(CursorKind::Pointer)
        .on_hover_with(|patch| patch.bg(hover_bg))
        .on_focus_visible_with(|patch| patch.border(2.0, theme.border.focus));

    let next_right = if active {
        match section {
            GallerySection::Overview => Some("ks-counter-inc"),
            GallerySection::Overlays => Some("ks-open-dialog"),
            _ => None,
        }
    } else {
        None
    };
    let tv_hint = sections::tv_data_attrs(
        next_right
            .map(|id| vec![("data-nv-next-right", id.to_owned())])
            .unwrap_or_default(),
    );

    rsx! {
        pressable {
            id: format!("ks-nav-{}", section.id()),
            test_id: format!("ks-nav-{}", section.id()),
            accessibility_role: "tab",
            aria_selected: if active { "true" } else { "false" },
            tab_index: 0,
            nv_table: tv_hint,
            nv_style: nav_style,
            onpress: move |_| on_select.call(()),
            onkeydown: move |ev: KeyEvent| {
                if matches!(ev.data().key.as_str(), "Enter" | " " | "Space") {
                    on_select.call(());
                }
            },
            text {
                nv_style: TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .line_height_ratio(theme.typography.ui.line_height)
                    .font_weight(600)
                    .color(fg)
                    .text_align(TextAlign::Left)
                    .flex_shrink(1.0)
                    .min_width_px(0.0),
                "{copy(section.label(), pseudo)}"
            }
            Badge {
                label: section.badge_count().to_owned(),
                variant: if active { BadgeVariant::Neutral } else { BadgeVariant::Accent },
            }
        }
    }
}
