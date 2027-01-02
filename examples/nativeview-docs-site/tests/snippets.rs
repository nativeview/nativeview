//! Compiles and mounts documentation snippet sources so published code blocks cannot drift from
//! the live API.
#![cfg(test)]

#[path = "../snippets/animated_icons.rs"]
mod animated_icons;
#[path = "../snippets/charts.rs"]
mod charts;
#[path = "../snippets/collection.rs"]
mod collection;
#[path = "../snippets/cutouts_and_concentric.rs"]
mod cutouts_and_concentric;
#[path = "../snippets/dock.rs"]
mod dock;
#[path = "../snippets/guided_input.rs"]
mod guided_input;
#[path = "../snippets/media_header.rs"]
mod media_header;
#[path = "../snippets/primitives.rs"]
mod primitives;
#[path = "../snippets/rounded_drawer.rs"]
mod rounded_drawer;
#[path = "../snippets/sentry_interop.rs"]
mod sentry_interop;
#[path = "../snippets/shader_motion.rs"]
mod shader_motion;
#[path = "../snippets/styling.rs"]
mod styling;
#[path = "../snippets/ui_components.rs"]
mod ui_components;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_ui::prelude::*;
use nativeview_view::{ReactiveSurface, view};

#[test]
fn ui_components_snippets_compile_and_mount() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                ToastProvider {
                    Col(gap: 12.0) {
                        ui_components::ActionBarApp()
                        ui_components::App()
                        ui_components::ProjectActions()
                        ui_components::SettingsScreen()
                        ui_components::AudioControls()
                        ui_components::DeleteProjectButton()
                        ui_components::ComposeDraft()
                        ui_components::SaveButton()
                        ui_components::CommentField()
                        ui_components::VerifyEmailCode()
                        ui_components::Translation()
                        ui_components::AccountSafetyPanel()
                        ui_components::WorkspaceSplitScroll()
                        ui_components::ActivityFeedCard()
                        guided_input::PhoneField(digits: LocalSignal::new(String::new()))
                        guided_input::ReactionPicker(reaction: LocalSignal::new(None))
                        guided_input::NewProject(name: LocalSignal::new(String::new()), done: LocalSignal::new(false))
                        guided_input::Commands(open: LocalSignal::new(true), last: LocalSignal::new(String::new()))
                        media_header::AlbumHeader(cover_bytes: media_header::sample_cover_png())
                        styling::TopicStrip()
                        styling::Notes(notes: vec!["Call Ada".to_owned()])
                    }
                }
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount ui_components snippets");
    assert!(surface.store().live_nodes().count() > 10);
}

#[test]
fn dock_snippets_mount_and_a_saved_layout_comes_back() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || view! { UiProvider { dock::EditorWorkspace() } });
    surface.commit_to(FrameId(1), &mut HeadlessBackend::new()).expect("mount the workspace");

    surface.in_root_scope(|| {
        let tree = DockTreeState::single(vec![DockPanel::new("files".to_owned(), "Files")]);
        let saved = dock::save(use_dock_state(tree.clone())).expect("saved");
        assert_eq!(dock::restore(&saved, DockTreeState::empty()), tree);
        assert_eq!(dock::restore(b"broken", tree.clone()), tree);
    });
}

#[test]
fn primitives_snippets_compile_and_mount() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                primitives::AdaptiveShell(children: AnyView::new(view! {
                    Col(gap: 12.0) {
                        primitives::LampSwitch()
                        primitives::HoverPreview()
                        primitives::HorizontalFilterStrip(active: Signal::new("all".to_owned()))
                        primitives::SortableBoard()
                        primitives::FilterSheet(open: Signal::new(false))
                        Text(primitives::resolved_mode_label())
                    }
                }))
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount primitives snippets");
    assert!(surface.store().live_nodes().count() > 5);
}

#[test]
fn animated_icons_snippets_show_the_heart_of_the_pack() {
    use nativeview_lottie::{LottieAsset, read_lottie_node};
    use nativeview_ui::AnimatedIconFlags;

    const HEART: &str = include_str!("../../../packages/modules/animated-icons/catalog/signature/heart.json");
    let mut pack = nativeview_animated_icons::AnimatedIconPackBuilder::new("signature");
    pack.add_icon("heart", &LottieAsset::from_json(HEART).expect("heart"), AnimatedIconFlags::MULTICOLOR)
        .expect("icon");
    let pack = pack.build().expect("pack");

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        animated_icons::provide_icons(pack);
        view! { animated_icons::LikeButton() }
    });
    surface.commit_to(FrameId(1), &mut HeadlessBackend::new()).expect("commit");

    let store = surface.store();
    let icons = store.live_nodes().filter(|&node| read_lottie_node(store, node).is_some()).count();
    assert_eq!(icons, 1, "the button shows the icon of the pack");
}

#[test]
fn cutouts_and_concentric_snippets_compile_and_mount() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                Col(gap: 12.0) {
                    cutouts_and_concentric::CutoutPreviewCard()
                    cutouts_and_concentric::LiveRoomParticipants()
                    cutouts_and_concentric::NotificationBell()
                    cutouts_and_concentric::InvitePresencePair()
                    cutouts_and_concentric::FloatingTabDock()
                    cutouts_and_concentric::TopicIconRow()
                }
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount cutouts_and_concentric snippets");
    assert!(surface.store().live_nodes().count() > 10);
}

#[test]
fn rounded_drawer_snippets_compile_and_mount() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                Col(gap: 12.0) {
                    rounded_drawer::ShareWorkspaceDrawer()
                    rounded_drawer::AccountHomeScreen()
                }
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount rounded_drawer snippets");
    assert!(surface.store().live_nodes().count() > 6);
}

#[test]
fn sentry_interop_snippets_compile_and_mount() {
    sentry_interop::install_sentry_panic_hook();
    let traced = sentry_interop::with_browser_span("test.op", "ui.test", || 42u32);
    assert_eq!(traced, 42);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                sentry_interop::CheckoutAction()
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount sentry_interop snippets");
    assert!(surface.store().live_nodes().count() > 3);
}

#[test]
fn charts_snippets_compile_and_execute() {
    let _ = charts::quickstart_bar_svg();
    charts::headless_quickstart();
    charts::selection_event_roundtrip();
    let _ = charts::web_svg_heatmap_export();
    let _ = charts::cartesian_latency_line();
    let _ = charts::custom_ocean_palette();
    let _ = charts::treemap_compute_example();
    let _ = charts::heatmap_uptime_example();
    charts::axes_formatting_example();
    charts::headless_geometry_verification();
    charts::flat_resource_validation();
    charts::parity_fixtures_smoke();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                charts::RevenueChart()
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount charts snippets");
    use nativeview_tables::TestIdExt;
    assert!(surface.store().find_by_test_id("revenue-chart").is_some());
}

#[test]
fn shader_motion_snippets_compile_and_mount() {
    use nativeview_motion::MotionValues;
    use nativeview_motion::value::provide_motion_values;
    use nativeview_shader::Shader;

    let values = MotionValues::new();
    let values_for_surface = values;
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values_for_surface);
        view! {
            shader_motion::FocusGlowCard()
        }
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("mount shader_motion snippets");

    let shader_nodes = surface
        .store()
        .live_nodes()
        .filter(|&node| surface.store().has::<Shader>(node))
        .count();
    assert_eq!(shader_nodes, 1, "FocusGlowCard mounts one Shader node");

    let bound_params = values.with_arena_ref(|arena| arena.param_bindings().len());
    assert_eq!(bound_params, 2, "FocusGlowCard binds uProgress and uAccent");
}
