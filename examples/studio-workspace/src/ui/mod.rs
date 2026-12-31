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

use nativeview_abi::{EdgeInsets, InteractionEvent};
use nativeview_app::use_direct_host;
use nativeview_interop::ContrastLevel;
use nativeview_interop::traits::{
    ColorScheme, HighContrast, SafeAreaInsets, SizeClass, use_environment, use_trait,
};
use nativeview_reactive::{
    CopyProp, Memo, ScopeId, on_cleanup, provide_context_in_scope, try_use_context,
};
use nativeview_router::Routable;
use nativeview_style::{cn, tw, TypedStyle};
use nativeview_sync_view::{RoomProvider, use_presence};
use nativeview_ui::{
    Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, RecipeTheme, RecipeThemeProvider, ShortcutHint,
    ShortcutProvider, ShortcutSpec, Skin, ThemeProvider, use_platform_key_style,
    use_shortcut,
};
use nativeview_view::{
    define_split_view, AnyView, AriaProps, LazyView, Match, Node, Prop, Show, TraitProvider, View,
    component, use_safe_area_insets, view,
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
use style::{data_attrs_effect, studio_control_class, use_studio_style};
use workbench::WorkbenchView;

define_split_view!(
    studio_docs_split,
    "studio_docs",
    |compact_header: CopyProp<bool>, is_mobile: CopyProp<bool>| {
        view! {
            DocsView(
                compact: move || { is_mobile.get() || compact_header.get() },
                is_mobile: is_mobile,
            )
        }
    }
);
define_split_view!(
    studio_workbench_split,
    "studio_workbench",
    |is_mobile: CopyProp<bool>| view! { WorkbenchView(is_mobile: is_mobile) }
);
define_split_view!(
    studio_stream_split,
    "studio_stream_100k",
    |is_mobile: CopyProp<bool>| view! { Stream100kPanel(is_mobile: is_mobile) }
);
define_split_view!(studio_islands_split, "studio_islands", || {
    view! { IslandsView() }
});
define_split_view!(studio_metrics_split, "studio_metrics", || {
    view! { MetricsView() }
});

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

    let root_class = move || {
        let is_mobile = resolved.with(|r| r.is_mobile);
        cn((
            tw!("w-full h-full bg-background"),
            if is_mobile {
                tw!("flex-col")
            } else {
                tw!("flex-row")
            },
        ))
    };

    let mut root_node = Node::new()
        .test_id("workspace-root")
        .aria(AriaProps::new().label("Aether Studio Workspace"))
        .with(root_attrs)
        .class(root_class)
        .style(move || {
            let safe = use_safe_area_insets();
            if safe == SafeAreaInsets::ZERO {
                TypedStyle::new()
            } else {
                TypedStyle::new().padding_insets(EdgeInsets {
                    top: safe.top,
                    right: safe.right,
                    bottom: safe.bottom,
                    left: safe.left,
                })
            }
        })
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
            RecipeThemeProvider(theme: RecipeTheme::for_skin(Skin::Precision)) {
                ShortcutProvider() {
                    StudioGlobalShortcuts();
                    {root_node}
                }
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

    let center_class = move || {
        cn((
            tw!("flex-1 min-w-0 flex-col bg-background border border-border-subtle"),
            if is_mobile.get() {
                tw!("w-full")
            } else {
                tw!("h-full")
            },
        ))
    };

    let center_style = move || {
        let s = use_studio_style();
        let mut st = TypedStyle::new()
            .padding(pad.get() as f32)
            .gap(s.m.main_gap as f32);
        st.merge(&s.xray_panel());
        st
    };

    view! {
        Node(test_id: "center-workspace", class: center_class, style: center_style) {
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
                        Node(class: "w-full flex-1 flex-col") {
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
                        ActiveView::Docs => AnyView::new(LazyView::from_split(
                            studio_docs_split(compact_header, is_mobile),
                        )),
                        ActiveView::Workbench => {
                            AnyView::new(LazyView::from_split(studio_workbench_split(is_mobile)))
                        }
                        ActiveView::Stream100k => {
                            AnyView::new(LazyView::from_split(studio_stream_split(is_mobile)))
                        }
                        ActiveView::Islands => {
                            AnyView::new(LazyView::from_split(studio_islands_split()))
                        }
                        ActiveView::Metrics => {
                            AnyView::new(LazyView::from_split(studio_metrics_split()))
                        }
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
            class: "w-full min-w-0 shrink-0 flex-row flex-wrap justify-between items-center px-2 py-1.5 gap-1.5 bg-surface rounded-md border border-border",
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Text(move || title.get(), class: "text-[12px] text-foreground")
            Node(class: "flex-row items-center gap-[5px] flex-wrap min-w-0") {
                OnlineRoster(compact: compact_header)
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "btn-command-palette",
                    accessibility_label: "Open Cmd+K Command Palette",
                    class: move || {
                        let palette_open = store.nav.with(|n| n.palette_open);
                        cn((
                            tw!("w-[52px] h-[22px] min-h-[22px] shrink-0 px-0.5 py-0"),
                            studio_control_class(palette_open, true),
                        ))
                    },
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| {
                        store.update(|st| st.toggle_palette());
                        let services = store.services();
                        direct_host::haptic_selection(Some(&host), Some(services.slots()));
                    },
                ) {
                    ShortcutHint(
                        spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
                        nv_style: move || {
                            let palette_open = store.nav.with(|n| n.palette_open);
                            let theme = nativeview_view::use_theme_values();
                            let color = if palette_open {
                                theme.color(nativeview_style::SemanticColor::Foreground)
                            } else {
                                theme.color(nativeview_style::SemanticColor::MutedForeground)
                            };
                            TypedStyle::new()
                                .bg(nativeview_abi::ColorRgba::TRANSPARENT)
                                .border(0.0, nativeview_abi::ColorRgba::TRANSPARENT)
                                .padding(0.0)
                                .font_size(10.0)
                                .color(color)
                        },
                    )
                }
                Badge(
                    label: move || status_pill_label.get(),
                    variant: BadgeVariant::Neutral,
                    class: cn((
                        tw!("h-[22px] shrink-0 px-1 py-0"),
                        studio_control_class(true, true),
                    )),
                    nv_style: move || {
                        let s = use_studio_style();
                        let min_w = status_pill_label.with(|l| badge_min_w(l)) as f32;
                        let mut st = TypedStyle::new().min_width_px(min_w);
                        st.merge(&s.xray_control());
                        st
                    },
                )
            }
        }
    }
}
