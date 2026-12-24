//! The end of the app itself: quitting, and the close button of its window.
//!
//! In a browser, `beforeunload` does this (see [`crate::use_leave_guard`]).

use nativeview_app::{use_direct_event, use_direct_host, DirectHostHandle};
use nativeview_app_scene::{
    decode_app_scene_surface_lifecycle, DirectAppSceneClient, SurfaceLifecycleKind, EVENT_SURFACE_LIFECYCLE,
    NV_MOD_APP_SCENE_SERVICE_ID,
};

use crate::route::Routable;

use super::Navigator;

/// Ends the app, on hosts that can. On others the next system Back does, as nothing holds it any
/// more.
pub(super) fn quit(host: &DirectHostHandle) {
    if let Some(app) = host.client::<DirectAppSceneClient>() {
        let _ = app.request_app_quit();
    }
}

/// Asks the leave guards of `nav` before the window it is shown in closes.
pub(super) fn ask_before_window_closes<R: Routable>(nav: Navigator<R>) {
    let host = use_direct_host();
    use_direct_event(NV_MOD_APP_SCENE_SERVICE_ID, EVENT_SURFACE_LIFECYCLE, move |payload| {
        let Ok(event) = decode_app_scene_surface_lifecycle(payload) else { return };
        let here = host.peek_env().is_none_or(|env| env.surface.surface_id.raw() == event.surface_id);
        if event.kind != SurfaceLifecycleKind::CloseRequested || !here || !nav.has_unsaved() {
            return;
        }
        let window = event.surface_id;
        if let Some(app) = host.client::<DirectAppSceneClient>() {
            let _ = app.respond_close_request(window, false);
        }
        let host = host.clone();
        nav.end_app(move || {
            if let Some(app) = host.client::<DirectAppSceneClient>() {
                let _ = app.close_surface(window, true);
            }
        });
    });
}
