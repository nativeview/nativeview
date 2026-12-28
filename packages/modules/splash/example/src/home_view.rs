//! Cove stacked wallet home screen (`ready == true`) with shared-element landing cards,
//! off-white rounded bottom sheet, transactions, splash diagnostics strip, and floating nav pill.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, SafeAreaInsets};
use nativeview_motion::{NodeMotionExt, Presence, PresenceMode, SlideInUp, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_splash::{SplashHandle, SplashMetrics, SplashState};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::shape::Corner;
use nativeview_tables::tables::{AriaRole, BoxShadow, ScrollAxes};
use nativeview_view::{view, AnyView, AriaProps, ScrollProps, View};

use crate::cards::{CovePalette, HandoffMode, SplashNavTab, WalletCard};
use crate::wallet_deck::stacked_wallet_deck;

fn format_splash_state(state: SplashState) -> &'static str {
    match state {
        SplashState::Visible => "Visible",
        SplashState::Hiding => "Hiding",
        SplashState::Hidden => "Hidden",
    }
}

fn action_pill(
    test_id: &'static str,
    icon: &'static str,
    label: &'static str,
    dark_mode: LocalSignal<bool>,
    action_note: LocalSignal<&'static str>,
    note_text: &'static str,
) -> impl View {
    view! {
        Node(
            test_id: test_id,
            aria: AriaProps::new().role(AriaRole::Button).label(label),
            style: move || {
                let pal = CovePalette::resolve(dark_mode.get());
                TypedStyle::row()
                    .flex_grow(1.0)
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .gap(6.0)
                    .height_px(40.0)
                    .radius(999.0)
                    .bg(pal.surface_card)
                    .border(1.0, pal.pill_border)
                    .box_shadows([BoxShadow::new(0.0, 2.0, 8.0, ColorRgba::rgba(15, 23, 42, 16).into())])
            },
            on_press: move |_| action_note.set(note_text),
        ) {
            Text(
                icon,
                style: move || {
                    let pal = CovePalette::resolve(dark_mode.get());
                    TypedStyle::new()
                        .color(pal.accent)
                        .font_size(14.0)
                        .font_weight(700)
                },
            )
            Text(
                label,
                style: move || {
                    let pal = CovePalette::resolve(dark_mode.get());
                    TypedStyle::new()
                        .color(pal.text_primary)
                        .font_size(13.0)
                        .font_weight(600)
                },
            )
        }
    }
}

fn transaction_row(
    badge_text: &'static str,
    badge_bg: ColorRgba,
    badge_fg: ColorRgba,
    merchant: &'static str,
    subtitle: &'static str,
    amount: &'static str,
    dark_mode: LocalSignal<bool>,
) -> impl View {
    view! {
        Node(
            style: TypedStyle::row()
                .width_pct(100.0)
                .align(FlexAlign::Center)
                .justify(FlexJustify::SpaceBetween)
                .padding_y(6.0),
        ) {
            Node(style: TypedStyle::row().align(FlexAlign::Center).gap(12.0)) {
                Node(
                    style: TypedStyle::row()
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .width_px(38.0)
                        .height_px(38.0)
                        .radius(12.0)
                        .bg(badge_bg),
                ) {
                    Text(
                        badge_text,
                        style: TypedStyle::new()
                            .color(badge_fg)
                            .font_size(13.0)
                            .font_weight(700),
                    )
                }
                Node(style: TypedStyle::col().gap(2.0)) {
                    Text(
                        merchant,
                        style: move || {
                            let pal = CovePalette::resolve(dark_mode.get());
                            TypedStyle::new()
                                .color(pal.text_primary)
                                .font_size(14.0)
                                .font_weight(600)
                        },
                    )
                    Text(
                        subtitle,
                        style: move || {
                            let pal = CovePalette::resolve(dark_mode.get());
                            TypedStyle::new()
                                .color(pal.text_secondary)
                                .font_size(12.0)
                                .font_weight(500)
                        },
                    )
                }
            }
            Text(
                amount,
                style: move || {
                    let pal = CovePalette::resolve(dark_mode.get());
                    TypedStyle::new()
                        .color(pal.text_primary)
                        .font_size(14.0)
                        .font_weight(700)
                },
            )
        }
    }
}

