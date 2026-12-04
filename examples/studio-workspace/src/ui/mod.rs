//! Dioxus 0.7 `rsx!` shell for **Aether Workspace** + docked **NV Studio** meta-workbench.
//!
//! Powered by shared `nativeview-ui` components on the unified OKLCH [`nativeview_ui::Theme`] (Studio brand,
//! OS-following polarity, per-workspace accent), `nativeview-router` typed navigation, `nativeview-host-services`
//! capability modules (`nativeview-clipboard`, `nativeview-system-env`), the Environment [`TraitProvider`], and a
//! fine-grained [`StudioStore`] of per-domain signals: every view is a component that subscribes
//! only to the domains it reads.

mod board;
mod channels;
mod chrome;
mod collab;
pub mod docs;
pub mod islands;
mod islands_view;
mod metrics;
pub(crate) mod native_views;
pub mod palette;
pub mod store;
pub mod stream;
pub mod studio;
pub(crate) mod style;
pub mod workbench;

use std::sync::{Arc, Mutex};

use dioxus_core::{provide_root_context, try_consume_context, use_drop};
use nativeview_abi::ColorRgba;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::traits::{TraitProvider, use_environment, use_trait};
use nativeview_dioxus::use_direct_host;
use nativeview_interop::ContrastLevel;
use nativeview_interop::traits::{ColorScheme, HighContrast, SizeClass};
use nativeview_router::Routable;
use nativeview_sync_dioxus::{RoomProvider, use_presence};
use nativeview_ui::{
    Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutHint, ShortcutProvider, ShortcutSpec,
    ThemeProvider, use_platform_key_style, use_shortcut,
};

use crate::collab::{StudioPeerMeta, StudioSyncController};
use crate::direct_host::{self, StudioDirectHostBridge};
use crate::sdk::StudioHostServices;
use crate::state::{ActiveView, ChannelKind, WorkspaceState};
use crate::theme::{LayoutMetrics, badge_min_w, studio_theme};
use crate::traits::{StudioAccentTrait, resolve_studio_layout, size_class_label};
use board::BoardView;
use channels::ChannelView;
use chrome::{DesktopSidebar, MobileChrome, RouteNavBar};
use collab::{LiveCollabBar, OnlineRoster, RemoteCursorsOverlay};
use docs::DocsView;
use islands_view::IslandsView;
use metrics::MetricsView;
use palette::CommandPalette;
use store::{SharedWorkspace, StudioStore, use_studio};
use stream::Stream100kPanel;
use studio::StudioPanel;
use style::{
    StudioStyleExt, data_attrs, fixed_dims, row_center, text_style, use_studio_style,
};
use workbench::WorkbenchView;

#[component]
pub fn StudioWorkspaceApp() -> Element {
    nativeview_dioxus::render_probe::record_render("StudioWorkspaceApp");
    let store = dioxus_core::use_hook(|| {
        let backing = try_consume_context::<SharedWorkspace>()
            .unwrap_or_else(|| Arc::new(Mutex::new(WorkspaceState::default())));
        let services = try_consume_context::<Arc<StudioHostServices>>()
            .unwrap_or_else(|| Arc::new(StudioHostServices::new()));
        StudioStore::mount(backing, services)
    });
    let sync_ctrl = dioxus_core::use_hook(|| {
        let ctrl = StudioSyncController::mount_from_pending();
        provide_root_context(ctrl);
        ctrl
    });
    use_drop(move || {
        sync_ctrl.close();
    });

    rsx! {
        RoomProvider {
            room: sync_ctrl.room(),
            StudioDirectHostBridge {}
            if store.owns_traits() {
                TraitProvider {
                    store: store.traits(),
                    StudioShell {
                        local_meta: sync_ctrl.local_meta(),
                        live_sync: sync_ctrl.is_live_network(),
                    }
                }
            } else {
                StudioShell {
                    local_meta: sync_ctrl.local_meta(),
                    live_sync: sync_ctrl.is_live_network(),
                }
            }
        }
    }
}

