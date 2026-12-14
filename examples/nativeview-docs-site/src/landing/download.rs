//! Native View Companion Shell download page (`/download`).
//!
//! Lists all 5 Companion Shell platforms (macOS `.dmg`, iOS TestFlight, Android `.apk`,
//! Windows `.msix`, Linux `.AppImage`) with GitHub Releases links and `cargo nv dev --companion`
//! local pairing instructions.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, DocsState, focusable_mod, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Separator, external_link_modifier, link_href_modifier, with_pressable_states,
    with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::landing::{PillBadge, SiteFooter, hard_nav_link_mod};
use crate::site::GITHUB_REPO_URL;

fn github_releases_url() -> String {
    format!("{}/releases", GITHUB_REPO_URL.trim_end_matches('/'))
}

fn github_latest_release_url() -> String {
    format!("{}/releases/latest", GITHUB_REPO_URL.trim_end_matches('/'))
}

struct CompanionPlatform {
    id: &'static str,
    name: &'static str,
    format_badge: &'static str,
    host_stack: &'static str,
    artifact: &'static str,
    details: &'static str,
    cta_label: &'static str,
}

const PLATFORMS: [CompanionPlatform; 5] = [
    CompanionPlatform {
        id: "macos",
        name: "macOS",
        format_badge: ".dmg · Universal",
        host_stack: "AppKit (macos-shell)",
        artifact: "NativeViewCompanion-v<ver>-universal.dmg",
        details: "Universal arm64 + x86_64 disk image. Registers the nv:// URL scheme, nativeview.org Universal Links, and Cmd+Shift+K Dev Sheet.",
        cta_label: "Download macOS .dmg ↗",
    },
    CompanionPlatform {
        id: "ios",
        name: "iOS",
        format_badge: "TestFlight · .ipa",
        host_stack: "UIKit (ios-shell)",
        artifact: "TestFlight build + ios-sim .app.zip",
        details: "Distributed via TestFlight for physical devices (with Simulator .app.zip on Releases). Supports camera QR scanning, Universal Links, and shake-to-open Dev Sheet.",
        cta_label: "iOS TestFlight & Releases ↗",
    },
    CompanionPlatform {
        id: "android",
        name: "Android",
        format_badge: ".apk · Multi-ABI",
        host_stack: "Jetpack Compose (standard-android)",
        artifact: "NativeViewCompanion-v<ver>.apk (+ .aab)",
        details: "Multi-ABI arm64-v8a + x86_64 package. Handles nv:// intents, verified Android App Links for nativeview.org, camera QR scanning, and shake Dev Sheet.",
        cta_label: "Download Android .apk ↗",
    },
    CompanionPlatform {
        id: "windows",
        name: "Windows",
        format_badge: ".msix · x64",
        host_stack: "Win32 + Direct2D (windows-shell)",
        artifact: "NativeViewCompanion-v<ver>-x64.msix (+ .zip)",
        details: "Packaged MSIX installer and portable zip archive. Registers the nv:// protocol handler, single-instance URI forwarding, and Ctrl+Shift+K Dev Sheet.",
        cta_label: "Download Windows .msix ↗",
    },
    CompanionPlatform {
        id: "linux",
        name: "Linux",
        format_badge: ".AppImage · x86_64 / aarch64",
        host_stack: "GTK4 (gtk-shell)",
        artifact: "NativeViewCompanion-v<ver>-{x86_64,aarch64}.AppImage",
        details: "Self-contained AppImage with x-scheme-handler/nv desktop integration, camera QR scanning, and Ctrl+Shift+K Dev Sheet.",
        cta_label: "Download Linux .AppImage ↗",
    },
];

const DEV_COMMANDS: [(&str, &str, &str); 3] = [
    (
        "download-cmd-default",
        "Start dev server and open installed Companion on this host",
        "cargo nv dev --companion",
    ),
    (
        "download-cmd-ios-sim",
        "Target an installed Companion build on iOS Simulator",
        "cargo nv dev --companion-target ios-sim",
    ),
    (
        "download-cmd-android",
        "Target an installed Companion build on Android Emulator or device",
        "cargo nv dev --companion-target android",
    ),
];

