//! Quiet v2 sidebar navigation rows, group eyebrows, and compact session footer.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{Callback, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, CursorKind, Interaction, TextTransform};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{themed_icon, use_theme, Separator};
use nativeview_view::{component, view, AriaProps, Prop, TypedEventModifier, View};

use crate::i18n_copy::copy;
use crate::icons::section_icon;
use crate::sections;
use crate::shell::AppHandle;
use crate::state::GallerySection;

/// Quiet uppercase section-group eyebrow inside the left navigation sidebar.
#[component]
pub(crate) fn SidebarGroupHeader(
    label: &'static str,
    first: bool,
    pseudo: Memo<bool>,
) -> impl View {
    view! {
        Text(
            move || copy(label, pseudo.get()),
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .font_weight(600)
                    .letter_spacing(0.45)
                    .text_transform(TextTransform::Uppercase)
                    .color(theme.text.tertiary)
                    .padding_xy(8.0, 4.0)
                    .margin_top(if first { 0.0 } else { 10.0 })
            },
        )
    }
}

/// Single quiet v2 sidebar navigation row with Lucide icon, active pill highlight, and subtle count.
#[component]
pub(crate) fn SidebarNavItem(
    section: GallerySection,
    active: Prop<bool>,
    pseudo: Prop<bool>,
    #[prop(default)] id_prefix: &'static str,
    #[prop(into)] on_select: Callback<()>,
) -> impl View {
    let active = active.into_copy();
    let pseudo = pseudo.into_copy();
    let prefix = if id_prefix.is_empty() {
        "ks-nav-"
    } else {
        id_prefix
    };
    let nav_id = format!("{prefix}{}", section.id());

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
            with: nativeview_view::modifier::focusable(),
            aria: AriaProps::new()
                .role(AriaRole::Button)
                .current(move || active.get().then_some(AriaCurrent::Page)),
            with: tv_hint,
            style: move || {
                let theme = use_theme();
                let is_active = active.get();
                let hover = theme.state.hover;
                let pressed = theme.state.active;
                let focus = theme.border.focus;
                let mut st = TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0)
                    .padding_xy(8.0, 6.0)
                    .radius(theme.radius.sm)
                    .cursor(CursorKind::Pointer)
                    .transition_colors()
                    .duration_ms(u32::from(theme.motion.fast_ms))
                    .on_active_with(|p| p.bg(pressed))
                    .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0));
                if is_active {
                    // Forced colors removes the active fill but paints transparent borders
                    // with the system button border. Inset the padding to keep rows aligned.
                    st = st
                        .bg(theme.state.active)
                        .border(2.0, ColorRgba::TRANSPARENT)
                        .padding_xy(6.0, 4.0);
                } else {
                    st = st
                        .bg(ColorRgba::TRANSPARENT)
                        .on_hover_with(|p| p.bg(hover));
                }
                st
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
            Node(class: "flex-row items-center gap-2 min-w-0 shrink") {
                {themed_icon(section_icon(section), 15.0, move |t| {
                    if active.get() {
                        t.text.primary
                    } else {
                        t.text.tertiary
                    }
                })}
                Text(
                    move || copy(section.label(), pseudo.get()),
                    style: move || {
                        let theme = use_theme();
                        let on = active.get();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .font_weight(if on { 500 } else { 400 })
                            .color(if on {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            })
                            .min_width_px(0.0)
                            .flex_shrink(1.0)
                    },
                )
            }
            Text(
                section.badge_count(),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .font_weight(500)
                        .color(if active.get() {
                            theme.text.secondary
                        } else {
                            theme.text.tertiary
                        })
                        .flex_shrink(0.0)
                },
            )
        }
    }
}

/// Quiet hairline-separated sidebar footer summarizing live session state.
#[component]
pub(crate) fn SidebarFooter(handle: AppHandle, pseudo: Memo<bool>) -> impl View {
    view! {
        Node(
            test_id: "ks-sidebar-summary",
            style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(4.0),
        ) {
            Separator(margin: 0.0)
            Node(class: "flex-col gap-0.5 pt-2") {
                Text(
                    move || {
                        handle.with_state(|st| {
                            copy(
                                &format!(
                                    "{} · {} · {}",
                                    st.theme_mode.label(),
                                    crate::state::density_label(st.density),
                                    st.locale.tag(),
                                ),
                                pseudo.get(),
                            )
                        })
                    },
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .font_weight(500)
                            .color(theme.text.secondary)
                    },
                )
                Text(
                    move || {
                        let scale_pct = (use_theme().text_scale * 100.0).round() as u32;
                        handle.with_state(|st| {
                            let dir = if st.locale.is_rtl() { "RTL" } else { "LTR" };
                            format!("{dir} · {scale_pct}% · Count: {}", st.counter)
                        })
                    },
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .color(theme.text.tertiary)
                    },
                )
            }
        }
    }
}
