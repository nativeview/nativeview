//! `module-camera`: drives a real `nativeview-camera` session on [`MemoryCameraBackend`] (the
//! deterministic backend apps use in tests), so device switching, zoom clamping, torch support,
//! and RAW availability follow the crate's own rules on every host.

use std::rc::Rc;

use nativeview_camera::{
    CameraDeviceInfo, CameraFlashMode, CameraSessionConfig, CameraTorchMode, CapturedPhoto,
    MemoryCameraBackend, PhotoCaptureFormat, PhotoCaptureOptions,
};
use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, Node, Text, View, component};

use super::{card_style, demo_root, header_row_style, label_text_style, muted_text_style, row_wrap_style};

pub const MODULE_CAMERA_SOURCE: &str = r#"use nativeview_camera::{
    CameraFlashMode, CameraSessionConfig, CameraTorchMode, MemoryCameraBackend,
    PhotoCaptureFormat, PhotoCaptureOptions,
};

let camera = MemoryCameraBackend::new();
let devices = camera.list_devices()?;
let session = camera.open_session(CameraSessionConfig {
    device_id: devices[0].id.clone(),
    enable_photo: true,
    active: true,
    ..CameraSessionConfig::default()
})?;

camera.set_zoom(session, 5.0)?; // clamped to the device's max_zoom
camera.set_torch(session, CameraTorchMode::On)?;
let photo = camera.take_photo(session, PhotoCaptureOptions {
    flash: CameraFlashMode::Off,
    quality: 90,
    enable_hdr: false,
    enable_shutter_sound: false,
    output_path: None,
    format: PhotoCaptureFormat::AppleProRaw, // Err(Unsupported) without RAW support
    preserve_exif: true,
})?;
println!("{}×{} ISO {}", photo.width, photo.height, photo.iso);"#;

const ZOOMS: [f32; 5] = [0.5, 1.0, 2.0, 5.0, 10.0];
const FORMATS: [(PhotoCaptureFormat, &str); 3] = [
    (PhotoCaptureFormat::Jpeg, "JPEG"),
    (PhotoCaptureFormat::Heif, "HEIF"),
    (PhotoCaptureFormat::AppleProRaw, "ProRAW"),
];

/// Live session state mirrored from the backend after every call.
#[derive(Clone, Copy)]
struct Session {
    device: LocalSignal<usize>,
    id: LocalSignal<u32>,
    zoom: LocalSignal<f32>,
    torch: LocalSignal<bool>,
    format: LocalSignal<usize>,
    /// The last call and its result.
    last: LocalSignal<String>,
}

fn open(camera: &MemoryCameraBackend, device: &CameraDeviceInfo) -> Result<u32, String> {
    camera
        .open_session(CameraSessionConfig {
            device_id: device.id.clone(),
            enable_photo: true,
            active: true,
            ..CameraSessionConfig::default()
        })
        .map_err(|e| format!("open_session: {e}"))
}

fn photo_line(photo: &CapturedPhoto, format: &str) -> String {
    let shutter = 1_000_000_000 / photo.exposure_duration_ns.max(1);
    format!(
        "take_photo({format}) → {}×{} · ISO {} · 1/{shutter} s · f/{} · {} mm",
        photo.width, photo.height, photo.iso, photo.aperture_f_number, photo.focal_length_mm
    )
}

fn choice(test_id: String, label: String, selected: impl Fn() -> bool + 'static, press: impl Fn() + 'static) -> AnyView {
    AnyView::new(
        Button::new()
            .test_id(test_id)
            .variant(move || if selected() { ButtonVariant::Primary } else { ButtonVariant::Secondary })
            .size(ButtonSize::Sm)
            .on_press(move |_| press())
            .children(Text(label)),
    )
}

/// A fixed-width label beside its controls; wrapped controls stay aligned under the first one.
fn control_row(label: &'static str, controls: Vec<AnyView>) -> AnyView {
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_row().align_items(FlexAlign::FlexStart).gap(8.0))
            .child(Text(label).style(|| label_text_style().width_px(56.0).flex_shrink(0.0).padding_top(6.0)))
            .child(Node::new().style(|| row_wrap_style().flex_grow(1.0).flex_shrink(1.0)).children(controls)),
    )
}

