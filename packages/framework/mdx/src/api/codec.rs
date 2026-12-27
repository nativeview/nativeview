//! Little-endian binary [`ApiIndex`] encoder and bounds-checked decoder with an XXH64 trailer.

use std::fmt;
use std::sync::Arc;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, NvDecode, NvEncode};
use nativeview_hash::xxh64;

use crate::api::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberExample,
    ApiMemberKind, stored::StoredCrate,
};
use crate::page_codec::PageCodecError;

/// 16-byte ASCII magic header identifying a binary [`ApiIndex`] artifact.
pub const API_INDEX_MAGIC: &[u8; 16] = b"NV_API_INDEX\0\0\0\0";
/// Current binary [`ApiIndex`] wire format version.
pub const API_INDEX_VERSION: u16 = 4;
/// Canonical static-site filename for the full cached binary API reference index.
pub const API_INDEX_FILE_NAME: &str = "api.nv-api";
/// Canonical static-site filename for the slim API manifest (crates + item/member names & short
/// summaries across all indexed languages, omitting full docs/source paths) preloaded on `/docs/**` pages.
pub const API_MANIFEST_FILE_NAME: &str = "api-manifest.nv-api";

/// Relative static-site path for a single `(crate, language)` full API shard
/// (`api/<lang>/<crate_name>.nv-api`).
#[must_use]
pub fn api_crate_shard_path(crate_name: &str, language: ApiLanguage) -> String {
    format!("api/{}/{crate_name}.nv-api", language.as_str())
}

const HEADER_BYTES: usize = API_INDEX_MAGIC.len() + 2 + 2 + 4 + 4;
const CHECKSUM_BYTES: usize = 8;

/// Typed decoding error for binary [`ApiIndex`] buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiIndexError {
    /// Buffer is shorter than the fixed header and checksum trailer.
    TooShort,
    /// Leading 16 bytes did not match [`API_INDEX_MAGIC`].
    InvalidMagic([u8; 16]),
    /// Wire format version is not supported by this decoder.
    UnsupportedVersion(u16),
    /// Reserved header field contained a non-zero value.
    NonZeroReserved(u16),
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
    /// Item or member kind discriminant was out of range.
    InvalidKind(u8),
    /// Item referenced a crate index outside `0..crate_count`.
    InvalidCrateIdx {
        /// Out-of-range crate index.
        crate_idx: u16,
        /// Total number of crates in the index.
        crate_count: usize,
    },
    /// Unexpected bytes remained after the decoded payload.
    TrailingBytes(usize),
    /// Stored analysis of a crate was malformed.
    Stored(PageCodecError),
}

impl From<PageCodecError> for ApiIndexError {
    fn from(err: PageCodecError) -> Self {
        Self::Stored(err)
    }
}

impl From<CodecError> for ApiIndexError {
    fn from(err: CodecError) -> Self {
        match err {
            CodecError::BadEnum { raw, .. } => Self::InvalidKind(raw as u8),
            CodecError::InvalidUtf8 => Self::InvalidUtf8,
            CodecError::NonZeroReserved(v) => Self::NonZeroReserved(v as u16),
            CodecError::TrailingBytes(n) => Self::TrailingBytes(n),
            _ => Self::UnexpectedEof,
        }
    }
}

impl fmt::Display for ApiIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "api index buffer too short"),
            Self::InvalidMagic(m) => write!(f, "invalid api index magic: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported api index version: {v}"),
            Self::NonZeroReserved(r) => write!(f, "non-zero reserved field: {r}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "api index checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
                )
            }
            Self::UnexpectedEof => write!(f, "unexpected end of api index"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 in api index"),
            Self::InvalidKind(k) => write!(f, "invalid api kind tag: {k}"),
            Self::InvalidCrateIdx {
                crate_idx,
                crate_count,
            } => write!(f, "invalid crate index {crate_idx} (crate_count={crate_count})"),
            Self::TrailingBytes(n) => write!(f, "trailing bytes in api index: {n}"),
            Self::Stored(err) => write!(f, "invalid stored api analysis: {err}"),
        }
    }
}

