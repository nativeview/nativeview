//! Reusable studio chrome panels for `/demos/<slug>`: viewport frame styling, segmented bar
//! controls, Companion QR handoff popover, syntax-highlighted Rust source panel, and prev/next
//! demo links.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_demos::{DemoFrame, DemoSpec};
use nativeview_docs::primitives::companion_open_url;
use nativeview_docs::render::code_block::highlight_with_ambient_highlighter;
use nativeview_docs::shell::icons;
use nativeview_docs::tokens::{
    active_fill, card_radius, control, control_radius, icon, icon_group_hover, quiet_row,
    row_radius, surface, text,
};
use nativeview_docs::{
    DocsRoute, DocsState, HighlightedCodeView, Popover, PopoverPlacement, QrCodeView,
    focusable_mod, navigate_to,
};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, CursorKind, Overflow, OverflowWrap, TextAlign, WhiteSpace,
};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{Separator, Theme, link_href_modifier, use_theme};
use nativeview_view::{AriaProps, Node, Show, Text};

use crate::landing::hard_nav_link_mod;
use crate::site::SITE_URL;

pub(super) fn segmented_control_shell(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .gap(2.0)
        .padding(2.0)
        .radius(control_radius(theme))
        .border(1.0, theme.border.default)
        .bg(surface::sidebar(theme))
        .flex_shrink(0.0)
}

pub(super) fn segment_btn_style(active: bool) -> TypedStyle {
    let theme = use_theme();
    let bg = if active {
        surface::elevated(&theme)
    } else {
        ColorRgba::TRANSPARENT
    };
    let hover = if active {
        surface::elevated(&theme)
    } else {
        theme.state.hover
    };
    let focus = theme.border.focus;
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .padding_xy(8.0, 4.0)
        .radius(row_radius(&theme))
        .bg(bg)
        .border(
            1.0,
            if active {
                theme.border.default
            } else {
                ColorRgba::TRANSPARENT
            },
        )
        .cursor(CursorKind::Pointer)
        .on_hover_with(|p| p.bg(hover))
        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
}

