//! The camera preview element: [`CameraPreviewTable`] holds the settings of one preview view
//! (which session it shows and how it is scaled, mirrored and rotated).
//!
//! Everything else (choosing a camera, zoom, torch, focus, photos, video recording) is done
//! through the camera service calls in [`crate::spec`], not through this table.

use core::fmt;

use nativeview_abi::EventEnum;
pub use nativeview_media_fit::{Framing, ImageFit, ImageSampling, ObjectPosition, ViewBox};
use nativeview_resources::external_frame::ExternalMirrorMode;
use nativeview_store::{word_newtype, NvTable, WordEnum};

word_newtype! {
    /// Typed camera session identifier (`0` = no active session).
    pub struct CameraSessionId(pub u32);
}

impl CameraSessionId {
    /// Unbound / inactive camera session (`0`).
    pub const NONE: Self = Self(0);

    /// Returns `true` when no camera session is bound (`0`).
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Returns the raw `u32` session identifier.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` session identifier.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Encodes the session identifier into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

impl fmt::Display for CameraSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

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
    /// Keeps the intrinsic frame dimensions without scaling.
    None = 3,
    /// Scales down like `Contain` only when the frame exceeds the view; never upscales.
    ScaleDown = 4,
}

impl CameraResizeMode {
    /// Lowercase name, e.g. `"cover"`.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        self.to_image_fit().css_keyword()
    }

    /// Maps this camera resize mode losslessly onto the shared [`ImageFit`] geometry enum.
    #[inline]
    pub const fn to_image_fit(self) -> ImageFit {
        match ImageFit::try_from_word(self as u32) {
            Some(fit) => fit,
            None => ImageFit::Cover,
        }
    }

    /// Maps a shared [`ImageFit`] losslessly into [`CameraResizeMode`].
    #[inline]
    pub const fn from_image_fit(fit: ImageFit) -> Self {
        match Self::try_from_word(fit as u32) {
            Some(mode) => mode,
            None => Self::Cover,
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

    /// Maps this mirror policy onto the shared [`ExternalMirrorMode`] renderer enum.
    #[inline]
    pub const fn to_external_mirror(self) -> ExternalMirrorMode {
        match ExternalMirrorMode::try_from_u8(self as u8) {
            Some(mode) => mode,
            None => ExternalMirrorMode::Auto,
        }
    }

    /// Resolves whether a frame whose intrinsic `NV_FRAME_FLAG_MIRRORED` bit is `frame_mirrored`
    /// should be horizontally mirrored on screen.
    #[inline]
    pub const fn resolve_mirror(self, frame_mirrored: bool) -> bool {
        match self {
            Self::Auto => frame_mirrored,
            Self::Never => false,
            Self::Always => true,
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

    /// Clockwise 90° quarter-turn override (`None` when [`Self::Auto`]).
    #[inline]
    pub const fn quarter_turns(self) -> Option<u8> {
        const TURNS: [Option<u8>; 5] = [None, Some(0), Some(1), Some(3), Some(2)];
        TURNS[self as usize]
    }

    /// Resolves effective clockwise 90° quarter turns (`0..=3`), falling back to `frame_turns`
    /// when [`Self::Auto`].
    #[inline]
    pub const fn resolve_quarter_turns(self, frame_turns: u8) -> u8 {
        match self.quarter_turns() {
            Some(t) => t,
            None => frame_turns & 3,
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
    #[default(CameraSessionId::NONE)]
    /// Id of the camera session to show, e.g. `1`. `0` means no session: nothing is shown.
    pub session_id: CameraSessionId,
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
    /// Horizontal alignment fraction of the fitted preview ([`ObjectPosition::x`]).
    #[effect(paint)]
    #[default(0.5)]
    pub position_x: f32,
    /// Vertical alignment fraction of the fitted preview ([`ObjectPosition::y`]).
    #[effect(paint)]
    #[default(0.5)]
    pub position_y: f32,
    /// Left edge of the framed part, as a fraction of the natural width ([`ViewBox::x`]).
    #[effect(paint)]
    pub view_x: f32,
    /// Top edge of the framed part, as a fraction of the natural height ([`ViewBox::y`]).
    #[effect(paint)]
    pub view_y: f32,
    /// Width of the framed part, as a fraction of the natural width ([`ViewBox::w`]).
    #[effect(paint)]
    #[default(1.0)]
    pub view_w: f32,
    /// Height of the framed part, as a fraction of the natural height ([`ViewBox::h`]).
    #[effect(paint)]
    #[default(1.0)]
    pub view_h: f32,
}

const _: () = assert!(CameraPreviewTable::DESC.words() == 9);

nativeview_media_fit::impl_framing_table!(
    CameraPreviewTableRef,
    CameraPreviewTableMut,
    CameraPreviewTableValue,
    CameraResizeMode
);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn camera_preview_table_is_slim_and_roundtrips() {
        // 1 events word + 2 packed presentation words + 6 framing f32 words = 9 u32 words, 0 strings.
        assert_eq!(CameraPreviewTable::DESC.words(), 9);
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
            .session_id(CameraSessionId(42))
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::LandscapeLeft)
            .sampling(ImageSampling::High);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<CameraPreviewTable>(n).unwrap();
        assert_eq!(row.session_id(), CameraSessionId(42));
        assert_eq!(row.fit(), CameraResizeMode::Contain);
        assert_eq!(row.mirror(), CameraMirrorMode::Always);
        assert_eq!(row.orientation_lock(), CameraOrientationLock::LandscapeLeft);
        assert_eq!(row.sampling(), ImageSampling::High);
        assert_eq!(CameraPreviewEvent::Ready.event_id().raw(), 0);
        assert_eq!(CameraPreviewEvent::Error.event_id().raw(), 1);
        assert_eq!(row.framing(), Framing::new(ImageFit::Contain));

        for fit in [
            ImageFit::Cover,
            ImageFit::Contain,
            ImageFit::Fill,
            ImageFit::None,
            ImageFit::ScaleDown,
        ] {
            let framed = Framing::new(fit)
                .with_position(ObjectPosition::new(0.25, 0.75))
                .with_view_box(ViewBox::new(0.1, 0.2, 0.6, 0.5));
            let mut tx = store.tx();
            tx.edit::<CameraPreviewTable>(n).framing(framed);
            tx.commit_into(&mut changes);
            assert_eq!(
                store.try_row::<CameraPreviewTable>(n).unwrap().framing(),
                framed,
                "lossless roundtrip for {fit:?}"
            );
        }
    }
}
