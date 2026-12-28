//! Slim SSR-bootstrap & presentation-only `#[derive(NvTable)]` schema for [`VideoPlayer`]
//! (`"nv.video_player"`, 0 commands, 0 table events).
//!
//! All session lifecycle, playback controls, scrubbing, audio routing, and push events live on
//! the Direct-FFI control plane (`spec/video.nv.rs`, `0x001C`). This table carries only the
//! presentation binding (`session_id`, `fit`, `controls`, `poster_uri`) plus `initial_src` for
//! SSR / `session_id == 0` bootstrap before hydration binds a live session handle.

pub use nativeview_media_fit::{Framing, ImageFit, ImageSampling, ObjectPosition, ViewBox};
use nativeview_store::{NvTable, Str, WordEnum};

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` video session identifier (`0` = unbound / SSR bootstrap).
    pub struct VideoSessionId(pub u32);
}

impl VideoSessionId {
    /// Unbound / SSR bootstrap sentinel (`0`).
    pub const NONE: Self = Self(0);

    /// Returns the raw `u32` session identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` session identifier.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns `true` when no live session is bound (`0`).
    #[must_use]
    #[inline(always)]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Encodes the session identifier into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

impl core::fmt::Display for VideoSessionId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// How video frames are scaled inside the presentation surface bounds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum VideoResizeMode {
    #[default]
    Contain = 0,
    Cover = 1,
    Fill = 2,
    None = 3,
    ScaleDown = 4,
}

impl VideoResizeMode {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Fill => "fill",
            Self::None => "none",
            Self::ScaleDown => "scale-down",
        }
    }

    #[inline]
    const fn swap_contain_cover(code: u32) -> u32 {
        if code < 2 { 1 - code } else { code }
    }

    /// Maps this video resize mode losslessly onto the shared [`ImageFit`] geometry enum.
    #[inline]
    pub const fn to_image_fit(self) -> ImageFit {
        match ImageFit::try_from_word(Self::swap_contain_cover(self as u32)) {
            Some(fit) => fit,
            None => ImageFit::Contain,
        }
    }

    /// Maps a shared [`ImageFit`] losslessly into [`VideoResizeMode`].
    #[inline]
    pub const fn from_image_fit(fit: ImageFit) -> Self {
        match Self::try_from_word(Self::swap_contain_cover(fit as u32)) {
            Some(mode) => mode,
            None => Self::Contain,
        }
    }
}

/// Slim presentation & SSR-bootstrap video player table (`"nv.video_player"`, 0 commands, 0 table events).
///
/// `fit`, `position_*`, and `view_*` together form the video's shared [`Framing`] (CSS
/// `object-fit`, `object-position`, `object-view-box`); read and write them as one value with
/// [`VideoPlayerRef::framing`] / [`VideoPlayerMut::framing`].
#[derive(NvTable)]
#[nv_table(name = "nv.video_player", storage = "sparse", flags = "publish", priority = 120)]
pub struct VideoPlayer {
    #[effect(realize, paint)]
    #[default(VideoSessionId::NONE)]
    pub session_id: VideoSessionId,
    #[effect(paint)]
    #[default(VideoResizeMode::Contain)]
    pub fit: VideoResizeMode,
    #[effect(paint)]
    #[default(true)]
    pub controls: bool,
    #[effect(paint)]
    #[default(ImageSampling::Auto)]
    pub sampling: ImageSampling,
    /// Requests Picture-in-Picture presentation where supported by the host.
    #[effect(realize, paint)]
    #[default(false)]
    pub pip: bool,
    /// Authoritative monotonic generation token for the active Picture-in-Picture request
    /// (`0` = no explicit request / unsolicited OS transitions).
    #[effect(realize, paint)]
    #[default(0u32)]
    pub pip_request_gen: u32,
    #[effect(paint)]
    pub poster_uri: Str,
    #[effect(realize, paint)]
    pub initial_src: Str,
    /// Horizontal alignment fraction of the fitted video ([`ObjectPosition::x`]).
    #[effect(paint)]
    #[default(0.5)]
    pub position_x: f32,
    /// Vertical alignment fraction of the fitted video ([`ObjectPosition::y`]).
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

const _: () = assert!(VideoPlayer::DESC.words() == 14);

nativeview_media_fit::impl_framing_table!(
    VideoPlayerRef,
    VideoPlayerMut,
    VideoPlayerValue,
    VideoResizeMode
);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn video_player_table_is_slim_zero_event_and_roundtrips() {
        assert_eq!(VideoPlayer::DESC.events_word, nativeview_abi::table::NO_VAL_WORD);
        assert_eq!(VideoPlayer::DESC.str_words.count_ones(), 2);

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<VideoPlayer>(n)
            .session_id(VideoSessionId(17))
            .fit(VideoResizeMode::Cover)
            .controls(false)
            .sampling(ImageSampling::Nearest)
            .poster_uri("https://cdn.nv.dev/poster.jpg")
            .initial_src("https://cdn.nv.dev/demo.mp4");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<VideoPlayer>(n).unwrap();
        assert_eq!(row.session_id(), VideoSessionId(17));
        assert_eq!(row.fit(), VideoResizeMode::Cover);
        assert!(!row.controls());
        assert_eq!(row.sampling(), ImageSampling::Nearest);
        assert_eq!(row.poster_uri(), "https://cdn.nv.dev/poster.jpg");
        assert_eq!(row.initial_src(), "https://cdn.nv.dev/demo.mp4");
    }

    #[test]
    fn video_player_defaults_are_well_defined() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<VideoPlayer>(n);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<VideoPlayer>(n).unwrap();
        assert_eq!(row.session_id(), VideoSessionId::NONE);
        assert_eq!(row.fit(), VideoResizeMode::Contain);
        assert!(row.controls());
        assert!(!row.pip());
        assert_eq!(row.pip_request_gen(), 0);
        assert_eq!(row.sampling(), ImageSampling::Auto);
        assert_eq!(row.poster_uri(), "");
        assert_eq!(row.initial_src(), "");
        assert_eq!(row.framing(), Framing::new(ImageFit::Contain));
    }

    #[test]
    fn video_player_framing_all_five_fit_modes_and_pip_roundtrip() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.commit_into(&mut changes);
            n
        };
        for fit in [
            ImageFit::Cover,
            ImageFit::Contain,
            ImageFit::Fill,
            ImageFit::None,
            ImageFit::ScaleDown,
        ] {
            let cropped = Framing::new(fit)
                .with_position(ObjectPosition::new(0.2, 0.8))
                .with_view_box(ViewBox::new(0.1, 0.2, 0.5, 0.6));
            let mut tx = store.tx();
            tx.edit::<VideoPlayer>(n).framing(cropped).pip(true).pip_request_gen(7);
            tx.commit_into(&mut changes);
            let row = store.try_row::<VideoPlayer>(n).unwrap();
            assert_eq!(row.framing(), cropped, "lossless roundtrip for {fit:?}");
            assert!(row.pip());
            assert_eq!(row.pip_request_gen(), 7);
        }
    }
}