fn mode_button(
    test_id: &'static str,
    label: &'static str,
    mode: HandoffMode,
    handoff_mode: LocalSignal<HandoffMode>,
    dark_mode: LocalSignal<bool>,
    ready: LocalSignal<bool>,
) -> impl View {
    view! {
        Node(
            test_id: test_id,
            aria: AriaProps::new().role(AriaRole::Button).label(label),
            style: move || {
                let pal = CovePalette::resolve(dark_mode.get());
                let active = handoff_mode.get() == mode;
                let bg = if active { pal.accent } else { pal.surface_subtle };
                TypedStyle::row()
                    .flex_grow(1.0)
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .height_px(28.0)
                    .padding_x(8.0)
                    .radius(999.0)
                    .bg(bg)
            },
            on_press: move |_| {
                handoff_mode.set(mode);
                ready.set(false);
            },
        ) {
            Text(
                label,
                style: move || {
                    let pal = CovePalette::resolve(dark_mode.get());
                    let active = handoff_mode.get() == mode;
                    let fg = if active { ColorRgba::rgb(255, 255, 255) } else { pal.text_primary };
                    TypedStyle::new()
                        .color(fg)
                        .font_size(11.0)
                        .font_weight(600)
                },
            )
        }
    }
}

/// Renders the floating white rounded bottom navigation pill (`Home`, `Cards`, `Pay`, `Profile`).
fn nav_pill_bar(active_nav: LocalSignal<SplashNavTab>, dark_mode: LocalSignal<bool>) -> impl View {
    let nav_items: Vec<AnyView> = SplashNavTab::ALL
        .into_iter()
        .map(|tab| {
            AnyView::new(view! {
                Node(
                    test_id: tab.test_id(),
                    aria: AriaProps::new().role(AriaRole::Tab).label(tab.label()),
                    style: move || {
                        let pal = CovePalette::resolve(dark_mode.get());
                        let selected = active_nav.get() == tab;
                        TypedStyle::row()
                            .flex_grow(1.0)
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::Center)
                            .height_px(34.0)
                            .radius(999.0)
                            .bg(if selected { pal.accent } else { ColorRgba::TRANSPARENT })
                    },
                    on_press: move |_| active_nav.set(tab),
                ) {
                    Text(
                        tab.label(),
                        style: move || {
                            let pal = CovePalette::resolve(dark_mode.get());
                            let selected = active_nav.get() == tab;
                            TypedStyle::new()
                                .color(if selected { ColorRgba::rgb(255, 255, 255) } else { pal.text_secondary })
                                .font_size(12.0)
                                .font_weight(600)
                        },
                    )
                }
            })
        })
        .collect();

    view! {
        Node(
            test_id: "cove-bottom-nav",
            style: move || {
                let pal = CovePalette::resolve(dark_mode.get());
                TypedStyle::row()
                    .width_pct(100.0)
                    .align(FlexAlign::Center)
                    .padding_xy(6.0, 5.0)
                    .radius(999.0)
                    .bg(pal.surface_card)
                    .border(1.0, pal.pill_border)
                    .box_shadows([BoxShadow::new(0.0, 6.0, 18.0, ColorRgba::rgba(15, 23, 42, 24).into())])
            },
        ) {
            {nav_items}
        }
    }
}

