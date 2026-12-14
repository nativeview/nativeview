//! Little-endian binary [`SearchIndex`] encoder and bounds-checked decoder with an XXH64 trailer.

use std::collections::HashMap;
use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};
use nativeview_hash::xxh64;

use crate::search::{Posting, SearchDoc, SearchIndex, extract_trigrams};

/// 16-byte ASCII magic header identifying a binary [`SearchIndex`] artifact.
pub const SEARCH_INDEX_MAGIC: &[u8; 16] = b"NV_SEARCH_INDEX\0";
/// Current binary [`SearchIndex`] wire format version.
///
/// Format v2 omits the redundant serialized trigram table (rebuilt in memory from `tokens` on
/// decode) and encodes sorted posting lists using delta + LEB128 varints.
pub const SEARCH_INDEX_VERSION: u16 = 2;
/// Canonical static-site filename for the compiled binary search index.
pub const SEARCH_INDEX_FILE_NAME: &str = "search.nv-idx";

const HEADER_BYTES: usize = SEARCH_INDEX_MAGIC.len() + 2 + 2 + 4 + 4;
const CHECKSUM_BYTES: usize = 8;
const MIN_DOC_BYTES: usize = 20;
const MIN_TOKEN_BYTES: usize = 5;
const MIN_POSTING_BYTES: usize = 2;

/// Typed decoding error for binary [`SearchIndex`] buffers (never panics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchIndexError {
    /// Buffer is shorter than the fixed header and checksum trailer.
    TooShort,
    /// Leading 16 bytes did not match [`SEARCH_INDEX_MAGIC`].
    InvalidMagic([u8; 16]),
    /// Wire format version is not supported by this decoder.
    UnsupportedVersion(u16),
    /// Trailing XXH64 checksum did not match payload bytes.
    ChecksumMismatch {
        /// Checksum recorded in the trailer.
        expected: u64,
        /// Checksum computed over the payload.
        actual: u64,
    },
    /// Buffer ended before all declared records were read.
    UnexpectedEof,
    /// Embedded string field was not valid UTF-8.
    InvalidUtf8,
    /// Posting referenced a document ID outside `0..doc_count`.
    InvalidDocId {
        /// Out-of-range document index.
        doc_id: u32,
        /// Total number of documents in the index.
        doc_count: u32,
    },
    /// Reserved header field contained a non-zero value.
    NonZeroReserved(u16),
    /// Unexpected bytes remained after the decoded payload.
    TrailingBytes(usize),
}

impl From<CodecError> for SearchIndexError {
    #[inline]
    fn from(err: CodecError) -> Self {
        match err {
            CodecError::InvalidUtf8 => Self::InvalidUtf8,
            CodecError::NonZeroReserved(v) => Self::NonZeroReserved(v as u16),
            CodecError::TrailingBytes(n) => Self::TrailingBytes(n),
            CodecError::Truncated { .. }
            | CodecError::BadMagic
            | CodecError::BadVersion(_)
            | CodecError::BadEnum { .. }
            | CodecError::BadBool(_)
            | CodecError::LenOverflow { .. }
            | CodecError::DepthExceeded { .. } => Self::UnexpectedEof,
        }
    }
}

impl fmt::Display for SearchIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "search index buffer too short"),
            Self::InvalidMagic(m) => write!(f, "invalid search index magic: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported search index version: {v}"),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "search index checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
            ),
            Self::UnexpectedEof => write!(f, "unexpected end of search index buffer"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 string in search index buffer"),
            Self::InvalidDocId { doc_id, doc_count } => {
                write!(f, "posting doc_id {doc_id} out of range (doc_count={doc_count})")
            }
            Self::NonZeroReserved(v) => {
                write!(f, "search index reserved header bytes must be 0, got {v}")
            }
            Self::TrailingBytes(n) => {
                write!(f, "search index buffer has {n} unexpected trailing bytes")
            }
        }
    }
}

impl std::error::Error for SearchIndexError {}

pub(crate) fn encode_index(index: &SearchIndex) -> Result<Vec<u8>, CodecError> {
    let mut w = ByteWriter::with_capacity(
        HEADER_BYTES + index.docs.len() * 64 + index.tokens.len() * 16 + CHECKSUM_BYTES,
    );
    w.write_raw(SEARCH_INDEX_MAGIC);
    w.write_u16(SEARCH_INDEX_VERSION);
    w.write_u16(0);
    w.write_len(index.docs.len())?;
    w.write_len(index.tokens.len())?;

    for doc in &index.docs {
        w.write_str(&doc.route)?;
        w.write_str(&doc.title)?;
        w.write_str(&doc.section)?;
        w.write_str(&doc.anchor)?;
        w.write_str(&doc.excerpt)?;
    }

    for (term, postings) in &index.tokens {
        w.write_str(term)?;
        write_postings(&mut w, postings)?;
    }

    let checksum = xxh64(w.as_slice(), 0);
    w.write_u64(checksum);
    Ok(w.into_bytes())
}

