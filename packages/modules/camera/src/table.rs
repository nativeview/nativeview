//! The camera preview element: [`CameraPreviewTable`] holds the settings of one preview view
//! (which session it shows and how it is scaled, mirrored and rotated).
//!
//! Everything else (choosing a camera, zoom, torch, focus, photos, video recording) is done
//! through the camera service calls in [`crate::spec`], not through this table.

use nativeview_abi::EventEnum;
pub use nativeview_media_fit::ImageSampling;
use nativeview_store::{NvTable, WordEnum};

/// Minimal presentation events emitted back from camera preview hosts.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum)]
pub enum CameraPreviewEvent {
    /// The preview view is ready to show frames.
    Ready = 0,
    /// The preview view reported an error.
    Error = 1,
}

/// How the camera preview frames are scaled inside the surface bounds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CameraResizeMode {
    /// Scales the image to fill the whole view and crops what does not fit. Default.
    #[default]
    Cover = 0,
    /// Scales the image to fit entirely inside the view, leaving empty bars if the shapes differ.
    Contain = 1,
    /// Stretches the image to the view size, which distorts it if the shapes differ.
    Fill = 2,
}

impl CameraResizeMode {
    /// Lowercase name, e.g. `"cover"`.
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
    /// Mirrors the front camera and leaves the back camera as is. Default.
    #[default]
    Auto = 0,
    /// Never mirrors the preview.
    Never = 1,
    /// Always mirrors the preview.
    Always = 2,
}

impl CameraMirrorMode {
    /// Lowercase name, e.g. `"auto"`.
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
    /// No lock: the preview follows the device orientation. Default.
    #[default]
    Auto = 0,
    /// Locked to portrait, upright.
    Portrait = 1,
    /// Locked to landscape, rotated to the left.
    LandscapeLeft = 2,
    /// Locked to landscape, rotated to the right.
    LandscapeRight = 3,
    /// Locked to portrait, upside down.
    PortraitUpsideDown = 4,
}

impl CameraOrientationLock {
    /// Lowercase, hyphenated name, e.g. `"landscape-left"`.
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

/// Settings of a camera preview view, registered under the name `"nv.camera.preview"`.
///
/// It shows the frames of one camera session; open the session through the camera service.
/// Listeners can subscribe to [`CameraPreviewEvent`].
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
    /// Id of the camera session to show, e.g. `1`. `0` means no session: nothing is shown.
    pub session_id: u32,
    #[effect(paint)]
    #[default(CameraResizeMode::Cover)]
    /// How frames are scaled into the view. Default `Cover`.
    pub fit: CameraResizeMode,
    #[effect(paint)]
    #[default(CameraMirrorMode::Auto)]
    /// Whether the preview is mirrored. Default `Auto`.
    pub mirror: CameraMirrorMode,
    #[effect(paint)]
    #[default(CameraOrientationLock::Auto)]
    /// Orientation the preview is locked to. Default `Auto` (no lock).
    pub orientation_lock: CameraOrientationLock,
    #[effect(paint)]
    #[default(ImageSampling::Auto)]
    /// Image filtering used when frames are scaled. Default `Auto`.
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
