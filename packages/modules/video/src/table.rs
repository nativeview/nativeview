//! Slim SSR-bootstrap & presentation-only `#[derive(NvTable)]` schema for [`VideoPlayer`]
//! (`"nv.video_player"`, 0 commands, 0 table events).
//!
//! All session lifecycle, playback controls, scrubbing, audio routing, and push events live on
//! the Direct-FFI control plane (`spec/video.nv.rs`, `0x001C`). This table carries only the
//! presentation binding (`session_id`, `fit`, `controls`, `poster_uri`) plus `initial_src` for
//! SSR / `session_id == 0` bootstrap before hydration binds a live session handle.

pub use nativeview_media_fit::ImageSampling;
use nativeview_media_fit::ImageFit;
use nativeview_store::{NvTable, Str, WordEnum};

/// How video frames are scaled inside the presentation surface bounds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum VideoResizeMode {
    #[default]
    Contain = 0,
    Cover = 1,
    Fill = 2,
}

impl VideoResizeMode {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Fill => "fill",
        }
    }

    /// Maps this video resize mode onto the shared [`ImageFit`] geometry enum.
    #[inline]
    pub const fn to_image_fit(self) -> ImageFit {
        match self {
            Self::Contain => ImageFit::Contain,
            Self::Cover => ImageFit::Cover,
            Self::Fill => ImageFit::Fill,
        }
    }
}

/// Slim presentation & SSR-bootstrap video player table (`"nv.video_player"`, 0 commands, 0 table events).
#[derive(NvTable)]
#[nv_table(name = "nv.video_player", storage = "sparse", flags = "publish", priority = 120)]
pub struct VideoPlayer {
    #[effect(realize, paint)]
    #[default(0u32)]
    pub session_id: u32,
    #[effect(paint)]
    #[default(VideoResizeMode::Contain)]
    pub fit: VideoResizeMode,
    #[effect(paint)]
    #[default(true)]
    pub controls: bool,
    #[effect(paint)]
    #[default(ImageSampling::Auto)]
    pub sampling: ImageSampling,
    #[effect(paint)]
    pub poster_uri: Str,
    #[effect(realize, paint)]
    pub initial_src: Str,
}

const _: () = assert!(VideoPlayer::DESC.words() == 6);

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
            .session_id(17)
            .fit(VideoResizeMode::Cover)
            .controls(false)
            .sampling(ImageSampling::Nearest)
            .poster_uri("https://cdn.nv.dev/poster.jpg")
            .initial_src("https://cdn.nv.dev/demo.mp4");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<VideoPlayer>(n).unwrap();
        assert_eq!(row.session_id(), 17);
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
        assert_eq!(row.session_id(), 0);
        assert_eq!(row.fit(), VideoResizeMode::Contain);
        assert!(row.controls());
        assert_eq!(row.sampling(), ImageSampling::Auto);
        assert_eq!(row.poster_uri(), "");
        assert_eq!(row.initial_src(), "");
    }
}
