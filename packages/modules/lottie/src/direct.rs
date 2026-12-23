//! Stateless Direct-FFI implementation of [`crate::spec::LottieHybrid`] bridging foreign SDK
//! callers onto `nativeview-lottie`'s zero-`serde_json` Lottie JSON compiler and validator.

use nativeview_abi::NvModStatus;
use nativeview_store::words_as_le_bytes;

use crate::format::{LottieAsset, LottieAssetView, validate_lottie_words};
use crate::spec::{LottieAssetInfo, LottieHybrid};

/// Zero-sized stateless Direct-FFI implementation of [`LottieHybrid`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DirectLottieEngine;

#[inline]
fn decode_le_words(bytes: &[u8]) -> Option<Vec<u32>> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut words = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        words.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Some(words)
}

impl LottieHybrid for DirectLottieEngine {
    fn parse_json(json: &str) -> Result<Vec<u8>, NvModStatus> {
        let asset = LottieAsset::from_json(json).map_err(|_| NvModStatus::InvalidArg)?;
        Ok(words_as_le_bytes(asset.as_words()).to_vec())
    }

    fn parse_json_bytes(json_bytes: &[u8]) -> Result<Vec<u8>, NvModStatus> {
        let asset =
            LottieAsset::from_json_bytes(json_bytes).map_err(|_| NvModStatus::InvalidArg)?;
        Ok(words_as_le_bytes(asset.as_words()).to_vec())
    }

    fn inspect_asset(asset_bytes: &[u8]) -> Result<LottieAssetInfo, NvModStatus> {
        let words = decode_le_words(asset_bytes).ok_or(NvModStatus::Codec)?;
        if !validate_lottie_words(&words) {
            return Err(NvModStatus::Codec);
        }
        let hdr = LottieAssetView(&words).header();
        Ok(LottieAssetInfo {
            hash_lo: hdr.content_hash as u32,
            hash_hi: (hdr.content_hash >> 32) as u32,
            width: hdr.width,
            height: hdr.height,
            fps: hdr.fps,
            in_frame: hdr.in_frame,
            out_frame: hdr.out_frame,
            duration_secs: hdr.duration_secs(),
            layer_count: hdr.layer_count,
            shape_count: hdr.shape_count,
            comp_count: hdr.comp_count,
            word_count: words.len() as u32,
        })
    }

    fn validate_asset(asset_bytes: &[u8]) -> bool {
        decode_le_words(asset_bytes).is_some_and(|words| validate_lottie_words(&words))
    }
}
