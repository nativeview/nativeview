//! Fine-grained mount-once `nativeview-view` shell for **Aether Workspace** + docked **NV Studio**
//! meta-workbench.
//!
//! Powered by shared `nativeview-ui` components on the unified OKLCH [`nativeview_ui::Theme`] (Studio brand,
//! OS-following polarity, per-workspace accent), `nativeview-router` typed navigation, `nativeview-host-services`
//! capability modules (`nativeview-clipboard`, `nativeview-system-env`), the Environment [`TraitProvider`], and a
//! fine-grained [`StudioStore`] of per-domain signals: every component mounts once and only affected
//! `NodeStore` attributes/branches update when a domain changes.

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

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_app::use_direct_host;
use nativeview_interop::ContrastLevel;
use nativeview_interop::traits::{
    ColorScheme, HighContrast, SizeClass, use_environment, use_trait,
};
use nativeview_reactive::{Memo, ScopeId, on_cleanup, provide_context_in_scope, try_use_context};
use nativeview_router::Routable;
use nativeview_style::TypedStyle;
use nativeview_sync_view::{RoomProvider, use_presence};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutHint, ShortcutProvider, ShortcutSpec,
    ThemeProvider, use_platform_key_style, use_shortcut, use_theme,
};
use nativeview_view::{
    AnyView, AriaProps, Match, Node, Prop, Show, TraitProvider, View, component, view,
};

use crate::collab::{StudioPeerMeta, StudioSyncController};
use crate::direct_host::{self, StudioDirectHostBridge};
use crate::sdk::StudioHostServices;
use crate::state::{ActiveView, ChannelKind, WorkspaceState};
use crate::theme::{LayoutMetrics, badge_min_w, studio_theme};
use crate::traits::{
    ResolvedStudioLayout, StudioAccentTrait, resolve_studio_layout, size_class_label,
};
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
    StudioStyleExt, data_attrs_effect, fixed_dims, row_center, text_style, use_studio_style,
};
use workbench::WorkbenchView;

#[component]
pub fn StudioWorkspaceApp() -> impl View {
    let backing = try_use_context::<SharedWorkspace>()
        .unwrap_or_else(|| Arc::new(Mutex::new(WorkspaceState::default())));
    let services = try_use_context::<Arc<StudioHostServices>>()
        .unwrap_or_else(|| Arc::new(StudioHostServices::new()));
    let store = StudioStore::mount(backing, services);

    let sync_ctrl = StudioSyncController::mount_from_pending();
    provide_context_in_scope(ScopeId::ROOT, sync_ctrl);
    on_cleanup(move || {
        sync_ctrl.close();
    });

    let local_meta = sync_ctrl.local_meta();
    let live_sync = sync_ctrl.is_live_network();

    RoomProvider::new(sync_ctrl.room(), move || {
        let shell = if store.owns_traits() {
            AnyView::new(TraitProvider::new(
                store.traits(),
                view! { StudioShell(local_meta: local_meta, live_sync: live_sync) },
            ))
        } else {
            AnyView::new(view! { StudioShell(local_meta: local_meta, live_sync: live_sync) })
        };
        view! {
            StudioDirectHostBridge();
            {shell}
        }
    })
}

#[component]
fn StudioGlobalShortcuts() -> impl View {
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
}