pub(super) fn studio_toggle_button(
    test_id: String,
    label: &'static str,
    aria_label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> Node {
    Node::new()
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(aria_label)
                .pressed(move || {
                    Some(if active() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .with(focusable_mod())
        .on_press(move |_| on_press())
        .style(move || {
            let theme = use_theme();
            let bg = if active() {
                active_fill(&theme)
            } else {
                surface::elevated(&theme)
            };
            control(&theme, bg)
                .padding_xy(10.0, 5.0)
                .gap(6.0)
                .flex_shrink(0.0)
        })
        .child(Text(label).style(move || {
            let theme = use_theme();
            text(
                theme.typography.label.size,
                if active() { 600 } else { 500 },
                if active() {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
            )
            .white_space(WhiteSpace::NoWrap)
        }))
}

pub(super) fn demo_handoff_popover(state: DocsState, spec: &'static DemoSpec) -> Node {
    let public_url = state
        .with_untracked(|s| s.config.public_url(spec.route))
        .unwrap_or_else(|| format!("{SITE_URL}{}", spec.route));
    let copy_key = format!("demo-handoff-copy-{}", spec.slug);
    let popover = Popover::new(format!("demo-handoff-{}", spec.slug), "Try on phone")
        .width(|| 308.0)
        .placement(PopoverPlacement::BottomEnd);
    let open = popover.open_signal();

    let trigger = Node::new()
        .group()
        .style(move || {
            let theme = use_theme();
            let bg = if open.get() {
                active_fill(&theme)
            } else {
                surface::elevated(&theme)
            };
            control(&theme, bg)
                .padding_xy(10.0, 5.0)
                .gap(6.0)
                .flex_shrink(0.0)
        })
        .child(icon_group_hover(
            icons::SMARTPHONE,
            14.0,
            move |t| {
                if open.get() {
                    t.text.primary
                } else {
                    t.text.secondary
                }
            },
            |t| t.text.primary,
        ))
        .child(Text("Try on Phone").style(move || {
            let theme = use_theme();
            let fg = if open.get() {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            let hover_fg = theme.text.primary;
            text(theme.typography.label.size, 500, fg)
                .white_space(WhiteSpace::NoWrap)
                .on_group_hover_with(|p| p.color(hover_fg))
        }));

    popover.build(trigger, move || {
        let url_display = public_url.clone();
        let url_copy = public_url.clone();
        let deep_link = companion_open_url(&public_url);
        let key_check = copy_key.clone();
        let key_press = copy_key.clone();
        let copied = move || {
            state
                .signals
                .copied_code_key()
                .with(|k| k.as_deref() == Some(key_check.as_str()))
        };
        let copied_icon = copied.clone();
        let copied_label = copied.clone();

        Node::new()
            .test_id(format!("demo-handoff-card-{}", spec.slug))
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .gap(10.0),
            )
            .child(QrCodeView::new(public_url.clone(), 164.0))
            .child(
                Text("Scan with Native View Companion to run this demo natively")
                    .style(move || {
                        let theme = use_theme();
                        text(theme.typography.label.size, 500, theme.text.primary)
                            .text_align(TextAlign::Center)
                    }),
            )
            .child(Text(url_display).style(move || {
                let theme = use_theme();
                text(11.0 * theme.text_scale, 400, theme.text.secondary)
                    .font_family(theme.typography.code.family.css())
                    .text_align(TextAlign::Center)
                    .overflow_wrap(OverflowWrap::BreakWord)
            }))
            .child({
                let allow_deep_link = cfg!(feature = "web")
                    && (!cfg!(target_arch = "wasm32")
                        || nativeview_style::PlatformKind::runtime().is_web());
                allow_deep_link.then(|| {
                    Node::new()
                        .test_id(format!("demo-handoff-open-companion-{}", spec.slug))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Link)
                                .label("Open in Companion app"),
                        )
                        .with(focusable_mod())
                        .with(hard_nav_link_mod(deep_link))
                        .style(move || {
                            let theme = use_theme();
                            control(&theme, surface::sidebar(&theme))
                                .width_pct(100.0)
                                .padding_xy(10.0, 6.0)
                                .gap(6.0)
                        })
                        .child(Text("Open in Companion →").style(move || {
                            let theme = use_theme();
                            text(theme.typography.label.size, 500, theme.text.link)
                        }))
                })
            })
            .child(
                Node::new()
                    .test_id(format!("demo-handoff-copy-{}", spec.slug))
                    .group()
                    .aria(AriaProps::new().role(AriaRole::Button).label("Copy demo link"))
                    .with(focusable_mod())
                    .style(move || {
                        let theme = use_theme();
                        control(&theme, surface::elevated(&theme))
                            .width_pct(100.0)
                            .padding_xy(8.0, 6.0)
                            .gap(6.0)
                    })
                    .on_press(move |_| {
                        state.copy_code(&key_press, &url_copy);
                    })
                    .child(Show::new(copied, || {
                        icon(icons::CHECK, 13.0, |t| t.status.success.text)
                    }))
                    .child(Show::new(
                        move || !copied_icon(),
                        || icon_group_hover(icons::COPY, 13.0, |t| t.text.secondary, |t| t.text.primary),
                    ))
                    .child(
                        Text(move || if copied_label() { "Copied" } else { "Copy link" }).style(
                            move || {
                                let theme = use_theme();
                                let hover_fg = theme.text.primary;
                                text(theme.typography.label.size, 500, theme.text.secondary)
                                    .on_group_hover_with(|p| p.color(hover_fg))
                            },
                        ),
                    ),
            )
    })
}

pub(super) fn frame_container_style(frame: DemoFrame) -> TypedStyle {
    let theme = use_theme();
    let base = TypedStyle::new()
        .max_width_pct(100.0)
        .min_width_px(0.0)
        .flex_col()
        .align_items(FlexAlign::Stretch)
        .justify_content(FlexJustify::Center)
        .bg(surface::elevated(&theme))
        .overflow_mode(Overflow::Hidden);

    match frame {
        DemoFrame::Auto => base
            .width_pct(100.0)
            .height_px(560.0)
            .radius(card_radius(&theme))
            .border(1.0, theme.border.default),
        DemoFrame::Phone => {
            let (w, h) = frame.dimensions().unwrap_or((390.0, 844.0));
            base.width_px(w)
                .height_px(h)
                .radius(48.0)
                .squircle()
                .border(1.0, theme.border.strong)
        }
        DemoFrame::Square | DemoFrame::Wide => {
            let (w, h) = frame.dimensions().unwrap_or((520.0, 520.0));
            base.width_px(w)
                .height_px(h)
                .radius(card_radius(&theme))
                .border(1.0, theme.border.default)
        }
    }
}

pub(super) fn demo_source_panel(state: DocsState, spec: &'static DemoSpec) -> Node {
    let copy_key = format!("demo-code-copy-{}", spec.slug);
    let key_check = copy_key.clone();
    let key_press = copy_key.clone();
    let copied = move || {
        state
            .signals
            .copied_code_key()
            .with(|k| k.as_deref() == Some(key_check.as_str()))
    };
    let copied_icon = copied.clone();
    let copied_label = copied.clone();
    let filename = format!("{}.rs", spec.slug);
    let source = spec.source();
    let slug = spec.slug;
    let highlighted = highlight_with_ambient_highlighter(Some("rust"), source, &[]);

    Node::new()
        .test_id(format!("demo-code-panel-{slug}"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(format!("{} Rust source", spec.title)),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(480.0)
                .max_width_pct(100.0)
                .flex_shrink(0.0)
                .min_width_px(0.0)
                .flex_col()
                .radius(card_radius(&theme))
                .border(1.0, theme.border.default)
                .bg(theme.surface.sunken)
                .overflow_mode(Overflow::Hidden)
                .at(
                    MediaQuery::max_width(1079),
                    RowPatch::new().width_pct(100.0),
                )
        })
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .padding_xy(12.0, 8.0)
                        .bg(surface::elevated(&theme))
                })
                .child(Text(filename).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.secondary)
                        .font_family(theme.typography.code.family.css())
                }))
                .child(
                    Node::new()
                        .test_id(format!("demo-code-copy-btn-{slug}"))
                        .group()
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Copy Rust source"),
                        )
                        .with(focusable_mod())
                        .style(move || quiet_row(&use_theme()).padding_xy(8.0, 4.0).gap(5.0))
                        .on_press(move |_| {
                            state.copy_code(&key_press, source);
                        })
                        .child(Show::new(copied, || {
                            icon(icons::CHECK, 13.0, |t| t.status.success.text)
                        }))
                        .child(Show::new(
                            move || !copied_icon(),
                            || {
                                icon_group_hover(
                                    icons::COPY,
                                    13.0,
                                    |t| t.text.secondary,
                                    |t| t.text.primary,
                                )
                            },
                        ))
                        .child(
                            Text(move || if copied_label() { "Copied" } else { "Copy" }).style(
                                move || {
                                    let theme = use_theme();
                                    let hover_fg = theme.text.primary;
                                    text(theme.typography.caption.size, 500, theme.text.secondary)
                                        .on_group_hover_with(|p| p.color(hover_fg))
                                },
                            ),
                        ),
                ),
        )
        .child(Separator::new())
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .max_height_px(640.0)
                        .overflow_y(Overflow::Auto),
                )
                .child(
                    HighlightedCodeView::new(
                        source.to_owned(),
                        highlighted,
                        format!("demo-source-{slug}"),
                    )
                    .lang(Some("rust".to_owned()))
                    .class(tw!("max-w-none border-0 rounded-none"))
                    .show_line_numbers(true),
                ),
        )
}

