//! Flat 4-byte-aligned [`FlatResource`] binary layout for compiled [`LottieAsset`]s
//! (`nv.res.lottie`) and zero-copy [`LottieAssetView`] reader.

mod validate;

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{words_as_le_bytes, FlatResource, PrevalidatedWords, ValidatedWords};

use crate::policy::{
    LOTTIE_COMP_WORDS, LOTTIE_HEADER_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_WORDS,
    LOTTIE_PATH_KF_WORDS, LOTTIE_SHAPE_WORDS, LOTTIE_TRACK_WORDS,
};

pub use self::validate::validate_lottie_words;

/// Stable `FlatResource::KIND` key for `LottieAsset` (`Key64::of("nv.res.lottie")`).
pub const LOTTIE_ASSET_KIND: Key64 = Key64::of("nv.res.lottie");

/// Maximum word count accepted in a single validated `LottieAsset` (`2 MiB`).
pub const MAX_LOTTIE_WORDS: usize = 512 * 1024;

/// Decoded header metadata of a validated [`LottieAsset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LottieHeader {
    /// Deterministic XXH64 content hash over header metadata + body words.
    pub content_hash: u64,
    /// Composition width in Lottie coordinate units.
    pub width: f32,
    /// Composition height in Lottie coordinate units.
    pub height: f32,
    /// Frame rate in frames per second (`fr`).
    pub fps: f32,
    /// Start frame (`ip`).
    pub in_frame: f32,
    /// End frame (`op`).
    pub out_frame: f32,
    /// Total layer count across root and precompositions.
    pub layer_count: u32,
    /// Total flat shape item count.
    pub shape_count: u32,
    /// Total animation track count.
    pub track_count: u32,
    /// Total numeric keyframe count.
    pub keyframe_count: u32,
    /// Total bezier path keyframe count.
    pub path_kf_count: u32,
    /// Total float pool length.
    pub float_count: u32,
    /// Total composition count (`>= 1`; `0` is root).
    pub comp_count: u32,
}

impl LottieHeader {
    /// Duration of the composition in frames (`(out_frame - in_frame).max(0.0)`).
    #[inline]
    #[must_use]
    pub fn duration_frames(self) -> f32 {
        (self.out_frame - self.in_frame).max(0.0)
    }

    /// Duration of the composition in seconds.
    #[inline]
    #[must_use]
    pub fn duration_secs(self) -> f32 {
        if self.fps > 0.0 {
            self.duration_frames() / self.fps
        } else {
            0.0
        }
    }
}

/// Section word offsets inside a validated `nv.res.lottie` word slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LottieSectionOffsets {
    pub(crate) comps: usize,
    pub(crate) layers: usize,
    pub(crate) shapes: usize,
    pub(crate) tracks: usize,
    pub(crate) keyframes: usize,
    pub(crate) path_kfs: usize,
    pub(crate) floats: usize,
    pub(crate) total_words: usize,
}

#[inline]
pub(crate) fn compute_offsets(
    comp_count: usize,
    layer_count: usize,
    shape_count: usize,
    track_count: usize,
    keyframe_count: usize,
    path_kf_count: usize,
    float_count: usize,
) -> Option<LottieSectionOffsets> {
    let comps = LOTTIE_HEADER_WORDS;
    let layers = comps.checked_add(comp_count.checked_mul(LOTTIE_COMP_WORDS)?)?;
    let shapes = layers.checked_add(layer_count.checked_mul(LOTTIE_LAYER_WORDS)?)?;
    let tracks = shapes.checked_add(shape_count.checked_mul(LOTTIE_SHAPE_WORDS)?)?;
    let keyframes = tracks.checked_add(track_count.checked_mul(LOTTIE_TRACK_WORDS)?)?;
    let path_kfs = keyframes.checked_add(keyframe_count.checked_mul(LOTTIE_KEYFRAME_WORDS)?)?;
    let floats = path_kfs.checked_add(path_kf_count.checked_mul(LOTTIE_PATH_KF_WORDS)?)?;
    let total_words = floats.checked_add(float_count)?;
    Some(LottieSectionOffsets {
        comps,
        layers,
        shapes,
        tracks,
        keyframes,
        path_kfs,
        floats,
        total_words,
    })
}

/// Computes the deterministic content hash stored in header words `[2..4]` (`xxh64(words[4..], 0)`).
#[inline]
#[must_use]
pub fn compute_lottie_content_hash(words: &[u32]) -> u64 {
    if words.len() <= 4 {
        return 0;
    }
    nativeview_hash::xxh64(words_as_le_bytes(&words[4..]), 0)
}

/// Computes the `ResourceStore` dedup hash matching `FlatResource` (`xxh64(le_bytes, KIND.0)`).
#[inline]
#[must_use]
pub fn compute_lottie_resource_hash(words: &[u32]) -> u64 {
    nativeview_hash::xxh64(words_as_le_bytes(words), LOTTIE_ASSET_KIND.0)
}

/// Immutable, validated, content-hashed compiled Lottie animation (`nv.res.lottie`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LottieAsset {
    words: Arc<[u32]>,
    resource_hash: u64,
}

impl LottieAsset {
    /// Parses standard Lottie JSON (using `nativeview_codec::json::JsonScanner`, zero `serde_json`)
    /// into a validated flat [`LottieAsset`].
    pub fn from_json(json: &str) -> Result<Self, crate::parser::LottieParseError> {
        crate::parser::parse_lottie_json(json)
    }

