//! Default virtual device and format fixtures for [`crate::MemoryCameraBackend`].

use std::collections::BTreeMap;

use crate::spec::{
    CameraDeviceInfo, CameraDimensions, CameraFormatInfo, CameraLensKind, CameraPixelFormatKind,
    CameraPosition, CameraStabilizationMode,
};

pub(crate) fn default_devices_and_formats(
) -> (Vec<CameraDeviceInfo>, BTreeMap<String, Vec<CameraFormatInfo>>) {
    let devices = vec![
        CameraDeviceInfo {
            id: "mem-back-wide".into(),
            name: "Memory Back Wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            has_flash: true,
            has_torch: true,
            is_multi_cam: true,
            min_zoom: 0.5,
            max_zoom: 10.0,
            neutral_zoom: 1.0,
            min_exposure_bias: -4.0,
            max_exposure_bias: 4.0,
            sensor_orientation_deg: 90,
            min_iso: 50.0,
            max_iso: 3200.0,
            min_exposure_duration_ns: 100_000,
            max_exposure_duration_ns: 1_000_000_000,
            supports_manual_3a: true,
            supports_wb_gains: true,
            supports_raw: true,
            virtual_switch_over_zoom_factors: vec![2.0, 5.0],
        },
        CameraDeviceInfo {
            id: "mem-front-truedepth".into(),
            name: "Memory Front TrueDepth".into(),
            position: CameraPosition::Front,
            lens_kind: CameraLensKind::TrueDepth,
            has_flash: false,
            has_torch: false,
            is_multi_cam: false,
            min_zoom: 1.0,
            max_zoom: 3.0,
            neutral_zoom: 1.0,
            min_exposure_bias: -2.0,
            max_exposure_bias: 2.0,
            sensor_orientation_deg: 270,
            min_iso: 50.0,
            max_iso: 1600.0,
            min_exposure_duration_ns: 100_000,
            max_exposure_duration_ns: 500_000_000,
            supports_manual_3a: true,
            supports_wb_gains: true,
            supports_raw: false,
            virtual_switch_over_zoom_factors: Vec::new(),
        },
    ];
    let mut formats = BTreeMap::new();
    formats.insert(
        "mem-back-wide".into(),
        vec![
            CameraFormatInfo {
                format_id: 1,
                photo_width: 4032,
                photo_height: 3024,
                video_width: 1920,
                video_height: 1080,
                min_fps: 15.0,
                max_fps: 60.0,
                supports_video_hdr: true,
                supports_photo_hdr: true,
                supports_low_light_boost: true,
                pixel_format: CameraPixelFormatKind::Nv12,
                supported_stabilization: vec![
                    CameraStabilizationMode::Off,
                    CameraStabilizationMode::Standard,
                    CameraStabilizationMode::Cinematic,
                ],
                supported_photo_dimensions: vec![
                    CameraDimensions {
                        width: 1920,
                        height: 1080,
                    },
                    CameraDimensions {
                        width: 3024,
                        height: 2268,
                    },
                    CameraDimensions {
                        width: 4032,
                        height: 3024,
                    },
                ],
            },
            CameraFormatInfo {
                format_id: 2,
                photo_width: 4032,
                photo_height: 3024,
                video_width: 3840,
                video_height: 2160,
                min_fps: 24.0,
                max_fps: 60.0,
                supports_video_hdr: true,
                supports_photo_hdr: true,
                supports_low_light_boost: false,
                pixel_format: CameraPixelFormatKind::P010,
                supported_stabilization: vec![
                    CameraStabilizationMode::Off,
                    CameraStabilizationMode::Standard,
                ],
                supported_photo_dimensions: vec![
                    CameraDimensions {
                        width: 1920,
                        height: 1080,
                    },
                    CameraDimensions {
                        width: 3840,
                        height: 2160,
                    },
                    CameraDimensions {
                        width: 4032,
                        height: 3024,
                    },
                ],
            },
        ],
    );
    formats.insert(
        "mem-front-truedepth".into(),
        vec![CameraFormatInfo {
            format_id: 10,
            photo_width: 3088,
            photo_height: 2316,
            video_width: 1920,
            video_height: 1080,
            min_fps: 15.0,
            max_fps: 60.0,
            supports_video_hdr: false,
            supports_photo_hdr: true,
            supports_low_light_boost: false,
            pixel_format: CameraPixelFormatKind::Nv12,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
            ],
            supported_photo_dimensions: vec![
                CameraDimensions {
                    width: 1920,
                    height: 1080,
                },
                CameraDimensions {
                    width: 3088,
                    height: 2316,
                },
            ],
        }],
    );
    (devices, formats)
}