pub(super) fn neighbor_link(
    state: DocsState,
    label: &'static str,
    spec: &'static DemoSpec,
    is_next: bool,
) -> Node {
    let href = state.config().resolve_href(spec.route);
    let route = DocsRoute::new(spec.route);
    let aria = format!("{label}: {}", spec.title);
    Node::new()
        .test_id(format!("demo-nav-{}", if is_next { "next" } else { "prev" }))
        .aria(AriaProps::new().role(AriaRole::Link).label(aria))
        .with(focusable_mod())
        .with(link_href_modifier(href))
        .on_press(move |_| navigate_to(state, route.clone()))
        .style(move || {
            let theme = use_theme();
            control(&theme, surface::elevated(&theme))
                .padding_xy(12.0, 8.0)
                .gap(8.0)
        })
        .child(if is_next {
            None
        } else {
            Some(icon(icons::ARROW_LEFT, 14.0, |t| t.text.secondary))
        })
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(2.0))
                .child(Text(label).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 400, theme.text.tertiary)
                }))
                .child(Text(spec.title).style(move || {
                    let theme = use_theme();
                    text(theme.typography.label.size, 500, theme.text.primary)
                })),
        )
        .child(if is_next {
            Some(icon(icons::ARROW_RIGHT, 14.0, |t| t.text.secondary))
        } else {
            None
        })
}
