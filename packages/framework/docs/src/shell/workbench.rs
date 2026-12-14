//! Navbar workbench popover (`docs-workbench-toggle`): color theme (Auto / Light / Dark),
//! platform look, text size, reduced motion, layout inspector, and the site's native run commands.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::projection::LayoutGroup;
use nativeview_reactive::{create_effect, LocalSignal};
use nativeview_style::{PlatformKind, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{
    external_link_modifier, link_href_modifier, use_theme, PlatformLook, Theme, ThemeMode,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Show, Text, View};

use crate::primitives::qr::handoff_card;
use crate::primitives::{companion_open_url, Popover, TabItem, TabView};
use crate::render::{focusable_mod, html_hard_nav_mod};
use crate::route::DocsRoute;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{
    above_indicator, control, control_radius, eyebrow, icon, press_ms, quiet_row, row_radius,
    sliding_fill, surface, text, COMPACT_MAX_PX, THEME_ACTIVE_LAYOUT_ID,
};

/// Text-size options as percent (exact equality for the selected tab).
const TEXT_SCALES: [(u16, &str); 4] = [(85, "0.85×"), (100, "1×"), (115, "1.15×"), (130, "1.3×")];

/// `cargo nv run` targets listed for the site's native app: `(label, flags)`.
const NATIVE_TARGETS: [(&str, &str); 4] = [
    ("macOS", "-t macos"),
    ("Skia", "-t macos --shell skia"),
    ("iOS Simulator", "-t ios-sim"),
    ("Android", "-t android"),
];

fn section(label: &'static str, control: impl View + 'static) -> AnyView {
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
            .child(Text(label).style(move || eyebrow(&use_theme())))
            .child(control),
    )
}

/// A labelled `role="switch"` row.
fn switch_row(
    test_id: &'static str,
    label: &'static str,
    on: impl Fn() -> bool + Clone + 'static,
    set: impl Fn(bool) + 'static,
) -> AnyView {
    let (on_aria, on_track, on_thumb, on_press) = (on.clone(), on.clone(), on.clone(), on);
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Switch)
                    .label(label)
                    .checked(move || Some(if on_aria() { AriaTriState::True } else { AriaTriState::False })),
            )
            .with(focusable_mod())
            .style(move || {
                quiet_row(&use_theme())
                    .width_pct(100.0)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(8.0, 6.0)
            })
            .on_press(move |_| set(!on_press()))
            .child(Text(label).style(move || {
                let theme = use_theme();
                text(theme.typography.ui.size, 500, theme.text.primary)
            }))
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let on = on_track();
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(if on { FlexJustify::FlexEnd } else { FlexJustify::FlexStart })
                            .width_px(30.0)
                            .height_px(18.0)
                            .padding(2.0)
                            .radius(999.0)
                            .bg(if on { theme.text.primary } else { theme.state.active })
                            .border(1.0, if on { theme.text.primary } else { theme.border.strong })
                            .transition_all()
                            .duration_ms(press_ms(&theme))
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let fill = if on_thumb() { surface::elevated(&theme) } else { theme.text.secondary };
                        TypedStyle::new().width_px(12.0).height_px(12.0).radius(999.0).bg(fill)
                    })),
            ),
    )
}

/// One copyable `cargo nv run` command row.
fn command_row(state: DocsState, label: &'static str, flags: &'static str, command: String) -> AnyView {
    let slug: String = label
        .bytes()
        .map(|b| if b == b' ' { '-' } else { b.to_ascii_lowercase() as char })
        .collect();
    let key = format!("docs-workbench-run-{slug}");
    let (copied_key, press_key) = (key.clone(), key.clone());
    let copied = move || state.signals.copied_code_key().with(|k| k.as_deref() == Some(copied_key.as_str()));
    let copied_icon = copied.clone();
    AnyView::new(
        Node::new()
            .test_id(key)
            .aria(AriaProps::new().role(AriaRole::Button).label(format!("Copy {label} run command")))
            .with(focusable_mod())
            .style(move || {
                quiet_row(&use_theme())
                    .width_pct(100.0)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding_xy(8.0, 6.0)
            })
            .on_press(move |_| {
                state.copy_code(&press_key, &command);
            })
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(2.0).min_width_px(0.0).flex_shrink(1.0))
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        text(theme.typography.label.size, 600, theme.text.primary)
                    }))
                    .child(Text(flags).style(move || {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 400, theme.text.secondary)
                            .font_family(theme.typography.code.family.css())
                    })),
            )
            .child(Show::new(
                copied_icon,
                || icon(icons::CHECK, 14.0, |t| t.status.success.text),
            ))
            .child(Show::new(
                move || !copied(),
                || icon(icons::COPY, 14.0, |t| t.text.tertiary),
            )),
    )
}

