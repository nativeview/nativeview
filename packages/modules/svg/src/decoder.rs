//! [`nativeview_resources::ResourceDecoder`] implementations for [`SvgPicture`]:
//! - [`SvgFlatResourceDecoder`]: validates and decodes little-endian flat `nv.res.svg_picture`
//!   word buffers (always available under default features).
//! - [`SvgMarkupResourceDecoder`]: parses static `<svg>` XML markup (behind feature `markup`).

use std::mem::size_of;
use std::sync::{Arc, OnceLock};

use nativeview_codec::{ByteReader, CodecError};
use nativeview_resources::{DecodedResource, DecoderChain, ResourceDecodeError, ResourceDecoder};

use crate::{SvgPicture, VectorPathCmd, VectorShape, MAX_SVG_OPS};

/// Minimum flat `nv.res.svg_picture` payload length in bytes (`7` header `u32` words).
const FLAT_HEADER_BYTES: usize = 7 * 4;

/// The process-wide [`SvgPicture`] decoder chain ([`DecoderChain::global`]) seeded with
/// [`SvgFlatResourceDecoder`] and, with feature `markup`, [`SvgMarkupResourceDecoder`] as its
/// lowest-priority built-ins. Other modules register extra SVG formats here.
pub fn svg_decoders() -> &'static DecoderChain<SvgPicture, ()> {
    static CHAIN: OnceLock<&'static DecoderChain<SvgPicture, ()>> = OnceLock::new();
    CHAIN.get_or_init(|| {
        let chain = DecoderChain::global();
        chain.push(Arc::new(SvgFlatResourceDecoder));
        #[cfg(feature = "markup")]
        chain.push(Arc::new(SvgMarkupResourceDecoder));
        chain
    })
}

impl SvgPicture {
    /// Decodes flat `nv.res.svg_picture` words (little-endian bytes) or, with feature `markup`,
    /// SVG markup through [`svg_decoders`]; [`ResourceDecodeError::UnsupportedFormat`] when no
    /// registered decoder recognizes `bytes`.
    pub fn decode(bytes: &[u8]) -> Result<Self, ResourceDecodeError> {
        match svg_decoders().decode(bytes, &()) {
            Some(result) => result.map(|decoded| decoded.value),
            None => Err(ResourceDecodeError::UnsupportedFormat),
        }
    }
}

fn estimate_picture_bytes(pic: &SvgPicture) -> usize {
    if let Some(words) = pic.as_words() {
        return size_of::<SvgPicture>()
            .saturating_add(words.len().saturating_mul(size_of::<u32>()))
            .max(1);
    }
    let shape_bytes: usize = pic
        .shapes()
        .iter()
        .map(|s| size_of::<VectorShape>() + s.path.len().saturating_mul(size_of::<VectorPathCmd>()))
        .sum();
    size_of::<SvgPicture>().saturating_add(shape_bytes).max(1)
}

/// [`ResourceDecoder`] decoding little-endian flat `nv.res.svg_picture` word buffers into
/// [`SvgPicture`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgFlatResourceDecoder;

impl ResourceDecoder<SvgPicture, ()> for SvgFlatResourceDecoder {
    fn name(&self) -> &'static str {
        "svg-flat"
    }

    fn can_decode(&self, bytes: &[u8]) -> bool {
        if bytes.len() < FLAT_HEADER_BYTES || !bytes.len().is_multiple_of(4) {
            return false;
        }
        // Header words: `[op_count, _, _, view_x, view_y, view_w, view_h]`.
        let header = || -> Result<bool, CodecError> {
            let mut r = ByteReader::new(bytes);
            if r.read_u32()? as usize > MAX_SVG_OPS {
                return Ok(false);
            }
            r.skip(8)?;
            let [vx, vy, vw, vh] = [r.read_f32_raw()?, r.read_f32_raw()?, r.read_f32_raw()?, r.read_f32_raw()?];
            Ok([vx, vy, vw, vh].iter().all(|v| v.is_finite()) && vw > 0.0 && vh > 0.0)
        };
        header().unwrap_or(false)
    }

    fn decode(
        &self,
        bytes: &[u8],
        _params: &(),
    ) -> Option<Result<DecodedResource<SvgPicture>, ResourceDecodeError>> {
        if !self.can_decode(bytes) {
            return None;
        }
        let mut words = Vec::new();
        ByteReader::new(bytes).read_u32_words_into(bytes.len() / 4, &mut words).ok()?;
        match SvgPicture::from_words(&words) {
            Some(pic) => {
                let cost = estimate_picture_bytes(&pic).max(bytes.len());
                Some(Ok(DecodedResource::new(pic, cost)))
            }
            None => Some(Err(ResourceDecodeError::Corrupt(
                "invalid flat nv.res.svg_picture words".to_string(),
            ))),
        }
    }
}

/// [`ResourceDecoder`] parsing static `<svg>` XML markup into [`SvgPicture`] (feature `markup`).
#[cfg(feature = "markup")]
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgMarkupResourceDecoder;

#[cfg(feature = "markup")]
impl ResourceDecoder<SvgPicture, ()> for SvgMarkupResourceDecoder {
    fn name(&self) -> &'static str {
        "svg-markup"
    }

    fn can_decode(&self, bytes: &[u8]) -> bool {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        let trimmed = bytes.trim_ascii_start();
        starts_with_ascii_ci(trimmed, b"<svg")
            || starts_with_ascii_ci(trimmed, b"<?xml")
            || trimmed.starts_with(b"<!--")
            || starts_with_ascii_ci(trimmed, b"<!doctype")
    }

    fn decode(
        &self,
        bytes: &[u8],
        _params: &(),
    ) -> Option<Result<DecodedResource<SvgPicture>, ResourceDecodeError>> {
        if !self.can_decode(bytes) {
            return None;
        }
        if bytes.len() > crate::MAX_SVG_MARKUP_BYTES {
            return Some(Err(ResourceDecodeError::TooLarge {
                size: bytes.len(),
                limit: crate::MAX_SVG_MARKUP_BYTES,
            }));
        }
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => return Some(Err(ResourceDecodeError::Corrupt(format!("non-UTF-8 SVG markup: {e}")))),
        };
        match SvgPicture::from_markup(text) {
            Ok(pic) => {
                let cost = estimate_picture_bytes(&pic);
                Some(Ok(DecodedResource::new(pic, cost)))
            }
            Err(err) => Some(Err(ResourceDecodeError::Corrupt(err.to_string()))),
        }
    }
}

#[cfg(feature = "markup")]
#[inline]
fn starts_with_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .get(..needle.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(needle))
}