impl std::error::Error for ApiIndexError {}

const MAX_MEMBER_EXAMPLES: usize = 1024;

pub(crate) fn encode_api_index(index: &ApiIndex) -> Result<Vec<u8>, ApiIndexError> {
    let mut w = ByteWriter::with_capacity(
        HEADER_BYTES + CHECKSUM_BYTES + index.crates.len() * 128 + index.items.len() * 256,
    );
    w.write_raw(API_INDEX_MAGIC);
    w.write_u16(API_INDEX_VERSION);
    w.write_u16(0);
    w.write_len(index.crates.len())?;
    w.write_len(index.items.len())?;

    for krate in &index.crates {
        w.write_str(&krate.name)?;
        w.write_str(&krate.lib_name)?;
        w.write_str(&krate.version)?;
        w.write_str(&krate.summary)?;
        w.write_str(&krate.docs)?;
        w.write_u8(u8::from(krate.published));
    }

    for item in &index.items {
        w.write_u16(item.crate_idx);
        item.language.encode(&mut w)?;
        item.kind.encode(&mut w)?;
        w.write_str(&item.name)?;
        w.write_str(&item.module_path)?;
        w.write_str(&item.signature)?;
        w.write_str(&item.summary)?;
        w.write_str(&item.docs)?;
        w.write_str(&item.source_file)?;
        w.write_u32(item.source_line);
        w.write_len(item.members.len())?;
        for member in &item.members {
            member.kind.encode(&mut w)?;
            w.write_str(&member.name)?;
            w.write_str(&member.signature)?;
            w.write_str(&member.summary)?;
            w.write_str(&member.docs)?;
            if member.examples.len() > MAX_MEMBER_EXAMPLES {
                return Err(nativeview_codec::CodecError::LenOverflow {
                    len: member.examples.len(),
                    max: MAX_MEMBER_EXAMPLES,
                }
                .into());
            }
            w.write_len(member.examples.len())?;
            for ex in &member.examples {
                match &ex.label {
                    Some(l) => {
                        w.write_u8(1);
                        w.write_str(l)?;
                    }
                    None => w.write_u8(0),
                }
                w.write_str(&ex.code)?;
                match &ex.language {
                    Some(lang) => {
                        w.write_u8(1);
                        w.write_str(lang)?;
                    }
                    None => w.write_u8(0),
                }
            }
        }
    }

    let stored = index
        .stored
        .iter()
        .flat_map(|(name, all)| all.iter().map(move |one| (name, one)));
    w.write_len(stored.clone().count())?;
    for (name, one) in stored {
        w.write_str(name)?;
        one.encode(&mut w, &index.stored_keys(name))?;
    }

    let checksum = xxh64(w.as_slice(), 0);
    w.write_u64(checksum);
    Ok(w.into_bytes())
}