#[component]
fn ThemeModeOption(mode: ThemeMode) -> impl View {
    let state = use_docs_state();
    let (hint, label, glyph) = match mode {
        ThemeMode::System => ("Follow the system theme", "Auto", icons::MONITOR),
        ThemeMode::Light => ("Light theme", "Light", icons::SUN),
        ThemeMode::Dark => ("Dark theme", "Dark", icons::MOON),
    };
    let selected = move || state.theme_mode() == mode;
    let color = move |theme: &Theme| {
        if selected() { theme.text.primary } else { theme.text.secondary }
    };
    Node::new()
        .test_id(format!("docs-theme-mode-{}", mode.as_str()))
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(hint)
                .pressed(move || Some(if selected() { AriaTriState::True } else { AriaTriState::False })),
        )
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            let hover = theme.text.primary;
            let focus = theme.border.focus;
            TypedStyle::new()
                .position_relative()
                .flex_grow(1.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(6.0)
                .padding_xy(8.0, 5.0)
                .radius(row_radius(&theme))
                .cursor(CursorKind::Pointer)
                .color(color(&theme))
                .on_hover_with(|p| p.color(hover))
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
        })
        .on_press(move |_| state.set_theme_mode(mode))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " " | "Space") {
                cx.stop_propagation();
                state.set_theme_mode(mode);
            }
        })
        .child(Show::new(selected, || {
            // Selection reads as a lifted segment; its 1px edge keeps a 3:1 boundary (WCAG 1.4.11).
            sliding_fill(THEME_ACTIVE_LAYOUT_ID, |t| {
                TypedStyle::new()
                    .bg(surface::elevated(t))
                    .border(1.0, t.border.strong)
                    .radius(row_radius(t))
            })
        }))
        .child(Node::new().style(above_indicator(TypedStyle::new().flex_row())).child(icon(glyph, 14.0, move |t| color(t))))
        .child(Text(label).style(move || {
            let theme = use_theme();
            above_indicator(text(theme.typography.label.size, 500, color(&theme)))
        }))
}

#[component]
fn ThemeModeControl() -> impl View {
    LayoutGroup::provide("docs-workbench-theme");
    let options: Vec<AnyView> = ThemeMode::ALL
        .into_iter()
        .map(|mode| AnyView::new(ThemeModeOption::new(mode)))
        .collect();
    Node::new()
        .test_id("docs-theme-mode")
        .aria(AriaProps::new().role(AriaRole::Group).label("Color theme"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .gap(2.0)
                .padding(2.0)
                .radius(control_radius(&theme))
                .bg(surface::sidebar(&theme))
                .border(1.0, theme.border.subtle)
        })
        .children(options)
}

/// Whether the current host should emit an `nv://open?url=...` link in `nv.link.href`.
///
/// Only emitted on web builds (`feature = "web-dom"`):
/// - Browser WASM (`wasm32` + `web-dom` + `PlatformKind::Web`) and host Web SSR (`!wasm32` +
///   `web-dom`) emit the deep link.
/// - Companion WASM guests (`wasm32` without `web-dom` or with a native `PlatformKind`) already
///   run inside the Companion Shell, and `Nv02Sanitizer` forbids `nv://` in `nv.link.href`.
/// - Non-web native desktop/mobile builds (without `web-dom`) omit the no-op `link_href_modifier`.
pub(crate) fn should_emit_companion_deep_link(
    is_wasm32: bool,
    has_web_dom: bool,
    platform: PlatformKind,
) -> bool {
    if !has_web_dom {
        return false;
    }
    !is_wasm32 || platform.is_web()
}

