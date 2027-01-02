//! Playgrounds of the Wave 2/3 OS/device capability modules (`app-lifecycle`, `audio`, `drag-out`,
//! `fonts`, `location`, `print`, `sensors`), isolated in the `pg_device` lazy chunk so `pg_system`
//! and `pg_platform` stay lean.

mod app_lifecycle;
mod audio;
mod drag_out;
mod fonts;
mod location;
mod print;
mod sensors;

use crate::playgrounds::source::demo_source;
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const APP_LIFECYCLE: u8 = 0;
const AUDIO: u8 = 1;
const DRAG_OUT: u8 = 2;
const FONTS: u8 = 3;
const LOCATION: u8 = 4;
const PRINT: u8 = 5;
const SENSORS: u8 = 6;

define_split_view!(
    pg_device_split,
    "pg_device",
    |kind: u8| match kind {
        APP_LIFECYCLE => AnyView::new(app_lifecycle::ModuleAppLifecycleDemo::new()),
        AUDIO => AnyView::new(audio::ModuleAudioDemo::new()),
        DRAG_OUT => AnyView::new(drag_out::ModuleDragOutDemo::new()),
        FONTS => AnyView::new(fonts::ModuleFontsDemo::new()),
        LOCATION => AnyView::new(location::ModuleLocationDemo::new()),
        PRINT => AnyView::new(print::ModulePrintDemo::new()),
        SENSORS => AnyView::new(sensors::ModuleSensorsDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            use nativeview_app_lifecycle_web::{web_app_lifecycle, web_app_lifecycle_host_ops};
            use nativeview_audio_web::{web_audio, web_audio_host_ops};
            use nativeview_drag_out_web::{web_drag_out, web_drag_out_host_ops};
            use nativeview_fonts_web::{web_fonts, web_fonts_host_ops};
            use nativeview_location_web::{web_location, web_location_host_ops};
            use nativeview_print_web::{web_print, web_print_host_ops};
            use nativeview_sensors_web::{web_sensors, web_sensors_host_ops};

            static ON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            crate::playgrounds::provide_host_service(&ON, |state| {
                if let Ok(h) = web_app_lifecycle() {
                    state.register_op(Box::new(web_app_lifecycle_host_ops(h)));
                    if let Ok(events) = nativeview_app_lifecycle_web::WebAppLifecycle::subscribe(
                        state.event_sink(),
                        state.surface(),
                    ) {
                        state.retain_guard(Box::new(events));
                    }
                }
                if let Ok(h) = web_audio() {
                    state.register_op(Box::new(web_audio_host_ops(h)));
                }
                if let Ok(h) = web_drag_out() {
                    state.register_op(Box::new(web_drag_out_host_ops(h)));
                }
                if let Ok(h) = web_fonts() {
                    state.register_op(Box::new(web_fonts_host_ops(h)));
                }
                if let Ok(h) = web_location() {
                    state.register_op(Box::new(web_location_host_ops(h)));
                }
                if let Ok(h) = web_print() {
                    state.register_op(Box::new(web_print_host_ops(h)));
                }
                if let Ok(h) = web_sensors() {
                    state.register_op(Box::new(web_sensors_host_ops(h)));
                }
            });
        }
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-app-lifecycle", "App Lifecycle", demo_source(app_lifecycle::FILE))
            .with_description("Inspect foreground and visibility state and arm or release an unsaved-work unload guard.")
            .with_default_height(240),
        || pg_device_split(APP_LIFECYCLE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-audio", "Audio", demo_source(audio::FILE))
            .with_description("Synthesize a 3-note chime WAV in Rust, render its RMS waveform peaks, and play it at 1.0×, 1.5×, or 2.0× speed.")
            .with_default_height(240),
        || pg_device_split(AUDIO),
    );
    reg.register_split(
        PlaygroundMeta::new("module-drag-out", "Drag Out", demo_source(drag_out::FILE))
            .with_description("Build and validate cross-app drag payloads, inspect inferred MIME types, and probe host drag capabilities.")
            .with_default_height(250),
        || pg_device_split(DRAG_OUT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-fonts", "Fonts", demo_source(fonts::FILE))
            .with_description("Register and unregister a bundled WOFF2 font face at runtime and inspect the minimal Unicode subset range for a specimen.")
            .with_default_height(240),
        || pg_device_split(FONTS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-location", "Location", demo_source(location::FILE))
            .with_description("Compute WGS84 distance, bearing, and 250 m geofence containment across waypoints or a live browser position fix.")
            .with_default_height(250),
        || pg_device_split(LOCATION),
    );
    reg.register_split(
        PlaygroundMeta::new("module-print", "Print", demo_source(print::FILE))
            .with_description("Configure paper size, orientation, and background printing, preview the generated @page and print-color-adjust CSS rules, and open the print dialog.")
            .with_default_height(290),
        || pg_device_split(PRINT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-sensors", "Sensors", demo_source(sensors::FILE))
            .with_description("Convert Euler tilt angles into unit quaternions, rotate gravity vectors into a live bubble level, and probe device sensors.")
            .with_default_height(270),
        || pg_device_split(SENSORS),
    );
}