pub(crate) fn decode_api_index(bytes: &[u8]) -> Result<ApiIndex, ApiIndexError> {
    if bytes.len() < HEADER_BYTES + CHECKSUM_BYTES {
        return Err(ApiIndexError::TooShort);
    }
    let payload_len = bytes.len() - CHECKSUM_BYTES;
    let payload = &bytes[..payload_len];
    let mut r = ByteReader::new(payload);
    let magic = r.read_array::<16>()?;
    if &magic != API_INDEX_MAGIC {
        return Err(ApiIndexError::InvalidMagic(magic));
    }
    let version = r.read_u16()?;
    if version != API_INDEX_VERSION {
        return Err(ApiIndexError::UnsupportedVersion(version));
    }
    r.expect_zero(2)?;

    let expected = ByteReader::new(&bytes[payload_len..]).read_u64()?;
    let actual = xxh64(payload, 0);
    if expected != actual {
        return Err(ApiIndexError::ChecksumMismatch { expected, actual });
    }

    let crate_count = r.read_u32()? as usize;
    let item_count = r.read_u32()? as usize;

    let mut crates = Vec::with_capacity(crate_count.min(256));
    for _ in 0..crate_count {
        let name = r.read_string(DEFAULT_MAX_BYTES)?;
        let lib_name = r.read_string(DEFAULT_MAX_BYTES)?;
        let version = r.read_string(DEFAULT_MAX_BYTES)?;
        let summary = r.read_string(DEFAULT_MAX_BYTES)?;
        let docs = r.read_string(DEFAULT_MAX_BYTES)?;
        let published = r.read_u8()? != 0;
        crates.push(ApiCrate {
            name,
            lib_name,
            version,
            summary,
            docs,
            published,
        });
    }

    let mut items = Vec::with_capacity(item_count.min(4096));
    for _ in 0..item_count {
        let crate_idx = r.read_u16()?;
        if usize::from(crate_idx) >= crates.len() {
            return Err(ApiIndexError::InvalidCrateIdx {
                crate_idx,
                crate_count: crates.len(),
            });
        }
        let language = ApiLanguage::decode(&mut r)?;
        let kind = ApiItemKind::decode(&mut r)?;
        let name = r.read_string(DEFAULT_MAX_BYTES)?;
        let module_path = r.read_string(DEFAULT_MAX_BYTES)?;
        let signature = r.read_string(DEFAULT_MAX_BYTES)?;
        let summary = r.read_string(DEFAULT_MAX_BYTES)?;
        let docs = r.read_string(DEFAULT_MAX_BYTES)?;
        let source_file = r.read_string(DEFAULT_MAX_BYTES)?;
        let source_line = r.read_u32()?;
        let member_count = r.read_u32()? as usize;
        let mut members = Vec::with_capacity(member_count.min(128));
        for _ in 0..member_count {
            let mkind = ApiMemberKind::decode(&mut r)?;
            let mname = r.read_string(DEFAULT_MAX_BYTES)?;
            let msig = r.read_string(DEFAULT_MAX_BYTES)?;
            let msum = r.read_string(DEFAULT_MAX_BYTES)?;
            let mdocs = r.read_string(DEFAULT_MAX_BYTES)?;
            let ex_count = r.read_len(MAX_MEMBER_EXAMPLES, 6)?;
            let mut examples = Vec::with_capacity(ex_count.min(32));
            for _ in 0..ex_count {
                let label = if r.read_bool()? {
                    Some(r.read_string(DEFAULT_MAX_BYTES)?)
                } else {
                    None
                };
                let code = r.read_string(DEFAULT_MAX_BYTES)?;
                let language = if r.read_bool()? {
                    Some(r.read_string(DEFAULT_MAX_BYTES)?)
                } else {
                    None
                };
                examples.push(ApiMemberExample {
                    label,
                    code,
                    language,
                });
            }
            members.push(ApiMember {
                kind: mkind,
                name: mname,
                signature: msig,
                summary: msum,
                docs: mdocs,
                examples,
            });
        }
        items.push(ApiItem {
            crate_idx,
            language,
            kind,
            name,
            module_path,
            signature,
            summary,
            docs,
            source_file,
            source_line,
            members,
        });
    }

    let mut index = ApiIndex::new(crates, items);
    for _ in 0..r.read_u32()? {
        let name = r.read_string(DEFAULT_MAX_BYTES)?;
        let stored = StoredCrate::decode(&mut r, &index.stored_keys(&name))?;
        index.stored.entry(name).or_default().push(Arc::new(stored));
    }

    r.finish()?;
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_api_index_and_detects_corruption() {
        let idx = ApiIndex::new(
            vec![ApiCrate {
                name: "nativeview-camera".into(),
                lib_name: "nativeview_camera".into(),
                version: "0.1.0-rc.1".into(),
                summary: "Camera capture".into(),
                docs: "Full crate docs".into(),
                published: false,
            }],
            vec![ApiItem {
                crate_idx: 0,
                language: ApiLanguage::Rust,
                kind: ApiItemKind::Struct,
                name: "DirectCameraClient".into(),
                module_path: String::new(),
                signature: "pub struct DirectCameraClient".into(),
                summary: "Direct-FFI camera client".into(),
                docs: "Details".into(),
                source_file: "packages/modules/camera/src/spec.rs".into(),
                source_line: 1,
                members: vec![ApiMember {
                    kind: ApiMemberKind::Method,
                    name: "take_photo".into(),
                    signature: "pub fn take_photo(&self, session_id: u32) -> Option<u64>".into(),
                    summary: "Captures a still photo.".into(),
                    docs: "Captures a still photo asynchronously.".into(),
                    examples: vec![ApiMemberExample {
                        label: Some("Basic capture".into()),
                        code: "client.take_photo(1);".into(),
                        language: Some("rust".into()),
                    }],
                }],
            }],
        );

        let mut bytes = idx.encode().expect("encode");
        let decoded = ApiIndex::decode(&bytes).expect("decode");
        assert_eq!(decoded, idx);

        // Truncated payloads fail cleanly.
        for cut in [0, 8, bytes.len() - 12, bytes.len() - 1] {
            assert!(ApiIndex::decode(&bytes[..cut]).is_err(), "cut={cut}");
        }

        // Absent optional metadata + Unicode round-trip.
        let unicode_idx = ApiIndex::new(
            vec![ApiCrate {
                name: "unicode-crate".into(),
                lib_name: "unicode_crate".into(),
                version: "0.1.0".into(),
                summary: "Übersicht".into(),
                docs: String::new(),
                published: true,
            }],
            vec![ApiItem {
                crate_idx: 0,
                language: ApiLanguage::Rust,
                kind: ApiItemKind::Function,
                name: "greet".into(),
                module_path: String::new(),
                signature: "pub fn greet()".into(),
                summary: String::new(),
                docs: String::new(),
                source_file: "src/lib.rs".into(),
                source_line: 1,
                members: vec![ApiMember {
                    kind: ApiMemberKind::Method,
                    name: "say".into(),
                    signature: "fn say()".into(),
                    summary: String::new(),
                    docs: String::new(),
                    examples: vec![ApiMemberExample {
                        label: None,
                        code: "println!(\"日本語 — 🚀\");".into(),
                        language: None,
                    }],
                }],
            }],
        );
        let ubytes = unicode_idx.encode().expect("unicode encode");
        assert_eq!(ApiIndex::decode(&ubytes).expect("unicode decode"), unicode_idx);

        // Noncanonical bool byte (2) with valid recomputed checksum must be rejected.
        let mut noncanon = ubytes.clone();
        // Flip the first `label` presence byte (0 -> 2) right before `println!` string length.
        let needle = "println!".as_bytes();
        let code_pos = noncanon
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("code needle");
        // 4-byte length prefix + 1-byte bool flag precede code bytes.
        noncanon[code_pos - 5] = 2;
        let payload_len = noncanon.len() - CHECKSUM_BYTES;
        let ck = xxh64(&noncanon[..payload_len], 0);
        noncanon[payload_len..].copy_from_slice(&ck.to_le_bytes());
        assert!(ApiIndex::decode(&noncanon).is_err());

        // Malformed huge example count with valid checksum must fail via read_len.
        let mut bad_count = ubytes;
        bad_count[code_pos - 9..code_pos - 5].copy_from_slice(&u32::MAX.to_le_bytes());
        let p2 = bad_count.len() - CHECKSUM_BYTES;
        let ck2 = xxh64(&bad_count[..p2], 0);
        bad_count[p2..].copy_from_slice(&ck2.to_le_bytes());
        assert!(ApiIndex::decode(&bad_count).is_err());

        bytes[20] ^= 0x55;
        assert!(matches!(
            ApiIndex::decode(&bytes),
            Err(ApiIndexError::ChecksumMismatch { .. })
        ));
    }
}