pub(crate) fn decode_index(bytes: &[u8]) -> Result<SearchIndex, SearchIndexError> {
    if bytes.len() < HEADER_BYTES + CHECKSUM_BYTES {
        return Err(SearchIndexError::TooShort);
    }
    let payload_len = bytes.len() - CHECKSUM_BYTES;
    let payload = &bytes[..payload_len];
    let mut r = ByteReader::new(payload);

    let magic = r.read_array::<16>()?;
    if &magic != SEARCH_INDEX_MAGIC {
        return Err(SearchIndexError::InvalidMagic(magic));
    }
    let version = r.read_u16()?;
    if version != SEARCH_INDEX_VERSION {
        return Err(SearchIndexError::UnsupportedVersion(version));
    }
    r.expect_zero(2)?;

    let expected_ck = ByteReader::new(&bytes[payload_len..]).read_u64()?;
    let actual_ck = xxh64(payload, 0);
    if expected_ck != actual_ck {
        return Err(SearchIndexError::ChecksumMismatch {
            expected: expected_ck,
            actual: actual_ck,
        });
    }

    let doc_count = r.read_u32()? as usize;
    let token_count = r.read_u32()? as usize;

    let docs = read_counted_vec(&mut r, doc_count, MIN_DOC_BYTES, |r| {
        Ok(SearchDoc {
            route: r.read_string(DEFAULT_MAX_BYTES)?,
            title: r.read_string(DEFAULT_MAX_BYTES)?,
            section: r.read_string(DEFAULT_MAX_BYTES)?,
            anchor: r.read_string(DEFAULT_MAX_BYTES)?,
            excerpt: r.read_string(DEFAULT_MAX_BYTES)?,
        })
    })?;

    let tokens = read_counted_vec(&mut r, token_count, MIN_TOKEN_BYTES, |r| {
        let term = r.read_string(DEFAULT_MAX_BYTES)?;
        let postings = read_postings(r, doc_count as u32)?;
        Ok((term, postings))
    })?;

    r.finish()?;

    let trigrams = rebuild_trigrams(&tokens);

    Ok(SearchIndex {
        docs,
        tokens,
        trigrams,
    })
}

fn rebuild_trigrams(tokens: &[(String, Vec<Posting>)]) -> Vec<(String, Vec<Posting>)> {
    let mut map: HashMap<String, Vec<Posting>> = HashMap::with_capacity(tokens.len());
    for (term, postings) in tokens {
        for tri in extract_trigrams(term) {
            map.entry(tri).or_default().extend_from_slice(postings);
        }
    }
    let mut out: Vec<(String, Vec<Posting>)> = map
        .into_iter()
        .map(|(tri, mut postings)| {
            postings.sort_unstable_by_key(|p| p.doc_id);
            let mut write = 0usize;
            for read in 0..postings.len() {
                let p = postings[read];
                if write > 0 && postings[write - 1].doc_id == p.doc_id {
                    if p.weight_x10 > postings[write - 1].weight_x10 {
                        postings[write - 1].weight_x10 = p.weight_x10;
                    }
                } else {
                    postings[write] = p;
                    write += 1;
                }
            }
            postings.truncate(write);
            (tri, postings)
        })
        .collect();
    out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    out
}

fn read_counted_vec<T>(
    r: &mut ByteReader<'_>,
    count: usize,
    min_elem_bytes: usize,
    mut decode: impl FnMut(&mut ByteReader<'_>) -> Result<T, SearchIndexError>,
) -> Result<Vec<T>, SearchIndexError> {
    if count > r.remaining() / min_elem_bytes {
        return Err(SearchIndexError::UnexpectedEof);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(decode(r)?);
    }
    Ok(out)
}

fn write_postings(w: &mut ByteWriter, postings: &[Posting]) -> Result<(), CodecError> {
    let count = u32::try_from(postings.len()).map_err(|_| CodecError::LenOverflow {
        len: postings.len(),
        max: u32::MAX as usize,
    })?;
    w.write_var_u32(count);
    let already_sorted = postings.windows(2).all(|pair| pair[0].doc_id <= pair[1].doc_id);
    if already_sorted {
        write_sorted_postings(w, postings);
    } else {
        let mut sorted = postings.to_vec();
        sorted.sort_unstable_by_key(|p| p.doc_id);
        write_sorted_postings(w, &sorted);
    }
    Ok(())
}

fn write_sorted_postings(w: &mut ByteWriter, postings: &[Posting]) {
    let mut prev_doc_id = 0u32;
    for p in postings {
        w.write_var_u32(p.doc_id - prev_doc_id);
        w.write_var_u32(u32::from(p.weight_x10));
        prev_doc_id = p.doc_id;
    }
}

fn read_postings(r: &mut ByteReader<'_>, doc_count: u32) -> Result<Vec<Posting>, SearchIndexError> {
    let count = r.read_var_u32()? as usize;
    let mut prev_doc_id = 0u32;
    read_counted_vec(r, count, MIN_POSTING_BYTES, |r| {
        let delta = r.read_var_u32()?;
        let doc_id = prev_doc_id.checked_add(delta).ok_or(SearchIndexError::InvalidDocId {
            doc_id: u32::MAX,
            doc_count,
        })?;
        if doc_id >= doc_count {
            return Err(SearchIndexError::InvalidDocId { doc_id, doc_count });
        }
        let weight_raw = r.read_var_u32()?;
        let weight_x10 = u16::try_from(weight_raw).map_err(|_| SearchIndexError::UnexpectedEof)?;
        prev_doc_id = doc_id;
        Ok(Posting { doc_id, weight_x10 })
    })
}