fn platform_card(state: DocsState, spec: &'static CompanionPlatform, latest_url: &str) -> AnyView {
    let mut link_mods = hard_nav_link_mod(latest_url.to_owned());
    link_mods.extend_list(external_link_modifier(latest_url));

    AnyView::new(
        Node::new()
            .test_id(format!("download-card-{}", spec.id))
            .style(move || {
                let theme = state.theme();
                TypedStyle::new()
                    .min_width_px(0.0)
                    .flex_col()
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(16.0)
                    .padding(20.0)
                    .radius(12.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default)
            })
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(10.0))
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(8.0),
                            )
                            .child(Text(spec.name).style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .font_size(17.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            }))
                            .child(PillBadge::new(spec.format_badge.to_owned()).accent(true)),
                    )
                    .child(Text(spec.host_stack).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(theme.text.secondary)
                    }))
                    .child(Text(spec.details).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(13.0)
                            .color(theme.text.secondary)
                            .line_height_ratio(1.55)
                    }))
                    .child(
                        Node::new()
                            .style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .padding_xy(10.0, 6.0)
                                    .radius(6.0)
                                    .bg(theme.surface.subtle)
                                    .border(1.0, theme.border.subtle)
                            })
                            .child(Text(spec.artifact).style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .font_size(11.5)
                                    .color(theme.text.primary)
                                    .font_family(theme.typography.code.family.css())
                            })),
                    ),
            )
            .child(
                Node::new()
                    .test_id(format!("download-link-{}", spec.id))
                    .aria(AriaProps::new().role(AriaRole::Link).label(spec.cta_label))
                    .with(focusable_mod())
                    .with(link_mods)
                    .style(move || {
                        let theme = state.theme();
                        with_pressable_states(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::Center)
                                .align_items(FlexAlign::Center)
                                .padding_xy(12.0, 8.0)
                                .radius(8.0)
                                .bg(theme.surface.raised)
                                .border(1.0, theme.border.default)
                                .cursor(CursorKind::Pointer),
                            &theme,
                            theme.surface.raised,
                            false,
                        )
                    })
                    .child(Text(spec.cta_label).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(theme.text.primary)
                    })),
            ),
    )
}

fn cli_command_row(
    state: DocsState,
    key: &'static str,
    caption: &'static str,
    command: &'static str,
) -> AnyView {
    let copied = move || {
        state
            .signals
            .copied_code_key()
            .with(|k| k.as_deref() == Some(key))
    };
    AnyView::new(
        Node::new()
            .test_id(key)
            .aria(AriaProps::new().role(AriaRole::Button).label(format!("Copy {command}")))
            .with(focusable_mod())
            .style(move || {
                let theme = state.theme();
                with_subtle_nav_states(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0)
                        .padding_xy(14.0, 10.0)
                        .radius(8.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.subtle)
                        .cursor(CursorKind::Pointer),
                    &theme,
                    false,
                )
            })
            .on_press(move |_| {
                state.copy_code(key, command);
            })
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(3.0).min_width_px(0.0).flex_shrink(1.0))
                    .child(Text(command).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(theme.text.primary)
                            .font_family(theme.typography.code.family.css())
                    }))
                    .child(Text(caption).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .color(theme.text.secondary)
                    })),
            )
            .child(Text(move || if copied() { "Copied" } else { "Copy" }).style(move || {
                let theme = state.theme();
                let fg = if copied() {
                    theme.status.success.text
                } else {
                    theme.text.secondary
                };
                TypedStyle::new().font_size(12.0).font_weight(600).color(fg)
            })),
    )
}

