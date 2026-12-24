//! Pull-based `Content-Encoding` decoding (`gzip`, `deflate`, `br`) over a framed body reader.

use std::io::Read;

use crate::error::HttpError;

use super::downcast_http_io_err;

const BROTLI_INPUT_BUF_BYTES: usize = 4096;

/// Supported HTTP `Content-Encoding` modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContentEncoding {
    Identity,
    Gzip,
    Deflate,
    Brotli,
}

pub(crate) fn parse_content_encoding(raw: Option<&str>) -> Result<ContentEncoding, HttpError> {
    let token = raw.unwrap_or("").trim();
    let is = |name: &str| token.eq_ignore_ascii_case(name);
    if token.is_empty() || is("identity") {
        Ok(ContentEncoding::Identity)
    } else if is("gzip") || is("x-gzip") {
        Ok(ContentEncoding::Gzip)
    } else if is("deflate") {
        Ok(ContentEncoding::Deflate)
    } else if is("br") {
        Ok(ContentEncoding::Brotli)
    } else {
        Err(HttpError::Decompression(format!(
            "unsupported Content-Encoding '{token}'"
        )))
    }
}

/// Content decoder pulling from `R`; each read produces at most the caller's buffer length, so a
/// compressed payload never expands beyond the space the caller provided.
pub(crate) enum Decoder<R: Read> {
    Identity(R),
    Gzip(Box<flate2::read::MultiGzDecoder<R>>),
    Deflate(Box<flate2::read::ZlibDecoder<R>>),
    Brotli(Box<brotli_decompressor::Decompressor<R>>),
}

impl<R: Read> Decoder<R> {
    pub(crate) fn new(encoding: ContentEncoding, raw: R) -> Self {
        match encoding {
            ContentEncoding::Identity => Self::Identity(raw),
            ContentEncoding::Gzip => Self::Gzip(Box::new(flate2::read::MultiGzDecoder::new(raw))),
            ContentEncoding::Deflate => {
                Self::Deflate(Box::new(flate2::read::ZlibDecoder::new(raw)))
            }
            ContentEncoding::Brotli => Self::Brotli(Box::new(
                brotli_decompressor::Decompressor::new(raw, BROTLI_INPUT_BUF_BYTES),
            )),
        }
    }

    pub(crate) fn get_ref(&self) -> &R {
        match self {
            Self::Identity(r) => r,
            Self::Gzip(d) => d.get_ref(),
            Self::Deflate(d) => d.get_ref(),
            Self::Brotli(d) => d.get_ref(),
        }
    }

    pub(crate) fn get_mut(&mut self) -> &mut R {
        match self {
            Self::Identity(r) => r,
            Self::Gzip(d) => d.get_mut(),
            Self::Deflate(d) => d.get_mut(),
            Self::Brotli(d) => d.get_mut(),
        }
    }

    /// Reads decoded bytes (`0` at the end of the content), reporting wire failures unchanged and
    /// corrupt or truncated content as [`HttpError::Decompression`].
    pub(crate) fn read_decoded(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let (result, compressed) = match self {
            Self::Identity(r) => (r.read(buf), false),
            Self::Gzip(d) => (d.read(buf), true),
            Self::Deflate(d) => (d.read(buf), true),
            Self::Brotli(d) => (d.read(buf), true),
        };
        result.map_err(|err| match downcast_http_io_err(&err) {
            Some(http_err) => http_err,
            None if compressed => HttpError::Decompression(err.to_string()),
            None => HttpError::Io(err.to_string()),
        })
    }
}
