//! Desktop Skia entry point for the zero-permission media-picker showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use nativeview_backend_skia_desktop::{DesktopApp, WindowConfig};
    use nativeview_media_picker_showcase::MediaPickerShowcaseApp;

    let config = WindowConfig {
        title: "NativeView Media Picker Showcase".to_owned(),
        width: 440,
        height: 780,
        ..WindowConfig::default()
    };
    DesktopApp::new(config).run(MediaPickerShowcaseApp);
}

#[cfg(target_arch = "wasm32")]
fn main() {}