/// Renders the Cove stacked wallet home screen (`ready == true`).
pub fn home_screen(
    splash: SplashHandle,
    ready: LocalSignal<bool>,
    selected_card: LocalSignal<WalletCard>,
    active_nav: LocalSignal<SplashNavTab>,
    dark_mode: LocalSignal<bool>,
    handoff_mode: LocalSignal<HandoffMode>,
) -> impl View {
    let action_note = LocalSignal::new("");
    let splash_for_diag = splash;

    view! {
        Node(
            test_id: "cove-home-screen",
            with: ScrollProps::new().axes(ScrollAxes::Vertical),
            style: move || {
                let pal = CovePalette::resolve(dark_mode.get());
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(pal.cobalt)
                    .linear_gradient(
                        180.0,
                        vec![
                            GradientStop::new(0.0, pal.cobalt),
                            GradientStop::new(1.0, pal.cobalt_deep),
                        ],
                    )
            },
        ) {
            // Top cobalt header + stacked wallet
            Node(
                style: move || {
                    let safe = use_trait::<SafeAreaInsets>();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .padding_top(16.0 + safe.top)
                        .padding_x(18.0)
                        .padding_bottom(14.0)
                        .gap(12.0)
                },
            ) {
                // Top bar: avatar + greeting + theme & replay buttons
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween),
                ) {
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(10.0)) {
                        Node(
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::Center)
                                .width_px(36.0)
                                .height_px(36.0)
                                .radius(18.0)
                                .bg(ColorRgba::rgb(255, 197, 172)),
                        ) {
                            Text(
                                "SR",
                                style: TypedStyle::new()
                                    .color(ColorRgba::rgb(59, 26, 14))
                                    .font_size(13.0)
                                    .font_weight(700),
                            )
                        }
                        Text(
                            "Good morning, Sam",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(255, 255, 255))
                                .font_size(15.0)
                                .font_weight(600),
                        )
                    }

                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                        Node(
                            test_id: "cove-theme-btn",
                            aria: AriaProps::new().role(AriaRole::Button).label("Toggle dark mode"),
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::Center)
                                .width_px(34.0)
                                .height_px(34.0)
                                .radius(17.0)
                                .bg(ColorRgba::rgba(255, 255, 255, 36))
                                .border(1.0, ColorRgba::rgba(255, 255, 255, 52)),
                            on_press: move |_| dark_mode.set(!dark_mode.peek()),
                        ) {
                            Text(
                                "◐",
                                style: TypedStyle::new()
                                    .color(ColorRgba::rgb(255, 255, 255))
                                    .font_size(15.0)
                                    .font_weight(600),
                            )
                        }
                        Node(
                            test_id: "cove-replay-btn",
                            aria: AriaProps::new().role(AriaRole::Button).label("Replay splash"),
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::Center)
                                .width_px(34.0)
                                .height_px(34.0)
                                .radius(17.0)
                                .bg(ColorRgba::rgba(255, 255, 255, 44))
                                .border(1.0, ColorRgba::rgba(255, 255, 255, 68)),
                            on_press: move |_| ready.set(false),
                        ) {
                            Text(
                                "↻",
                                style: TypedStyle::new()
                                    .color(ColorRgba::rgb(255, 255, 255))
                                    .font_size(16.0)
                                    .font_weight(700),
                            )
                        }
                    }
                }

                // Balance block
                Node(style: TypedStyle::col().gap(2.0).padding_left(2.0)) {
                    Text(
                        "Total balance",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgba(255, 255, 255, 192))
                            .font_size(12.0)
                            .font_weight(500),
                    )
                    Text(
                        "$15,690.40",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(255, 255, 255))
                            .font_size(32.0)
                            .font_weight(700)
                            .letter_spacing(-0.9),
                    )
                    Text(
                        move || {
                            let note = action_note.get();
                            if note.is_empty() {
                                format!("incl. €410.25 · {}", selected_card.get().detail_caption())
                            } else {
                                format!("incl. €410.25 · {note}")
                            }
                        },
                        style: TypedStyle::new()
                            .color(ColorRgba::rgba(255, 255, 255, 186))
                            .font_size(11.0)
                            .font_weight(500),
                    )
                }

                // Stacked 3-card wallet
                {stacked_wallet_deck(selected_card)}
            }

            // Off-white rounded bottom sheet entering via Presence / SlideInUp
            {Presence::show(PresenceMode::Sync, move || ready.get(), move || {
                let splash_diag = splash_for_diag.clone();
                view! {
                    Node(
                        test_id: "cove-bottom-sheet",
                        entering: SlideInUp::by(26.0).opacity(0.0).spring(SpringSpec::snappy()),
                        style: move || {
                            let pal = CovePalette::resolve(dark_mode.get());
                            let safe = use_trait::<SafeAreaInsets>();
                            TypedStyle::col()
                                .flex_grow(1.0)
                                .justify(FlexJustify::SpaceBetween)
                                .width_pct(100.0)
                                .corner_radius(Corner::TopLeft, 28.0)
                                .corner_radius(Corner::TopRight, 28.0)
                                .bg(pal.sheet_bg)
                                .padding_top(18.0)
                                .padding_x(18.0)
                                .padding_bottom(22.0 + safe.bottom)
                                .gap(14.0)
                        },
                    ) {
                        Node(style: TypedStyle::col().width_pct(100.0).gap(14.0)) {
                            // Action pill row: + Add, ↗ Send, ••• More
                            Node(style: TypedStyle::row().width_pct(100.0).gap(10.0)) {
                                {action_pill("cove-action-add", "+", "Add", dark_mode, action_note, "Quick deposit ready")}
                                {action_pill("cove-action-send", "↗", "Send", dark_mode, action_note, "Transfer to Sam or contact")}
                                {action_pill("cove-action-more", "•••", "More", dark_mode, action_note, "Card limits & virtual PANs")}
                            }

                            // Today header + transactions card
                            Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
                                Node(
                                    style: TypedStyle::row()
                                        .width_pct(100.0)
                                        .align(FlexAlign::Center)
                                        .justify(FlexJustify::SpaceBetween)
                                        .padding_x(2.0),
                                ) {
                                    Text(
                                        "Today",
                                        style: move || {
                                            let pal = CovePalette::resolve(dark_mode.get());
                                            TypedStyle::new()
                                                .color(pal.text_primary)
                                                .font_size(15.0)
                                                .font_weight(700)
                                        },
                                    )
                                    Text(
                                        "See all",
                                        style: move || {
                                            let pal = CovePalette::resolve(dark_mode.get());
                                            TypedStyle::new()
                                                .color(pal.accent)
                                                .font_size(12.0)
                                                .font_weight(600)
                                        },
                                    )
                                }

                                Node(
                                    style: move || {
                                        let pal = CovePalette::resolve(dark_mode.get());
                                        TypedStyle::col()
                                            .width_pct(100.0)
                                            .radius(18.0)
                                            .bg(pal.surface_card)
                                            .border(1.0, pal.pill_border)
                                            .padding_xy(14.0, 6.0)
                                            .box_shadows([BoxShadow::new(0.0, 2.0, 10.0, ColorRgba::rgba(15, 23, 42, 14).into())])
                                    },
                                ) {
                                    {transaction_row(
                                        "CB",
                                        ColorRgba::rgb(254, 243, 199),
                                        ColorRgba::rgb(180, 83, 9),
                                        "Corner Bakery",
                                        "Coffee · 8:12 am",
                                        "-$6.80",
                                        dark_mode,
                                    )}
                                    Node(
                                        style: move || {
                                            let pal = CovePalette::resolve(dark_mode.get());
                                            TypedStyle::new().width_pct(100.0).height_px(1.0).bg(pal.divider)
                                        },
                                    ) {}
                                    {transaction_row(
                                        "M",
                                        ColorRgba::rgb(219, 234, 254),
                                        ColorRgba::rgb(29, 66, 255),
                                        "Metro",
                                        "Monthly pass · Dec 8",
                                        "-$40.00",
                                        dark_mode,
                                    )}
                                }
                            }

                            // Compact splash diagnostics & handoff controls strip
                            Node(
                                test_id: "cove-splash-controls",
                                style: move || {
                                    let pal = CovePalette::resolve(dark_mode.get());
                                    TypedStyle::col()
                                        .width_pct(100.0)
                                        .radius(16.0)
                                        .bg(pal.surface_card)
                                        .border(1.0, pal.pill_border)
                                        .padding_xy(12.0, 10.0)
                                        .gap(8.0)
                                },
                            ) {
                                Text(
                                    move || {
                                        let state = splash_diag.state().unwrap_or(SplashState::Hidden);
                                        let metrics = splash_diag.metrics().unwrap_or_else(|_| SplashMetrics::empty());
                                        let mode = handoff_mode.get();
                                        let exit = mode.to_exit();
                                        if metrics.has_icon_rect {
                                            format!(
                                                "Splash: {} · {} ({}ms) · icon {:.0}x{:.0}",
                                                format_splash_state(state),
                                                mode.label(),
                                                exit.duration_ms,
                                                metrics.icon_width,
                                                metrics.icon_height
                                            )
                                        } else {
                                            format!(
                                                "Splash: {} · {} ({}ms) · centered mark",
                                                format_splash_state(state),
                                                mode.label(),
                                                exit.duration_ms
                                            )
                                        }
                                    },
                                    test_id: "cove-splash-state",
                                    style: move || {
                                        let pal = CovePalette::resolve(dark_mode.get());
                                        TypedStyle::new()
                                            .color(pal.text_secondary)
                                            .font_size(11.0)
                                            .font_weight(600)
                                    },
                                )
                                Node(style: TypedStyle::row().width_pct(100.0).gap(6.0)) {
                                    {mode_button("cove-mode-instant", "Replay (Instant)", HandoffMode::Instant, handoff_mode, dark_mode, ready)}
                                    {mode_button("cove-mode-fade", "Fade", HandoffMode::Fade, handoff_mode, dark_mode, ready)}
                                    {mode_button("cove-mode-scale-fade", "ScaleFade", HandoffMode::ScaleFade, handoff_mode, dark_mode, ready)}
                                }
                            }
                        }

                        // Floating white rounded bottom navigation pill
                        {nav_pill_bar(active_nav, dark_mode)}
                    }
                }
            })}
        }
    }
}