/// Resolves the Studio theme (OS polarity + workspace accent/density/radius) and lays out the
/// panes. Mounts once; fine-grained reactive closures subscribe only to the domains they read
/// (never presence cursor signals).
#[component]
fn StudioShell(local_meta: StudioPeerMeta, live_sync: bool) -> impl View {
    let store = use_studio();
    let presence = use_presence(move || local_meta);

    let theme_prop = move || {
        let accent = use_trait::<StudioAccentTrait>();
        let os = Appearance {
            scheme: use_trait::<ColorScheme>(),
            contrast: if use_trait::<HighContrast>() {
                ContrastLevel::High
            } else {
                ContrastLevel::Standard
            },
        };
        let config = store.style.with(|s| s.config);
        studio_theme(&config, accent, os)
    };

    let resolved: Memo<ResolvedStudioLayout> = Memo::new(move || {
        let env = use_environment();
        let config = store.style.with(|s| s.config);
        let m = LayoutMetrics::from_studio(&config);
        resolve_studio_layout(&env, m)
    });

    let root_attrs = data_attrs_effect(move || {
        let engine = store.style.with(|s| s.config.layout_engine.as_str());
        let is_mobile = resolved.with(|r| r.is_mobile);
        let size_class = use_trait::<SizeClass>();
        let route_path = store.route.with(|r| r.route.to_path());
        [
            ("layout-engine", engine.to_owned()),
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
        ]
    });

    let root_style = move || {
        let t = use_theme();
        let is_mobile = resolved.with(|r| r.is_mobile);
        TypedStyle::new()
            .width_pct(100.0)
            .height_pct(100.0)
            .flex_direction(if is_mobile {
                FlexDirection::Column
            } else {
                FlexDirection::Row
            })
            .bg(t.surface.canvas)
    };

    let mut root_node = Node::new()
        .test_id("workspace-root")
        .aria(AriaProps::new().label("Aether Studio Workspace"))
        .with(root_attrs)
        .style(root_style)
        .child(
            Show::new(
                move || resolved.with(|r| r.is_mobile),
                move || {
                    (
                        view! { MobileChrome() },
                        Show::new(
                            move || store.nav.with(|n| n.mobile_studio_open),
                            || view! { StudioPanel(mobile: true) },
                        ),
                    )
                },
            )
            .fallback(|| view! { DesktopSidebar() }),
        )
        .child(view! {
            CenterWorkspace(
                pad: move || resolved.with(|r| r.center_pad),
                compact_header: move || resolved.with(|r| r.compact_header),
                is_mobile: move || resolved.with(|r| r.is_mobile),
            )
        })
        .child(Show::new(
            move || !resolved.with(|r| r.is_mobile) && store.chrome.with(|c| c.panel_open),
            || view! { StudioPanel(mobile: false) },
        ))
        .child(view! { RemoteCursorsOverlay() });

    if live_sync {
        root_node = root_node
            .on_pointer(InteractionEvent::PointerMove, move |ev| {
                presence.set_cursor(ev.event().x(), ev.event().y());
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                presence.clear_cursor();
            });
    }

    view! {
        ThemeProvider(theme: theme_prop) {
            ShortcutProvider() {
                StudioGlobalShortcuts();
                {root_node}
            }
        }
    }
}

#[component]
fn CenterWorkspace(
    pad: Prop<u32>,
    compact_header: Prop<bool>,
    is_mobile: Prop<bool>,
) -> impl View {
    let store = use_studio();
    let pad = pad.into_copy();
    let compact_header = compact_header.into_copy();
    let is_mobile = is_mobile.into_copy();

    let center_style = move || {
        let s = use_studio_style();
        let base = if is_mobile.get() {
            TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_1()
        } else {
            TypedStyle::new().flex_1().min_width_px(0.0).height_pct(100.0)
        };
        base.flex_col()
            .padding(pad.get() as f32)
            .gap(s.m.main_gap as f32)
            .bg(s.t.surface.canvas)
            .outline(s.panel())
    };

    view! {
        Node(test_id: "center-workspace", style: center_style) {
            WorkspaceHeader(
                title: move || store.nav.with(|n| n.active_view.title()),
                compact_header: compact_header,
            )
            RouteNavBar(compact_header: compact_header);
            LiveCollabBar(compact: move || is_mobile.get() || compact_header.get());

            {Show::new(
                move || store.nav.with(|n| n.palette_open),
                || {
                    view! {
                        Node(style: TypedStyle::new().width_pct(100.0).flex_1().flex_col()) {
                            CommandPalette()
                        }
                    }
                },
            )
            .fallback(move || {
                Match::new(
                    move || store.nav.with(|n| n.active_view),
                    move |active_view| match *active_view {
                        ActiveView::Board => AnyView::new(view! { BoardView() }),
                        ActiveView::ChannelEngineering => {
                            AnyView::new(view! { ChannelView(ch: ChannelKind::Engineering) })
                        }
                        ActiveView::ChannelDesign => {
                            AnyView::new(view! { ChannelView(ch: ChannelKind::Design) })
                        }
                        ActiveView::Docs => AnyView::new(view! {
                            DocsView(
                                compact: move || { is_mobile.get() || compact_header.get() },
                                is_mobile: is_mobile,
                            )
                        }),
                        ActiveView::Workbench => {
                            AnyView::new(view! { WorkbenchView(is_mobile: is_mobile) })
                        }
                        ActiveView::Stream100k => {
                            AnyView::new(view! { Stream100kPanel(is_mobile: is_mobile) })
                        }
                        ActiveView::Islands => AnyView::new(view! { IslandsView() }),
                        ActiveView::Metrics => AnyView::new(view! { MetricsView() }),
                    },
                )
            })}
        }
    }
}

