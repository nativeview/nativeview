//! Shared rich reactive menu row rendering and ARIA mapping for [`crate::DropdownMenu`] and
//! [`crate::ContextMenu`] (vector icons via [`crate::Icon`], subtitles, reactive checkbox/radio
//! indicators, shortcut hints, separators, section headings, and RTL-flipped submenu chevrons).

use nativeview_abi::Dimension;
use nativeview_reactive::ReadSignal;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AlignItems, AriaRole, AriaTriState, JustifyContent};
#[cfg(not(feature = "icons"))]
use nativeview_view::AnyView;
use nativeview_view::{AriaProps, ModifierList, Node, Show, Text};

use crate::parts::{MenuItem, MenuItemKind, use_is_rtl};
use crate::theme::use_theme;

/// Maps [`MenuItemKind`] to its supported WAI-ARIA role (`MenuItem` + `aria-checked` +
/// `data-menu-item-kind` for checkbox/radio items, `Separator` for dividers, `Presentation` for
/// headings).
#[inline]
pub const fn menu_item_aria_role(kind: MenuItemKind) -> AriaRole {
    match kind {
        MenuItemKind::Action | MenuItemKind::Checkbox { .. } | MenuItemKind::Radio { .. } => {
            AriaRole::MenuItem
        }
        MenuItemKind::Separator => AriaRole::Separator,
        MenuItemKind::Heading => AriaRole::Presentation,
    }
}

/// Maps [`MenuItemKind`] to its canonical `data-menu-item-kind` attribute value.
#[inline]
pub const fn menu_item_kind_attr(kind: MenuItemKind) -> &'static str {
    match kind {
        MenuItemKind::Action => "action",
        MenuItemKind::Checkbox { .. } => "checkbox",
        MenuItemKind::Radio { .. } => "radio",
        MenuItemKind::Separator => "separator",
        MenuItemKind::Heading => "heading",
    }
}

/// Builds a reactive `data-menu-item-kind` modifier for a menu item row.
pub fn menu_item_kind_mod(kind: impl Fn() -> MenuItemKind + 'static) -> ModifierList {
    crate::parts::html_data_attrs_mod(move || {
        vec![(
            "menu-item-kind".to_owned(),
            menu_item_kind_attr(kind()).to_owned(),
        )]
    })
}

/// Maps [`MenuItemKind`] to its WAI-ARIA `aria-checked` state (`None` for plain actions).
#[inline]
pub const fn menu_item_aria_checked(kind: MenuItemKind) -> Option<AriaTriState> {
    match kind {
        MenuItemKind::Checkbox { checked } | MenuItemKind::Radio { checked } => Some(if checked {
            AriaTriState::True
        } else {
            AriaTriState::False
        }),
        _ => None,
    }
}

/// Renders a visual menu separator row (`role="separator"`, `data-slot="menu-separator"`).
pub fn render_menu_separator(test_id: String) -> Node {
    Node::new()
        .test_id(test_id)
        .data_slot("menu-separator")
        .aria(AriaProps::new().role(AriaRole::Separator))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_height_px(1.0)
                .bg(theme.border.subtle)
                .margin_y(theme.spacing.xs)
        })
}

/// Renders a non-interactive section heading row (`data-slot="menu-heading"`). It follows the label of its item.
pub fn render_menu_heading(test_id: String, row: ReadSignal<(usize, MenuItem)>) -> Node {
    Node::new()
        .test_id(test_id)
        .data_slot("menu-heading")
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .padding_x(theme.spacing.sm)
                .padding_y(theme.spacing.xs)
        })
        .child(Text(move || row.with(|(_, item)| item.label.clone())).data_slot("menu-heading-label").style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.tertiary)
        }))
}

#[cfg(feature = "icons")]
fn render_leading_icon(
    icon_name: impl Fn() -> Option<String> + Copy + 'static,
) -> impl nativeview_view::View {
    Show::new(
        move || icon_name().is_some(),
        move || {
            Node::new()
                .data_slot("menu-item-icon")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .color(theme.text.secondary)
                })
                .child(
                    crate::components::primitives::icon::Icon::builder()
                        .icon(nativeview_view::Prop::Derived(Box::new(move || {
                            crate::components::primitives::icon::IconSource::from(
                                icon_name().unwrap_or_default(),
                            )
                        })))
                        .size(crate::components::primitives::icon::IconSize::Sm)
                        .build(),
                )
        },
    )
}

#[cfg(not(feature = "icons"))]
fn render_leading_icon(_icon_name: impl Fn() -> Option<String> + Copy + 'static) -> AnyView {
    AnyView::new(())
}

