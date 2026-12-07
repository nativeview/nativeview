//! Sidebar navigation item for `KitchenSinkShell`.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, FlexWrap, Interaction, TextAlign};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{use_theme, Badge, BadgeVariant};
use nativeview_view::{component, table_fn, view, AriaProps, Prop, TypedEventModifier, View};

use crate::i18n_copy::copy;
use crate::sections;
use crate::state::GallerySection;

#[component]
pub(crate) fn SidebarNavItem(
    section: GallerySection,
    active: Prop<bool>,
    pseudo: Prop<bool>,
    #[prop(into)] on_select: Callback<()>,
) -> impl View {
    let active = active.into_copy();
    let pseudo = pseudo.into_copy();
    let nav_id = format!("ks-nav-{}", section.id());

    let tv_hint = sections::tv_data_attrs_reactive(move || {
        let next_right = if active.get() {
            match section {
                GallerySection::Overview => Some("ks-counter-inc"),
                GallerySection::Overlays => Some("ks-open-dialog"),
                _ => None,
            }
        } else {
            None
        };
        next_right
            .map(|id| vec![("data-nv-next-right", id.to_owned())])
            .unwrap_or_default()
    });

    view! {
        Node(
            debug_id: nav_id.clone(),
            test_id: nav_id,
            with: table_fn(|tx, node| {
                tx.edit::<Interaction>(node)
                    .focusable(true)
                    .tab_index(Some(0));
            }),
            aria: AriaProps::new()
                .role(AriaRole::Tab)
                .selected(move || {
                    if active.get() {
                        Some(AriaTriState::True)
                    } else {
                        Some(AriaTriState::False)
                    }
                }),
            with: tv_hint,
            style: move || {
                let theme = use_theme();
                let is_active = active.get();
                let bg = if is_active {
                    theme.status.accent.solid
                } else {
                    ColorRgba::TRANSPARENT
                };
                let hover_bg = if is_active {
                    theme.status.accent.solid
                } else {
                    theme.surface.subtle
                };
                TypedStyle::new()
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
                    .on_focus_visible_with(|patch| {
                        patch.outline(2.0, theme.border.focus).outline_offset(2.0)
                    })
            },
            on_press: move |_| on_select.call(()),
            with: TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |ev| {
                    if matches!(ev.event().key(), "Enter" | " " | "Space") {
                        on_select.call(());
                    }
                }),
            },
        ) {
            Text(
                move || copy(section.label(), pseudo.get()),
                style: move || {
                    let theme = use_theme();
                    let fg = if active.get() {
                        theme.status.accent.on_solid
                    } else {
                        theme.text.primary
                    };
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .font_weight(600)
                        .color(fg)
                        .text_align(TextAlign::Left)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                },
            )
            Badge(
                label: section.badge_count(),
                variant: move || {
                    if active.get() {
                        BadgeVariant::Neutral
                    } else {
                        BadgeVariant::Accent
                    }
                },
            )
        }
    }
}
