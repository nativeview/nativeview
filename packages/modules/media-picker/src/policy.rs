//! Single-source media-picker bounds, validation policy, and Direct-FFI contract rules.

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::{NvModStatus, SurfaceToken};

use crate::spec::{
    EmbeddedPickerOptions, MediaPickerContract, MediaPickerOptions, PickedMedia,
    SystemCaptureOptions,
};

nativeview_abi::nv_policy! {
    /// The selection cap every native picker host applies when `max_selection == 0` ("up to the
    /// policy cap") and rejects above (`nativeview_media_picker::policy`).
    pub policy MEDIA_PICKER_POLICY = "media-picker" in PolicyHome::Module("media-picker"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/media-picker/apple/Sources/NativeViewMediaPickerAppleCore/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/media-picker/android/src/main/kotlin/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/media-picker/web/js/",
        },
    ];
    /// Maximum selectable items in a single pick or embedded picker session.
    pub const MEDIA_PICKER_MAX_SELECTION: u32 = 100;
}

// Rust-side contract bounds: [`MediaPickerRules`] validates requests against them before any host
// sees one, and no host reads them, so they are plain constants rather than generated host policy.

/// Maximum preselected or deselected asset IDs accepted in a single call.
pub const MEDIA_PICKER_MAX_ASSET_IDS: usize = 100;
/// Maximum UTF-8 byte length of a single picker asset identifier.
pub const MEDIA_PICKER_MAX_ASSET_ID_BYTES: usize = 512;
/// Maximum UTF-8 byte length of a returned file path or URI.
pub const MEDIA_PICKER_MAX_URI_BYTES: usize = 4 * 1024;
/// Maximum requested video capture duration in seconds (1 hour).
pub const MEDIA_PICKER_MAX_VIDEO_DURATION_SECS: u32 = 3600;

/// Validates a list of picker asset IDs (count, non-empty, byte length, no control chars).
#[inline]
pub fn validate_asset_ids(ids: &[String]) -> Result<(), NvModStatus> {
    if ids.len() > MEDIA_PICKER_MAX_ASSET_IDS {
        return Err(NvModStatus::InvalidArg);
    }
    for id in ids {
        if id.is_empty()
            || id.len() > MEDIA_PICKER_MAX_ASSET_ID_BYTES
            || id.bytes().any(|b| b < 0x20 || b == 0x7F)
        {
            return Err(NvModStatus::InvalidArg);
        }
    }
    Ok(())
}

/// Validates [`MediaPickerOptions`] before dispatching to a host backend.
#[inline]
pub fn validate_picker_options(opts: &MediaPickerOptions) -> Result<(), NvModStatus> {
    if opts.max_selection > MEDIA_PICKER_MAX_SELECTION {
        return Err(NvModStatus::InvalidArg);
    }
    validate_asset_ids(&opts.preselected_asset_ids)?;
    if opts.max_selection > 0 && opts.preselected_asset_ids.len() > opts.max_selection as usize {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates [`SystemCaptureOptions`] before launching the OS system camera sheet.
#[inline]
pub fn validate_capture_options(opts: &SystemCaptureOptions) -> Result<(), NvModStatus> {
    if opts.max_video_duration_secs > MEDIA_PICKER_MAX_VIDEO_DURATION_SECS {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates [`EmbeddedPickerOptions`] before opening or updating an inline picker session.
#[inline]
pub fn validate_embedded_options(opts: &EmbeddedPickerOptions) -> Result<(), NvModStatus> {
    if opts.max_selection > MEDIA_PICKER_MAX_SELECTION {
        return Err(NvModStatus::InvalidArg);
    }
    validate_asset_ids(&opts.preselected_asset_ids)?;
    if opts.max_selection > 0 && opts.preselected_asset_ids.len() > opts.max_selection as usize {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Shared Direct-FFI contract enforcer bound to `MediaPickerSpec`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MediaPickerRules;

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

fn gated<T>(
    gate: Result<(), NvModStatus>,
    on_done: Done<T>,
    next: impl FnOnce(Done<T>) -> Option<u64>,
) -> Option<u64> {
    match gate {
        Ok(()) => next(on_done),
        Err(e) => {
            on_done(Err(e));
            None
        }
    }
}

impl MediaPickerContract for MediaPickerRules {
    fn pick_media(
        _surface: SurfaceToken,
        opts: MediaPickerOptions,
        on_done: Done<Vec<PickedMedia>>,
        next: impl FnOnce(MediaPickerOptions, Done<Vec<PickedMedia>>) -> Option<u64>,
    ) -> Option<u64> {
        gated(validate_picker_options(&opts), on_done, |d| next(opts, d))
    }

    fn capture_media(
        _surface: SurfaceToken,
        opts: SystemCaptureOptions,
        on_done: Done<Option<PickedMedia>>,
        next: impl FnOnce(SystemCaptureOptions, Done<Option<PickedMedia>>) -> Option<u64>,
    ) -> Option<u64> {
        gated(validate_capture_options(&opts), on_done, |d| next(opts, d))
    }

    fn open_embedded(
        _surface: SurfaceToken,
        opts: EmbeddedPickerOptions,
        mut next: impl FnMut(EmbeddedPickerOptions) -> Result<u32, NvModStatus>,
    ) -> Result<u32, NvModStatus> {
        validate_embedded_options(&opts)?;
        next(opts)
    }

    fn update_embedded(
        _surface: SurfaceToken,
        picker_id: u32,
        opts: EmbeddedPickerOptions,
        mut next: impl FnMut(u32, EmbeddedPickerOptions) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        if picker_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        validate_embedded_options(&opts)?;
        next(picker_id, opts)
    }

    fn deselect_items(
        _surface: SurfaceToken,
        picker_id: u32,
        asset_ids: Vec<String>,
        mut next: impl FnMut(u32, Vec<String>) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        if picker_id == 0 || asset_ids.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        validate_asset_ids(&asset_ids)?;
        next(picker_id, asset_ids)
    }

    fn close_embedded(
        _surface: SurfaceToken,
        picker_id: u32,
        mut next: impl FnMut(u32) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        if picker_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        next(picker_id)
    }
}
