//! Slim presentation-only `#[derive(NvTable)]` schema for [`CameraPreviewTable`]
//! (`"nv.camera.preview"`, 0 commands).
//!
//! All session configuration, device selection, zoom/torch/focus controls, photo capture, and
//! video recording live on the Direct-FFI control plane (`spec/camera.nv.rs`, `0x0019`).
//! This table carries only the 2 packed presentation words (`session_id` + `fit`/`mirror`/
//! `orientation_lock`) plus the minimal presentation event mask (`Ready` / `Error`).

use nativeview_abi::EventEnum;
pub use nativeview_media_fit::ImageSampling;
use nativeview_store::{NvTable, WordEnum};

/// Minimal presentation events emitted back from camera preview hosts.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum)]
pub enum CameraPreviewEvent {
    Ready = 0,
    Error = 1,
}

/// How the camera preview frames are scaled inside the surface bounds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CameraResizeMode {
    #[default]
    Cover = 0,
    Contain = 1,
    Fill = 2,
}

impl CameraResizeMode {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
            Self::Fill => "fill",
        }
    }
}

/// Horizontal mirror policy for the camera preview surface.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CameraMirrorMode {
    #[default]
    Auto = 0,
    Never = 1,
    Always = 2,
}

impl CameraMirrorMode {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Never => "never",
            Self::Always => "always",
        }
    }
}

/// Optional orientation lock for the camera preview surface.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CameraOrientationLock {
    #[default]
    Auto = 0,
    Portrait = 1,
    LandscapeLeft = 2,
    LandscapeRight = 3,
    PortraitUpsideDown = 4,
}

impl CameraOrientationLock {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Portrait => "portrait",
            Self::LandscapeLeft => "landscape-left",
            Self::LandscapeRight => "landscape-right",
            Self::PortraitUpsideDown => "portrait-upside-down",
        }
    }
}

/// Lean presentation-only camera preview surface table (`"nv.camera.preview"`, 0 commands).
///
/// Word layout (3 `u32` words total = 12 bytes, 0 strings, 0 commands):
/// - Word 0: `EventSet<CameraPreviewEvent>` listener mask (`Ready` / `Error`).
/// - Word 1: `session_id: u32` (`0` = unbound).
/// - Word 2: packed `fit` (2 b) | `mirror` (2 b) | `orientation_lock` (3 b) | `sampling` (2 b).
#[derive(NvTable)]
#[nv_table(
    name = "nv.camera.preview",
    storage = "sparse",
    flags = "publish",
    priority = 120,
    events = CameraPreviewEvent
)]
pub struct CameraPreviewTable {
    #[effect(realize, paint)]
    #[default(0u32)]
    pub session_id: u32,
    #[effect(paint)]
    #[default(CameraResizeMode::Cover)]
    pub fit: CameraResizeMode,
    #[effect(paint)]
    #[default(CameraMirrorMode::Auto)]
    pub mirror: CameraMirrorMode,
    #[effect(paint)]
    #[default(CameraOrientationLock::Auto)]
    pub orientation_lock: CameraOrientationLock,
    #[effect(paint)]
    #[default(ImageSampling::Auto)]
    pub sampling: ImageSampling,
}

const _: () = assert!(CameraPreviewTable::DESC.words() == 3);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn camera_preview_table_is_slim_and_roundtrips() {
        // 1 events word + 2 packed presentation words = 3 u32 words, 0 strings.
        assert_eq!(CameraPreviewTable::DESC.words(), 3);
        assert_eq!(CameraPreviewTable::DESC.str_words, 0);
        assert_ne!(
            CameraPreviewTable::DESC.events_word,
            nativeview_abi::table::NO_VAL_WORD
        );

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<CameraPreviewTable>(n)
            .session_id(42)
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::LandscapeLeft)
            .sampling(ImageSampling::High);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<CameraPreviewTable>(n).unwrap();
        assert_eq!(row.session_id(), 42);
        assert_eq!(row.fit(), CameraResizeMode::Contain);
        assert_eq!(row.mirror(), CameraMirrorMode::Always);
        assert_eq!(row.orientation_lock(), CameraOrientationLock::LandscapeLeft);
        assert_eq!(row.sampling(), ImageSampling::High);
        assert_eq!(CameraPreviewEvent::Ready.event_id().raw(), 0);
        assert_eq!(CameraPreviewEvent::Error.event_id().raw(), 1);
    }
}
