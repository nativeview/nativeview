//! Single-source pure-Rust camera policy constants (`CAMERA_POLICY`, `CAMERA_BARCODE_POLICY`)
//! rendered for native hosts.
//!
//! Shared across [`crate::lifecycle`], `nativeview-camera-web`, and Apple ObjC (`nv_camera_policy.generated.h`)
//! via [`nativeview_abi::nv_policy!`] (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Camera recording disk-space thresholds and manual-control bounds (`nativeview_camera::policy`).
    pub policy CAMERA_POLICY = "camera" in PolicyHome::Module("camera"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/camera/apple/Sources/NativeViewCameraAppleCore/",
        },
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/camera/windows/",
        },
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/camera/linux/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/camera/android/src/main/kotlin/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/camera/dart/lib/",
        },
    ];
    /// Default minimum free bytes required to begin a new video recording (100 MiB).
    pub const CAMERA_MIN_START_DISK_BYTES: u64 = 100 * 1024 * 1024;
    /// Default minimum free bytes below which an active recording auto-stops cleanly (50 MiB).
    pub const CAMERA_MIN_STOP_DISK_BYTES: u64 = 50 * 1024 * 1024;
    /// Minimum allowed smooth zoom ramp rate in tenths of powers-of-two per second (`1` = `0.1`).
    pub const CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS: u32 = 1;
    /// Maximum allowed smooth zoom ramp rate in tenths of powers-of-two per second (`1000` = `100.0`).
    pub const CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS: u32 = 1_000;
    /// Minimum supported white-balance color temperature in Kelvin (`2000 K`).
    pub const CAMERA_MIN_WB_TEMPERATURE_K: u32 = 2_000;
    /// Maximum supported white-balance color temperature in Kelvin (`10000 K`).
    pub const CAMERA_MAX_WB_TEMPERATURE_K: u32 = 10_000;
    /// Maximum symmetric white-balance green/magenta tint magnitude (`±150`).
    pub const CAMERA_MAX_WB_TINT_ABS: u32 = 150;
    /// Default JPEG/HEIF lossy compression quality (`1..=100`) used when `SnapshotOptions.quality == 0`.
    pub const CAMERA_DEFAULT_SNAPSHOT_QUALITY: u8 = 85;
}

nativeview_abi::nv_policy! {
    /// Barcode scanning throttle and payload bounds for the hosts that scan in-platform (Apple
    /// `AVCaptureMetadataOutput`, Android `BarcodeSessionScanner`, Dart, browser `BarcodeDetector`); the
    /// Windows and Linux cores hand frames to the Rust `BarcodeWorker`, which reads the Rust
    /// constants directly.
    pub policy CAMERA_BARCODE_POLICY = "camera-barcode" in PolicyHome::Module("camera"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/camera/apple/Sources/NativeViewCameraAppleCore/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/camera/android/src/main/kotlin/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/camera/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/camera/web/js/",
        },
    ];
    /// Default minimum interval in milliseconds between repeated barcode detections (`250` ms)
    /// when `BarcodeScanConfig.throttle_ms == 0`.
    pub const CAMERA_DEFAULT_BARCODE_THROTTLE_MS: u32 = 250;
    /// Maximum UTF-8 byte length of a decoded barcode value emitted in `BarcodeDetected::value`.
    pub const CAMERA_MAX_BARCODE_VALUE_BYTES: u32 = 8 * 1024;
}
