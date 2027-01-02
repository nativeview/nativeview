//! Browser integration fixture for the map and its ordinary child views.
#![cfg(target_arch = "wasm32")]
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, SurfaceRuntimeHooks, WebAppSession, WebSurfaceController,
    start_surface_app_with_mode,
};
use nativeview_map::{MapCamera, MapSource};
use nativeview_map_web::{Map, MapPoint, Marker};
use nativeview_view::view;
use std::cell::Cell;
use wasm_bindgen::prelude::*;

thread_local! {static TAPS:Cell<u32>=const{Cell::new(0)};}

#[wasm_bindgen]
pub struct Fixture(WebSurfaceController);

#[wasm_bindgen]
impl Fixture {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<Self, JsValue> {
        start_surface_app_with_mode(
            "map",
            DEFAULT_SURFACE_ID,
            "app",
            None,
            false,
            MountMode::Standalone,
            |sid, backend, vp| {
                let app = ReactiveRuntimeApp::from_view(sid, || {
                    view! {
                        Map(
                            camera: MapCamera {
                                center_lat: 48.858,
                                center_lon: 2.294,
                                zoom: 15.0,
                                ..Default::default()
                            },
                            on_tap: |_: MapPoint| TAPS.with(|count| count.set(count.get() + 1)),
                        ) {
                            Marker(latitude: 48.858, longitude: 2.294) {
                                Text("Paris")
                            }
                        }
                    }
                });
                WebAppSession::new_reactive(sid, app, |_| {}, backend, vp)
            },
            SurfaceRuntimeHooks::default(),
        )
        .map(Self)
    }
    pub fn taps(&self) -> u32 {
        let _ = self.0.pump_events();
        TAPS.with(Cell::get)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.0.unmount();
    }
}

/// Example of replacing the default data service.
pub fn self_hosted() -> impl nativeview_view::View {
    view! {
        Map(
            camera: MapCamera::default(),
            // region: source
            source: MapSource::versatiles("https://maps.example.org"),
            // endregion: source
        ) {}
    }
}