#[component]
pub fn ModuleCameraDemo() -> impl View {
    let camera = Rc::new(MemoryCameraBackend::new());
    let devices = Rc::new(camera.list_devices().unwrap_or_default());
    let first = devices.first().map(|d| open(&camera, d));
    let s = Session {
        device: LocalSignal::new(0),
        id: LocalSignal::new(first.clone().and_then(Result::ok).unwrap_or(0)),
        zoom: LocalSignal::new(devices.first().map_or(1.0, |d| d.neutral_zoom)),
        torch: LocalSignal::new(false),
        format: LocalSignal::new(0),
        last: LocalSignal::new(match first {
            Some(Ok(id)) => format!("open_session → session {id}"),
            Some(Err(e)) => e,
            None => "list_devices → no cameras".to_owned(),
        }),
    };

    let device_buttons = devices
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let (camera, devices) = (Rc::clone(&camera), Rc::clone(&devices));
            choice(format!("pg-mod-camera-device-{i}"), d.name.clone(), move || s.device.get() == i, move || {
                let _ = camera.close_session(s.id.peek());
                let device = &devices[i];
                match open(&camera, device) {
                    Ok(id) => {
                        s.id.set(id);
                        s.zoom.set(device.neutral_zoom);
                        s.last.set(format!("open_session({}) → session {id}", device.id));
                    }
                    Err(e) => s.last.set(e),
                }
                s.device.set(i);
                s.torch.set(false);
            })
        })
        .collect();

    let zoom_buttons = ZOOMS
        .into_iter()
        .map(|z| {
            let camera = Rc::clone(&camera);
            choice(format!("pg-mod-camera-zoom-{z}"), format!("{z}×"), move || s.zoom.get() == z, move || {
                let id = s.id.peek();
                match camera.set_zoom(id, z) {
                    Ok(()) => {
                        let applied = camera.session(id).map_or(z, |snap| snap.zoom);
                        s.zoom.set(applied);
                        s.last.set(if applied == z {
                            format!("set_zoom({z}) → {applied}×")
                        } else {
                            format!("set_zoom({z}) → clamped to {applied}×")
                        });
                    }
                    Err(e) => s.last.set(format!("set_zoom({z}) → {e}")),
                }
            })
        })
        .collect();

    let torch_camera = Rc::clone(&camera);
    let torch = choice("pg-mod-camera-torch".to_owned(), "Torch".to_owned(), move || s.torch.get(), move || {
        let on = !s.torch.peek();
        let mode = if on { CameraTorchMode::On } else { CameraTorchMode::Off };
        match torch_camera.set_torch(s.id.peek(), mode) {
            Ok(()) => {
                s.torch.set(on);
                s.last.set(format!("set_torch({mode:?}) → ok"));
            }
            Err(e) => s.last.set(format!("set_torch({mode:?}) → {e}")),
        }
    });

    let format_buttons = FORMATS
        .iter()
        .enumerate()
        .map(|(i, &(_, label))| {
            choice(format!("pg-mod-camera-format-{}", label.to_ascii_lowercase()), label.to_owned(), move || s.format.get() == i, move || s.format.set(i))
        })
        .collect();

    let shoot_camera = Rc::clone(&camera);
    let shutter = AnyView::new(
        Button::new()
            .test_id("pg-mod-camera-shoot")
            .variant(ButtonVariant::Primary)
            .size(ButtonSize::Sm)
            .on_press(move |_| {
                let (format, label) = FORMATS[s.format.peek()];
                let opts = PhotoCaptureOptions {
                    flash: CameraFlashMode::Off,
                    quality: 90,
                    enable_hdr: false,
                    enable_shutter_sound: false,
                    output_path: None,
                    format,
                    preserve_exif: true,
                };
                s.last.set(match shoot_camera.take_photo(s.id.peek(), opts) {
                    Ok(photo) => photo_line(&photo, label),
                    Err(e) => format!("take_photo({label}) → {e}"),
                });
            })
            .children(Text("Take photo")),
    );

    let status_devices = Rc::clone(&devices);
    let header = AnyView::new(
        Node::new()
            .style(header_row_style)
            .child(
                Badge::new(move || {
                    let name = status_devices.get(s.device.get()).map_or("", |d| d.name.as_str());
                    format!("Session {} · {name} · {}×", s.id.get(), s.zoom.get())
                })
                .test_id("pg-mod-camera-status")
                .variant(BadgeVariant::Accent),
            )
            .child(Text("MemoryCameraBackend").style(muted_text_style)),
    );

    let controls = AnyView::new(
        Node::new()
            .style(card_style)
            .child(control_row("Device", device_buttons))
            .child(control_row("Zoom", zoom_buttons))
            .child(control_row("Torch", vec![torch]))
            .child(control_row("Photo", {
                let mut row: Vec<AnyView> = format_buttons;
                row.push(shutter);
                row
            }))
            .child(
                Node::new()
                    .test_id("pg-mod-camera-result")
                    .style(|| {
                        let theme = use_theme();
                        TypedStyle::new().width_pct(100.0).padding_xy(10.0, 8.0).radius(6.0).bg(theme.surface.sunken)
                    })
                    .child(Text(move || s.last.get()).style(|| {
                        let theme = use_theme();
                        muted_text_style().font_family(theme.typography.code.family.css()).color(theme.text.primary)
                    })),
            ),
    );

    demo_root("pg-mod-camera-root", vec![header, controls])
}
