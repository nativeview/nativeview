//! Compiles and mounts documentation snippet sources so published code blocks cannot drift from
//! the live API.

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