#[component]
fn StudioGlobalShortcuts() -> Element {
    let store = use_studio();
    let host = use_direct_host();
    let platform = use_platform_key_style();
    let host_primary = host.clone();
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            store.update(|st| st.toggle_palette());
            let services = store.services();
            direct_host::haptic_selection(Some(&host_primary), Some(services.slots()));
        },
    );
    let alt_mod = match platform {
        PlatformKeyStyle::Apple => ModFlags::CTRL,
        PlatformKeyStyle::Standard => ModFlags::META,
    };
    use_shortcut(
        ShortcutSpec::physical(alt_mod, PhysicalKeyCode::KeyK),
        move || {
            store.update(|st| st.toggle_palette());
            let services = store.services();
            direct_host::haptic_selection(Some(&host), Some(services.slots()));
        },
    );
    rsx! {}
}

/// Resolves the Studio theme (OS polarity + workspace accent/density/radius) and lays out the
/// panes. Subscribes to `nav`, `route`, `style`, and `chrome` only (never presence signals).
#[component]
fn StudioShell(local_meta: StudioPeerMeta, live_sync: bool) -> Element {
    nativeview_dioxus::render_probe::record_render("StudioShell");
    let store = use_studio();
    let presence = use_presence(move || local_meta);
    let size_class = use_trait::<SizeClass>();
    let accent = use_trait::<StudioAccentTrait>();
    let os = Appearance {
        scheme: use_trait::<ColorScheme>(),
        contrast: if use_trait::<HighContrast>() {
            ContrastLevel::High
        } else {
            ContrastLevel::Standard
        },
    };
    let trait_env = use_environment();

    let config = store.style.read().config;
    let panel_open = store.chrome.read().panel_open;
    let theme = studio_theme(&config, accent, os);
    let m = LayoutMetrics::from_studio(&config);
    let resolved = resolve_studio_layout(&trait_env, m);
    let (is_mobile, compact_header) = (resolved.is_mobile, resolved.compact_header);

    let nav = store.nav.read();
    let (active_view, palette_open, mobile_studio_open) =
        (nav.active_view, nav.palette_open, nav.mobile_studio_open);
    drop(nav);
    let route_path = store.route.read().route.to_path();

    let root_attrs = data_attrs([
        ("layout-engine", config.layout_engine.as_str().to_owned()),
        (
            "viewport-mode",
            if is_mobile {
                "mobile-portrait"
            } else {
                "desktop"
            }
            .to_owned(),
        ),
        ("size-class", size_class_label(size_class).to_owned()),
        ("active-route", route_path),
    ]);
    let root_style = TypedStyle::new()
        .width_pct(100.0)
        .height_pct(100.0)
        .flex_direction(if is_mobile {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        })
        .bg(theme.surface.canvas);

    let workspace_content = rsx! {
        if is_mobile {
            MobileChrome {}
            if mobile_studio_open {
                StudioPanel { mobile: true }
            }
        } else {
            DesktopSidebar {}
        }

        CenterWorkspace {
            pad: resolved.center_pad,
            compact_header,
            is_mobile,
            active_view,
            palette_open,
        }

        if !is_mobile && panel_open {
            StudioPanel { mobile: false }
        }

        RemoteCursorsOverlay {}
    };

    if live_sync {
        rsx! {
            ThemeProvider {
                theme,
                ShortcutProvider {
                    StudioGlobalShortcuts {}
                    view {
                        test_id: "workspace-root",
                        accessibility_label: "Aether Studio Workspace",
                        nv_table: root_attrs,
                        nv_style: root_style,
                        onpointermove: move |ev| {
                            presence.set_cursor(ev.data.x, ev.data.y);
                        },
                        onpointerleave: move |_| {
                            presence.clear_cursor();
                        },
                        {workspace_content}
                    }
                }
            }
        }
    } else {
        rsx! {
            ThemeProvider {
                theme,
                ShortcutProvider {
                    StudioGlobalShortcuts {}
                    view {
                        test_id: "workspace-root",
                        accessibility_label: "Aether Studio Workspace",
                        nv_table: root_attrs,
                        nv_style: root_style,
                        {workspace_content}
                    }
                }
            }
        }
    }
}

