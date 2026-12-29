//! Navbar workbench popover (`docs-workbench-toggle`): color theme (Auto / Light / Dark),
//! platform look, text size, reduced motion, layout inspector, and the site's native run commands.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{create_effect, Callback, LocalSignal};
use nativeview_style::{PlatformKind, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_ui::{
    external_link_modifier, link_href_modifier, use_theme, ListOption, PlatformLook,
    SegmentedControl, Switch, Theme, ThemeMode,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Show, Text, View};

use crate::primitives::qr::handoff_card;
use crate::primitives::{companion_open_url, Popover};
use crate::render::{focusable_mod, html_hard_nav_mod};
use crate::route::DocsRoute;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{
    control, control_radius, eyebrow, icon, quiet_row, surface, text, COMPACT_MAX_PX,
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

/// A settings row: a `nativeview_ui::Switch` (native OS toggle under `ADAPTIVE`) whose own label
/// leads and whose switch trails.
fn switch_row(
    test_id: &'static str,
    label: &'static str,
    on: impl Fn() -> bool + 'static,
    set: impl Fn(bool) + 'static,
) -> AnyView {
    AnyView::new(
        Switch::builder()
            .test_id(test_id)
            .checked(on)
            .label(label)
            .on_change(Callback::new(set))
            .nv_style(move || {
                Some(
                    quiet_row(&use_theme())
                        .width_pct(100.0)
                        .flex_row_reverse()
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding_xy(8.0, 6.0),
                )
            })
            .build(),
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
fn ThemeModeControl() -> impl View {
    let state = use_docs_state();
    let options = vec![
        ListOption::new(ThemeMode::System.as_str(), "Auto"),
        ListOption::new(ThemeMode::Light.as_str(), "Light"),
        ListOption::new(ThemeMode::Dark.as_str(), "Dark"),
    ];
    SegmentedControl::builder()
        .test_id("docs-theme-mode")
        .accessibility_label("Color theme")
        .options(options)
        .value(move || Some(Cow::Borrowed(state.theme_mode().as_str())))
        .on_change(Callback::new(move |val: String| {
            if let Some(mode) = ThemeMode::ALL.into_iter().find(|m| m.as_str() == val) {
                state.set_theme_mode(mode);
            }
        }))
        .build()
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
    if !config.branding.show_companion_handoff {
        return None;
    }
    config.site_url.as_ref()?;
    let companion_name = config.branding.companion_display_name().to_owned();
    let open_label = format!("Open in {companion_name}");
    let download_label = format!("Download {companion_name} Companion");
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

    let open_label_row = open_label.clone();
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
                        .aria(AriaProps::new().role(AriaRole::Link).label(open_label_row.clone()))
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
                                        .child(Text(open_label_row.clone()).style(move || {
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
            .aria(AriaProps::new().role(AriaRole::Link).label(download_label.clone()))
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
    let look_options: Vec<ListOption> = PlatformLook::ALL
        .into_iter()
        .map(|l| ListOption::new(l.as_str(), l.label()))
        .collect();
    let look = SegmentedControl::builder()
        .test_id("docs-workbench-look")
        .accessibility_label("Platform look")
        .options(look_options)
        .value(move || Some(Cow::Borrowed(state.platform_look().as_str())))
        .on_change(Callback::new(move |val: String| {
            if let Some(l) = PlatformLook::ALL.into_iter().find(|l| l.as_str() == val) {
                state.set_platform_look(l);
            }
        }))
        .build();
    let scale_options: Vec<ListOption> = TEXT_SCALES
        .into_iter()
        .map(|(v, label)| ListOption::new(v.to_string(), label))
        .collect();
    let scale = SegmentedControl::builder()
        .test_id("docs-workbench-text-scale")
        .accessibility_label("Text size")
        .options(scale_options)
        .value(move || Some(Cow::Owned(((state.text_scale() * 100.0).round() as u16).to_string())))
        .on_change(Callback::new(move |val: String| {
            if let Ok(v) = val.parse::<u16>() {
                state.set_text_scale(f32::from(v) / 100.0);
            }
        }))
        .build();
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
        let active = state.active_route();
        let route_flag = if active.as_str() == "/" {
            String::new()
        } else {
            format!(" --route {}", active.as_str())
        };
        let base = format!("cargo nv run -p {package}");
        let caption = Text(format!("{base}{route_flag}")).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 400, theme.text.secondary)
                .font_family(theme.typography.code.family.css())
                .padding_xy(8.0, 0.0)
        });
        let rows: Vec<AnyView> = std::iter::once(AnyView::new(caption))
            .chain(NATIVE_TARGETS.into_iter().map(|(label, flags)| {
                command_row(state, label, flags, format!("{base} {flags}{route_flag}"))
            }))
            .collect();
        section("Run natively", Node::new().style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0)).children(rows))
    });
    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
        .child(section("Appearance", ThemeModeControl::new()))
        .child(section("Platform look", look))
        .child(section("Text size", scale))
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
