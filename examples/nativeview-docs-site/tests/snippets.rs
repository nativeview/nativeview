//! Compiles and mounts documentation snippet sources so published code blocks cannot drift from
//! the live API.

#[path = "../snippets/animated_icons.rs"]
mod animated_icons;
#[path = "../snippets/primitives.rs"]
mod primitives;
#[path = "../snippets/ui_components.rs"]
mod ui_components;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::Signal;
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
fn primitives_snippets_compile_and_mount() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider {
                primitives::AdaptiveShell(children: AnyView::new(view! {
                    Col(gap: 12.0) {
                        primitives::LampSwitch()
                        primitives::HoverPreview()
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