#[component]
fn CenterWorkspace(
    pad: u32,
    compact_header: bool,
    is_mobile: bool,
    active_view: ActiveView,
    palette_open: bool,
) -> Element {
    nativeview_dioxus::render_probe::record_render("CenterWorkspace");
    let s = use_studio_style();
    let base = if is_mobile {
        TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_1()
    } else {
        TypedStyle::new().flex_1().min_width_px(0.0).height_pct(100.0)
    };
    let center_style = base
        .flex_col()
        .padding(pad as f32)
        .gap(s.m.main_gap as f32)
        .bg(s.t.surface.canvas)
        .outline(s.panel());

    rsx! {
        view {
            test_id: "center-workspace",
            nv_style: center_style,

            WorkspaceHeader { title: active_view.title(), compact_header }
            RouteNavBar { compact_header }
            LiveCollabBar { compact: is_mobile || compact_header }

            if palette_open {
                view {
                    nv_style: TypedStyle::new().width_pct(100.0).flex_1().flex_col(),
                    CommandPalette {}
                }
            } else {
                match active_view {
                    ActiveView::Board => rsx! { BoardView {} },
                    ActiveView::ChannelEngineering => rsx! { ChannelView { ch: ChannelKind::Engineering } },
                    ActiveView::ChannelDesign => rsx! { ChannelView { ch: ChannelKind::Design } },
                    ActiveView::Docs => rsx! { DocsView { compact: is_mobile || compact_header, is_mobile } },
                    ActiveView::Workbench => rsx! { WorkbenchView { is_mobile } },
                    ActiveView::Stream100k => rsx! { Stream100kPanel { is_mobile } },
                    ActiveView::Islands => rsx! { IslandsView {} },
                    ActiveView::Metrics => rsx! { MetricsView {} },
                }
            }
        }
    }
}

/// View title, Cmd+K toggle, and the frame/time-travel pill: the only shell part subscribed to
/// the `inspector` domain (which changes on every action).
#[component]
fn WorkspaceHeader(title: &'static str, compact_header: bool) -> Element {
    nativeview_dioxus::render_probe::record_render("WorkspaceHeader");
    let store = use_studio();
    let host = use_direct_host();
    let s = use_studio_style();
    let palette_open = store.nav.read().palette_open;
    let insp = store.inspector.read();
    let status_pill_label = if compact_header {
        format!(
            "F#{} {}/{}",
            insp.frame_count, insp.snapshot_index, insp.history_len
        )
    } else {
        format!(
            "Frame #{} | {}/{}",
            insp.frame_count, insp.snapshot_index, insp.history_len
        )
    };
    drop(insp);

    let header_card_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_shrink(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::Center)
        .padding_xy(8.0, 6.0)
        .gap(6.0)
        .bg(s.t.surface.base)
        .radius(s.m.button_radius as f32)
        .outline(s.card());
    let status_pill_style = TypedStyle::new()
        .min_width_px(badge_min_w(&status_pill_label) as f32)
        .height_px(22.0)
        .flex_shrink(0.0)
        .stretch_col()
        .padding_xy(4.0, 0.0)
        .bg(s.t.status.accent.subtle)
        .radius(s.m.pill_radius as f32)
        .outline(s.control(true));
    let cmdk_btn_style = s.compact_control(
        fixed_dims(52.0, 22.0),
        2,
        s.m.pill_radius,
        Some(palette_open),
    );

    rsx! {
        Card {
            variant: CardVariant::Outlined,
            padding: Some(6.0),
            gap: Some(6.0),
            nv_style: Some(header_card_style),
            text { nv_style: text_style(s.t.text.primary, 12.0), "{title}" }
            view {
                nv_style: row_center(5.0).flex_wrap(FlexWrap::Wrap).min_width_px(0.0),
                OnlineRoster { compact: compact_header }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: Some("btn-command-palette".into()),
                    accessibility_label: Some("Open Cmd+K Command Palette".into()),
                    nv_style: Some(cmdk_btn_style),
                    on_press: move |_| {
                        store.update(|st| st.toggle_palette());
                        let services = store.services();
                        direct_host::haptic_selection(Some(&host), Some(services.slots()));
                    },
                    ShortcutHint {
                        spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
                        nv_style: Some(
                            TypedStyle::new()
                                .bg(ColorRgba::TRANSPARENT)
                                .border(0.0, ColorRgba::TRANSPARENT)
                                .padding(0.0)
                                .font_size(10.0)
                                .color(s.control_fg(palette_open)),
                        ),
                    }
                }
                Badge {
                    label: status_pill_label,
                    variant: BadgeVariant::Neutral,
                    nv_style: Some(status_pill_style),
                }
            }
        }
    }
}