/// Companion handoff section: "Open in Native View" (`nv://open?url=...`), Companion download link
/// (`/download` or GitHub Releases), and an inline non-occluding "Try on phone" QR disclosure.
fn companion_section(state: DocsState, open: LocalSignal<bool>) -> Option<AnyView> {
    let config = state.config();
    config.site_url.as_ref()?;
    let download_target = config.companion_download_href().map(|href| {
        let internal_route = config
            .companion_download_url
            .as_deref()
            .filter(|raw| raw.starts_with('/') && !raw.starts_with("//"))
            .map(DocsRoute::new);
        (href, internal_route)
    });
    let allow_deep_link = should_emit_companion_deep_link(
        cfg!(target_arch = "wasm32"),
        cfg!(feature = "web-dom"),
        PlatformKind::runtime(),
    );

    let open_row = allow_deep_link.then(|| {
        Match::new(
            move || state.active_route(),
            move |route: &DocsRoute| {
                let Some(public_url) = state.with_untracked(|s| s.config.public_url(route.as_str()))
                else {
                    return AnyView::empty();
                };
                let deep_link = companion_open_url(&public_url);
                let subtitle = route.as_str().to_owned();
                AnyView::new(
                    Node::new()
                        .test_id("docs-workbench-open-companion")
                        .aria(AriaProps::new().role(AriaRole::Link).label("Open in Native View"))
                        .with(focusable_mod())
                        .with(link_href_modifier(deep_link))
                        .with(html_hard_nav_mod(true))
                        .style(move || {
                            quiet_row(&use_theme())
                                .width_pct(100.0)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(10.0)
                                .padding_xy(8.0, 6.0)
                        })
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                        .min_width_px(0.0)
                                        .flex_shrink(1.0),
                                )
                                .child(icon(icons::SMARTPHONE, 14.0, |t| t.text.secondary))
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .flex_col()
                                                .gap(2.0)
                                                .min_width_px(0.0)
                                                .flex_shrink(1.0),
                                        )
                                        .child(Text("Open in Native View").style(move || {
                                            let theme = use_theme();
                                            text(theme.typography.label.size, 600, theme.text.primary)
                                        }))
                                        .child(Text(subtitle).style(move || {
                                            let theme = use_theme();
                                            text(theme.typography.caption.size, 400, theme.text.secondary)
                                                .font_family(theme.typography.code.family.css())
                                        })),
                                ),
                        )
                        .child(icon(icons::ARROW_RIGHT, 13.0, |t| t.text.tertiary)),
                )
            },
        )
    });

    let download_row = download_target.map(|(href, internal_route)| {
        let mut node = Node::new()
            .test_id("docs-workbench-download-companion")
            .aria(AriaProps::new().role(AriaRole::Link).label("Download Native View Companion"))
            .with(focusable_mod())
            .with(link_href_modifier(href.clone()))
            .style(move || {
                quiet_row(&use_theme())
                    .width_pct(100.0)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding_xy(8.0, 6.0)
            });
        if let Some(target_route) = internal_route {
            node = node.on_press(move |_| {
                open.set(false);
                navigate_to(state, target_route.clone());
            });
        } else {
            node = node.with(html_hard_nav_mod(true)).with(external_link_modifier(&href));
        }
        node.child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(2.0).min_width_px(0.0).flex_shrink(1.0))
                .child(Text("Get Companion App").style(move || {
                    let theme = use_theme();
                    text(theme.typography.label.size, 600, theme.text.primary)
                }))
                .child(Text("macOS, iOS, Android, Windows, Linux").style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 400, theme.text.secondary)
                })),
        )
        .child(icon(icons::ARROW_RIGHT, 13.0, |t| t.text.tertiary))
    });

    // Render the QR code inline at the bottom of the Companion section so expanding it never
    // overlaps the "Open in Native View" / "Get Companion App" rows or nests a second Popover.
    let qr_open = LocalSignal::new(false);
    let qr_trigger = Node::new()
        .test_id("docs-workbench-handoff-toggle")
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label("Open this page on your phone")
                .expanded(move || {
                    Some(if qr_open.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            let base = quiet_row(&theme)
                .width_pct(100.0)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(10.0)
                .padding_xy(8.0, 6.0);
            if qr_open.get() {
                base.bg(theme.state.active)
            } else {
                base
            }
        })
        .on_press(move |_| qr_open.set(!qr_open.get()))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " " | "Space") {
                cx.stop_propagation();
                qr_open.set(!qr_open.get());
            }
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .min_width_px(0.0)
                        .flex_shrink(1.0),
                )
                .child(icon(icons::SMARTPHONE, 14.0, move |t| {
                    if qr_open.get() { t.text.primary } else { t.text.secondary }
                }))
                .child(Text("Try on phone").style(move || {
                    let theme = use_theme();
                    text(theme.typography.label.size, 600, theme.text.primary)
                })),
        )
        .child(icon(icons::CHEVRON_DOWN, 13.0, |t| t.text.tertiary));

    let qr_inline = Show::new(
        move || qr_open.get(),
        move || {
            Node::new()
                .test_id("docs-workbench-handoff-panel")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding(12.0)
                        .margin_top(4.0)
                        .radius(control_radius(&theme))
                        .bg(surface::sidebar(&theme))
                        .border(1.0, theme.border.subtle)
                })
                .child(Match::new(
                    move || state.active_route(),
                    move |route: &DocsRoute| match state
                        .with_untracked(|s| s.config.public_url(route.as_str()))
                    {
                        Some(url) => AnyView::new(handoff_card(state, url)),
                        None => AnyView::empty(),
                    },
                ))
        },
    );

    Some(section(
        "Companion",
        Node::new()
            .test_id("docs-workbench-companion")
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
            .child(open_row)
            .child(download_row)
            .child(qr_trigger)
            .child(qr_inline),
    ))
}