/// View title, Cmd+K toggle, and the frame/time-travel pill: the only shell part subscribed to
/// the `inspector` domain (which changes on every action).
#[component]
fn WorkspaceHeader(title: Prop<&'static str>, compact_header: Prop<bool>) -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let title = title.into_copy();
    let compact_header = compact_header.into_copy();

    let status_pill_label = Memo::new(move || {
        store.inspector.with(|insp| {
            if compact_header.get() {
                format!(
                    "F#{} {}/{}",
                    insp.frame_count, insp.snapshot_index, insp.history_len
                )
            } else {
                format!(
                    "Frame #{} | {}/{}",
                    insp.frame_count, insp.snapshot_index, insp.history_len
                )
            }
        })
    });

    view! {
        Card(
            variant: CardVariant::Outlined,
            padding: 6.0,
            gap: 6.0,
            nv_style: move || {
                let s = use_studio_style();
                TypedStyle::new()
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
                    .outline(s.card())
            },
        ) {
            Text(
                move || title.get(),
                style: move || text_style(use_studio_style().t.text.primary, 12.0),
            )
            Node(style: row_center(5.0).flex_wrap(FlexWrap::Wrap).min_width_px(0.0)) {
                OnlineRoster(compact: compact_header)
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "btn-command-palette",
                    accessibility_label: "Open Cmd+K Command Palette",
                    nv_style: move || {
                        let s = use_studio_style();
                        let palette_open = store.nav.with(|n| n.palette_open);
                        s.compact_control(
                            fixed_dims(52.0, 22.0),
                            2,
                            s.m.pill_radius,
                            Some(palette_open),
                        )
                    },
                    on_press: move |()| {
                        store.update(|st| st.toggle_palette());
                        let services = store.services();
                        direct_host::haptic_selection(Some(&host), Some(services.slots()));
                    },
                ) {
                    ShortcutHint(
                        spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
                        nv_style: move || {
                            let s = use_studio_style();
                            let palette_open = store.nav.with(|n| n.palette_open);
                            TypedStyle::new()
                                .bg(ColorRgba::TRANSPARENT)
                                .border(0.0, ColorRgba::TRANSPARENT)
                                .padding(0.0)
                                .font_size(10.0)
                                .color(s.control_fg(palette_open))
                        },
                    )
                }
                Badge(
                    label: move || status_pill_label.get(),
                    variant: BadgeVariant::Neutral,
                    nv_style: move || {
                        let s = use_studio_style();
                        let min_w = status_pill_label.with(|l| badge_min_w(l)) as f32;
                        TypedStyle::new()
                            .min_width_px(min_w)
                            .height_px(22.0)
                            .flex_shrink(0.0)
                            .stretch_col()
                            .padding_xy(4.0, 0.0)
                            .bg(s.t.status.accent.subtle)
                            .radius(s.m.pill_radius as f32)
                            .outline(s.control(true))
                    },
                )
            }
        }
    }
}