/// Renders a reactive rich menu item body driven by `row: ReadSignal<(usize, MenuItem)>` so
/// checkbox/radio checks, labels, subtitles, icons, shortcuts, and chevrons update live in-place.
pub fn render_menu_item_body_reactive(
    row: ReadSignal<(usize, MenuItem)>,
    label_slot: &'static str,
    label_class: impl Fn() -> StyleSpec + 'static,
    has_check_column: impl Fn() -> bool + Copy + 'static,
) -> Node {
    let leading_indicator = Show::new(
        move || has_check_column() || row.with(|(_, it)| it.is_checked().is_some()),
        move || {
            Text(move || {
                row.with(|(_, it)| match it.kind {
                    MenuItemKind::Checkbox { checked: true } => "\u{2713}",
                    MenuItemKind::Radio { checked: true } => "\u{25CF}",
                    _ => "",
                })
            })
            .data_slot("menu-item-indicator")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .min_width_px(theme.scaled_control_px(14.0))
                    .font_size(theme.typography.caption.size)
                    .color(theme.status.accent.text)
            })
        },
    );

    let leading_icon = render_leading_icon(move || row.with(|(_, it)| it.icon.clone()));

    let label_text = Text(move || row.with(|(_, it)| it.label.clone()))
        .data_slot(label_slot)
        .class(label_class);

    let subtitle_view = Show::new(
        move || row.with(|(_, it)| it.subtitle.is_some()),
        move || {
            Text(move || row.with(|(_, it)| it.subtitle.clone().unwrap_or_default()))
                .data_slot("menu-item-subtitle")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .color(theme.text.tertiary)
                })
        },
    );

    let text_stack = Node::new()
        .style(
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .gap(2.0),
        )
        .child(label_text)
        .child(subtitle_view);

    let shortcut_view = Show::new(
        move || row.with(|(_, it)| it.shortcut.is_some()),
        move || {
            Text(move || row.with(|(_, it)| it.shortcut.clone().unwrap_or_default()))
                .data_slot("menu-item-shortcut")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .color(theme.text.tertiary)
                        .margin_inline_start(theme.spacing.md)
                })
        },
    );

    let chevron_view = Show::new(
        move || row.with(|(_, it)| it.is_submenu()),
        move || {
            Text(move || {
                if use_is_rtl(None) {
                    "\u{25C2}"
                } else {
                    "\u{25B8}"
                }
            })
            .data_slot("menu-item-chevron")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .color(theme.text.secondary)
                    .margin_inline_start(theme.spacing.sm)
            })
        },
    );

    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .justify_content(JustifyContent::SpaceBetween)
                .align_items(AlignItems::Center)
                .width(Dimension::Percent(100.0))
                .gap(8.0),
        )
        .child(leading_indicator)
        .child(leading_icon)
        .child(text_stack)
        .child(shortcut_view)
        .child(chevron_view)
}

/// Renders the rich interior layout of a static [`MenuItem`] snapshot (used by nested submenus).
pub fn render_menu_item_body(
    item: &MenuItem,
    label_slot: &'static str,
    label_class: impl Fn() -> StyleSpec + 'static,
    has_check_column: bool,
) -> Node {
    let check_glyph = match item.kind {
        MenuItemKind::Checkbox { checked: true } => Some("\u{2713}"),
        MenuItemKind::Radio { checked: true } => Some("\u{25CF}"),
        MenuItemKind::Checkbox { checked: false } | MenuItemKind::Radio { checked: false } => {
            Some("")
        }
        _ if has_check_column => Some(""),
        _ => None,
    };

    let leading_indicator = check_glyph.map(|glyph| {
        Text(glyph)
            .data_slot("menu-item-indicator")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .min_width_px(theme.scaled_control_px(14.0))
                    .font_size(theme.typography.caption.size)
                    .color(theme.status.accent.text)
            })
    });

    #[cfg(feature = "icons")]
    let leading_icon = item.icon.clone().map(|icon_name| {
        Node::new()
            .data_slot("menu-item-icon")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_shrink(0.0)
                    .color(theme.text.secondary)
            })
            .child(
                crate::components::primitives::icon::Icon::builder()
                    .icon(crate::components::primitives::icon::IconSource::from(
                        icon_name,
                    ))
                    .size(crate::components::primitives::icon::IconSize::Sm)
                    .build(),
            )
    });
    #[cfg(not(feature = "icons"))]
    let leading_icon: Option<AnyView> = None;

    let label_text = Text(item.label.clone())
        .data_slot(label_slot)
        .class(label_class);

    let subtitle_view = item.subtitle.clone().map(|sub| {
        Text(sub).data_slot("menu-item-subtitle").style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.tertiary)
        })
    });

    let text_stack = if let Some(sub) = subtitle_view {
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_col()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width_px(0.0)
                    .gap(2.0),
            )
            .child(label_text)
            .child(sub)
    } else {
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width_px(0.0),
            )
            .child(label_text)
    };

    let shortcut_view = item.shortcut.clone().map(|hint| {
        Text(hint).data_slot("menu-item-shortcut").style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.tertiary)
                .margin_inline_start(theme.spacing.md)
        })
    });

    let chevron_view = item.is_submenu().then(|| {
        Text(move || {
            if use_is_rtl(None) {
                "\u{25C2}"
            } else {
                "\u{25B8}"
            }
        })
        .data_slot("menu-item-chevron")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.secondary)
                .margin_inline_start(theme.spacing.sm)
        })
    });

    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .justify_content(JustifyContent::SpaceBetween)
                .align_items(AlignItems::Center)
                .width(Dimension::Percent(100.0))
                .gap(8.0),
        )
        .child(leading_indicator)
        .child(leading_icon)
        .child(text_stack)
        .child(shortcut_view)
        .child(chevron_view)
}