/// Public Companion Shell download page rendered at `/download`.
#[component]
pub fn DownloadPage() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let pairing_href = config.resolve_href("/docs/interop/live-pairing");

    let releases_url = github_releases_url();
    let latest_release_url = github_latest_release_url();

    let mut releases_mods = hard_nav_link_mod(releases_url.clone());
    releases_mods.extend_list(external_link_modifier(&releases_url));

    let mut repo_mods = hard_nav_link_mod(GITHUB_REPO_URL.to_owned());
    repo_mods.extend_list(external_link_modifier(GITHUB_REPO_URL));

    let mut signpath_io_mods = hard_nav_link_mod("https://signpath.io".to_owned());
    signpath_io_mods.extend_list(external_link_modifier("https://signpath.io"));

    let mut signpath_org_mods = hard_nav_link_mod("https://signpath.org".to_owned());
    signpath_org_mods.extend_list(external_link_modifier("https://signpath.org"));

    let cards: Vec<AnyView> = PLATFORMS
        .iter()
        .map(|spec| platform_card(state, spec, &latest_release_url))
        .collect();

    let cmd_rows: Vec<AnyView> = DEV_COMMANDS
        .iter()
        .map(|&(key, caption, cmd)| cli_command_row(state, key, caption, cmd))
        .collect();

    let grid_tracks = vec![GridTrack::Repeat(
        3,
        GridSingleTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(1.0)),
    )];
    let grid_tracks_md = vec![GridTrack::Repeat(
        2,
        GridSingleTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(1.0)),
    )];

    Node::new()
        .test_id("download-page")
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .padding_x(32.0)
                .padding_top(48.0)
                .padding_bottom(64.0)
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
                .at(
                    MediaQuery::max_width(959),
                    RowPatch::new().padding_x(16.0).padding_top(32.0),
                )
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .max_width_px(1120.0)
                        .flex_col()
                        .gap(40.0),
                )
                // Header
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(14.0).max_width_px(760.0))
                        .child(Text("COMPANION SHELL").style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .font_size(11.5)
                                .font_weight(700)
                                .letter_spacing(0.8)
                                .color(theme.text.link)
                        }))
                        .child(
                            Node::new()
                                .test_id("download-hero-h1")
                                .aria(AriaProps::new().role(AriaRole::Heading).level(1u8))
                                .child(Text("Download Native View Companion").style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(34.0)
                                        .font_weight(700)
                                        .letter_spacing(-0.8)
                                        .line_height_ratio(1.12)
                                        .color(theme.text.primary)
                                })),
                        )
                        .child(
                            Text("Open https://nativeview.org URLs on real native OS views (UIKit, AppKit, Jetpack Compose, Win32/Direct2D, GTK4) or pair directly with a local cargo nv dev session over QUIC and WebSocket.")
                                .style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(15.0)
                                        .color(theme.text.secondary)
                                        .line_height_ratio(1.6)
                                }),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .align_items(FlexAlign::Center)
                                        .gap(10.0)
                                        .margin_top(4.0),
                                )
                                .child(
                                    Node::new()
                                        .test_id("download-all-releases")
                                        .aria(AriaProps::new().role(AriaRole::Link).label("GitHub Releases"))
                                        .with(focusable_mod())
                                        .with(releases_mods)
                                        .style(move || {
                                            let theme = state.theme();
                                            with_pressable_states(
                                                TypedStyle::new()
                                                    .padding_xy(14.0, 8.0)
                                                    .radius(8.0)
                                                    .bg(theme.text.primary)
                                                    .cursor(CursorKind::Pointer),
                                                &theme,
                                                theme.text.primary,
                                                true,
                                            )
                                        })
                                        .child(Text("GitHub Releases ↗").style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .font_weight(600)
                                                .color(theme.surface.canvas)
                                        })),
                                )
                                .child(
                                    Node::new()
                                        .test_id("download-pairing-guide")
                                        .aria(AriaProps::new().role(AriaRole::Link).label("Live Pairing Guide"))
                                        .with(focusable_mod())
                                        .with(link_href_modifier(pairing_href))
                                        .on_press(move |_| {
                                            navigate_to(state, DocsRoute::new("/docs/interop/live-pairing"));
                                        })
                                        .style(move || {
                                            let theme = state.theme();
                                            with_pressable_states(
                                                TypedStyle::new()
                                                    .padding_xy(14.0, 8.0)
                                                    .radius(8.0)
                                                    .bg(theme.surface.base)
                                                    .border(1.0, theme.border.default)
                                                    .cursor(CursorKind::Pointer),
                                                &theme,
                                                theme.surface.base,
                                                false,
                                            )
                                        })
                                        .child(Text("Live Pairing Docs →").style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        })),
                                ),
                        ),
                )
                // All 5 Platforms Grid
                .child(
                    Node::new()
                        .test_id("download-platforms-grid")
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .display_grid()
                                .grid_cols(grid_tracks)
                                .gap(16.0)
                                .at_with(MediaQuery::max_width(1023), move |p| {
                                    p.grid_cols(grid_tracks_md.clone())
                                })
                                .at_with(MediaQuery::max_width(639), |p| {
                                    p.grid_cols(vec![GridTrack::Fr(1.0)])
                                }),
                        )
                        .children(cards),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(6.0))
                        .child(
                            Text("Every GitHub Release publishes SHA256SUMS.txt and build provenance attestations alongside all 5 platform binaries.")
                                .style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(12.5)
                                        .color(theme.text.secondary)
                                }),
                        )
                        .child(
                            Node::new()
                                .test_id("download-signpath-attribution")
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .align_items(FlexAlign::Center)
                                        .gap(4.0),
                                )
                                .child(
                                    Text("Free code signing for Windows binaries provided by").style(move || {
                                        let theme = state.theme();
                                        TypedStyle::new()
                                            .font_size(12.5)
                                            .color(theme.text.secondary)
                                    }),
                                )
                                .child(
                                    Node::new()
                                        .aria(AriaProps::new().role(AriaRole::Link).label("SignPath.io"))
                                        .with(focusable_mod())
                                        .with(signpath_io_mods)
                                        .child(Text("SignPath.io").style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(12.5)
                                                .font_weight(500)
                                                .color(theme.text.link)
                                        })),
                                )
                                .child(
                                    Text(", certificate by").style(move || {
                                        let theme = state.theme();
                                        TypedStyle::new()
                                            .font_size(12.5)
                                            .color(theme.text.secondary)
                                    }),
                                )
                                .child(
                                    Node::new()
                                        .aria(
                                            AriaProps::new()
                                                .role(AriaRole::Link)
                                                .label("SignPath Foundation"),
                                        )
                                        .with(focusable_mod())
                                        .with(signpath_org_mods)
                                        .child(Text("SignPath Foundation").style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(12.5)
                                                .font_weight(500)
                                                .color(theme.text.link)
                                        })),
                                )
                                .child(Text(".").style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(12.5)
                                        .color(theme.text.secondary)
                                })),
                        ),
                )
                .child(Separator::new())
                // Local development section: `cargo nv dev --companion`
                .child(
                    Node::new()
                        .test_id("download-cli-section")
                        .style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(16.0)
                                .padding(24.0)
                                .radius(14.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        })
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(6.0))
                                .child(Text("Local development with cargo nv dev --companion").style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(19.0)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                }))
                                .child(
                                    Text("Pass --companion to cargo nv dev (or press [c] in a running dev terminal) to open the installed Companion Shell with the live nv://pair URI—no per-app native host compilation required. On mobile devices, scan the terminal QR code from the Companion camera scanner.")
                                        .style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(13.5)
                                                .color(theme.text.secondary)
                                                .line_height_ratio(1.6)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
                                .children(cmd_rows),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                                .child(
                                    Node::new()
                                        .aria(AriaProps::new().role(AriaRole::Link).label("Source repository"))
                                        .with(focusable_mod())
                                        .with(repo_mods)
                                        .child(Text("Build from source on GitHub ↗").style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(12.5)
                                                .font_weight(500)
                                                .color(theme.text.link)
                                        })),
                                ),
                        ),
                )
                .child(SiteFooter::new()),
        )
}