/// Panel offset below the toggle's top edge, and the viewport margin it keeps when clamped.
fn panel(state: DocsState, open: LocalSignal<bool>) -> Node {
    let look = TabView::new(
        "docs-workbench-look",
        "Platform look",
        PlatformLook::ALL.into_iter().map(|l| TabItem::new(l, l.label())).collect(),
        move || state.platform_look(),
        move |l| state.set_platform_look(l),
    );
    let scale = TabView::new(
        "docs-workbench-text-scale",
        "Text size",
        TEXT_SCALES.into_iter().map(|(v, label)| TabItem::new(v, label)).collect(),
        move || (state.text_scale() * 100.0).round() as u16,
        move |v| state.set_text_scale(f32::from(v) / 100.0),
    );
    // The inspector switch drives a host overlay, so it exists only where the host has one.
    let has_inspector = state.with_untracked(|s| s.host_services.layout_inspector().is_some());
    let toggles = Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
        .child(switch_row(
            "docs-workbench-reduced-motion",
            "Reduce motion",
            move || state.reduced_motion(),
            move |on| state.set_reduced_motion(on),
        ))
        .child(has_inspector.then(|| {
            switch_row(
                "docs-workbench-inspector",
                "Layout inspector",
                move || state.inspector_open(),
                move |on| state.set_inspector_open(on),
            )
        }));
    let companion = companion_section(state, open);
    let native = state.config().native_package.map(|package| {
        let base = format!("cargo nv run -p {package}");
        let caption = Text(base.clone()).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 400, theme.text.secondary)
                .font_family(theme.typography.code.family.css())
                .padding_xy(8.0, 0.0)
        });
        let rows: Vec<AnyView> = std::iter::once(AnyView::new(caption))
            .chain(NATIVE_TARGETS.into_iter().map(|(label, flags)| command_row(state, label, flags, format!("{base} {flags}"))))
            .collect();
        section("Run natively", Node::new().style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0)).children(rows))
    });
    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
        .child(section("Appearance", ThemeModeControl::new()))
        .child(section("Platform look", look.tab_list()))
        .child(section("Text size", scale.tab_list()))
        .child(toggles)
        .child(companion)
        .child(native)
}

fn toggle_style(theme: &Theme, open: bool) -> TypedStyle {
    let bg = if open { theme.state.active } else { surface::sidebar(theme) };
    control(theme, bg).width_px(28.0).height_px(28.0).cursor(CursorKind::Pointer)
}

/// Navbar button opening the workbench popover (hidden on compact viewports).
#[component]
pub fn DocsWorkbench() -> impl View {
    let state = use_docs_state();
    // Grows with the text scale so the look tabs never clip.
    let popover = Popover::new("docs-workbench", "Workbench").width(move || 348.0 * state.text_scale().max(1.0));
    let open = popover.open_signal();
    // Turning the layout inspector on hands the page to its picker: close the popover so the next
    // click inspects the page instead of being spent on the click-away layer.
    create_effect(move || {
        if state.inspector_open() {
            open.set(false);
        }
    });
    let trigger = Node::new()
        .style(move || toggle_style(&use_theme(), open.get()))
        .child(icon(icons::SLIDERS, 16.0, |t| t.text.secondary));
    popover.build(trigger, move || panel(state, open)).show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1))
}