    /// Parses standard Lottie JSON from UTF-8 bytes into a validated flat [`LottieAsset`].
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, crate::parser::LottieParseError> {
        crate::parser::parse_lottie_json_bytes(bytes)
    }

    /// Validates and wraps raw canonical `nv.res.lottie` flat words; returns `None` if invalid.
    #[must_use]
    pub fn from_words(words: &[u32]) -> Option<Self> {
        if !validate_lottie_words(words) {
            return None;
        }
        let arc: Arc<[u32]> = Arc::from(words);
        let resource_hash = compute_lottie_resource_hash(&arc);
        Some(Self {
            words: arc,
            resource_hash,
        })
    }

    pub(crate) fn from_built_words(mut words: Vec<u32>) -> Option<Self> {
        if words.len() < LOTTIE_HEADER_WORDS {
            return None;
        }
        let hash = compute_lottie_content_hash(&words);
        words[2] = hash as u32;
        words[3] = (hash >> 32) as u32;
        if !validate_lottie_words(&words) {
            return None;
        }
        let arc: Arc<[u32]> = Arc::from(words);
        let resource_hash = compute_lottie_resource_hash(&arc);
        Some(Self {
            words: arc,
            resource_hash,
        })
    }

    /// Zero-copy borrowed [`LottieAssetView`] over this asset's flat word slab.
    #[inline]
    #[must_use]
    pub fn view(&self) -> LottieAssetView<'_> {
        LottieAssetView(&self.words)
    }

    /// Raw canonical `u32` words backing this asset.
    #[inline]
    #[must_use]
    pub fn as_words(&self) -> &[u32] {
        &self.words
    }

    /// Decoded header metadata (`width`, `height`, `fps`, `in_frame`, `out_frame`, counts).
    #[inline]
    #[must_use]
    pub fn header(&self) -> LottieHeader {
        self.view().header()
    }

    /// Deterministic XXH64 content hash stored in the asset header.
    #[inline]
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        self.view().content_hash()
    }
}

/// Zero-copy borrowed view over validated flat [`LottieAsset`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LottieAssetView<'a>(pub(crate) &'a [u32]);

impl<'a> LottieAssetView<'a> {
    /// Raw validated words backing this view.
    #[inline(always)]
    #[must_use]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Deterministic XXH64 content hash stored in header words `[2..4]`.
    #[inline(always)]
    #[must_use]
    pub const fn content_hash(self) -> u64 {
        (self.0[2] as u64) | ((self.0[3] as u64) << 32)
    }

    /// Decodes the header metadata of this validated asset.
    #[inline]
    #[must_use]
    pub const fn header(self) -> LottieHeader {
        LottieHeader {
            content_hash: self.content_hash(),
            width: f32::from_bits(self.0[4]),
            height: f32::from_bits(self.0[5]),
            fps: f32::from_bits(self.0[6]),
            in_frame: f32::from_bits(self.0[7]),
            out_frame: f32::from_bits(self.0[8]),
            layer_count: self.0[9],
            shape_count: self.0[10],
            track_count: self.0[11],
            keyframe_count: self.0[12],
            path_kf_count: self.0[13],
            float_count: self.0[14],
            comp_count: self.0[15],
        }
    }

    #[inline]
    pub(crate) fn offsets(self) -> LottieSectionOffsets {
        let h = self.header();
        let comps = LOTTIE_HEADER_WORDS;
        let layers = comps + (h.comp_count as usize) * LOTTIE_COMP_WORDS;
        let shapes = layers + (h.layer_count as usize) * LOTTIE_LAYER_WORDS;
        let tracks = shapes + (h.shape_count as usize) * LOTTIE_SHAPE_WORDS;
        let keyframes = tracks + (h.track_count as usize) * LOTTIE_TRACK_WORDS;
        let path_kfs = keyframes + (h.keyframe_count as usize) * LOTTIE_KEYFRAME_WORDS;
        let floats = path_kfs + (h.path_kf_count as usize) * LOTTIE_PATH_KF_WORDS;
        LottieSectionOffsets {
            comps,
            layers,
            shapes,
            tracks,
            keyframes,
            path_kfs,
            floats,
            total_words: self.0.len(),
        }
    }
}

impl FlatResource for LottieAsset {
    const KIND: Key64 = LOTTIE_ASSET_KIND;
    type View<'a> = LottieAssetView<'a>;

    #[inline]
    fn validated_words_with_hash(&self) -> Option<PrevalidatedWords<'_, Self>> {
        // SAFETY: `LottieAsset` is only constructed after `validate_lottie_words(&words)` succeeds,
        // `MAX_LOTTIE_WORDS <= MAX_RESOURCE_WORDS`, `resource_hash` is computed with `Self::KIND.0`,
        // and `LottieAsset` embeds zero child `ResourceId`s.
        Some(unsafe { PrevalidatedWords::new_unchecked(&self.words, self.resource_hash) })
    }

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.extend_from_slice(&self.words);
        true
    }

    #[inline]
    fn validate(words: &[u32]) -> bool {
        validate_lottie_words(words)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> LottieAssetView<'_> {
        LottieAssetView(words.as_slice())
    }
}
