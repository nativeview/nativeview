//! Stateless Direct-FFI implementation of [`crate::spec::SvgHybrid`] bridging foreign SDK
//! callers onto `nativeview-svg`'s SVG markup compiler and flat `nv.res.svg_picture` validator.

use nativeview_abi::NvModStatus;
#[cfg(feature = "markup")]
use nativeview_store::{words_as_le_bytes, FlatResource};

use crate::flat::validate_svg_words_const;
use crate::spec::{SvgHybrid, SvgPictureInfo};
#[cfg(feature = "markup")]
use crate::SvgPicture;

/// Zero-sized stateless Direct-FFI implementation of [`SvgHybrid`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DirectSvgEngine;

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

impl SvgHybrid for DirectSvgEngine {
    fn parse_markup(markup: &str) -> Result<Vec<u8>, NvModStatus> {
        #[cfg(feature = "markup")]
        {
            let pic = SvgPicture::from_markup(markup).map_err(|_| NvModStatus::InvalidArg)?;
            let mut words = Vec::new();
            if !pic.write_words(&mut words) {
                return Err(NvModStatus::Codec);
            }
            Ok(words_as_le_bytes(&words).to_vec())
        }
        #[cfg(not(feature = "markup"))]
        {
            let _ = markup;
            Err(NvModStatus::Unsupported)
        }
    }

    fn parse_markup_bytes(bytes: &[u8]) -> Result<Vec<u8>, NvModStatus> {
        let markup = core::str::from_utf8(bytes).map_err(|_| NvModStatus::InvalidArg)?;
        Self::parse_markup(markup)
    }

    fn inspect_picture(picture_bytes: &[u8]) -> Result<SvgPictureInfo, NvModStatus> {
        let words = decode_le_words(picture_bytes).ok_or(NvModStatus::Codec)?;
        let meta = validate_svg_words_const(&words).ok_or(NvModStatus::Codec)?;
        Ok(SvgPictureInfo {
            view_box_x: meta.view_box.0,
            view_box_y: meta.view_box.1,
            view_box_w: meta.view_box.2,
            view_box_h: meta.view_box.3,
            op_count: words[0],
            word_count: words.len() as u32,
            hash_lo: meta.content_hash as u32,
            hash_hi: (meta.content_hash >> 32) as u32,
        })
    }

    fn validate_picture(picture_bytes: &[u8]) -> bool {
        decode_le_words(picture_bytes).is_some_and(|words| validate_svg_words_const(&words).is_some())
    }
}
