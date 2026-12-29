//! Versioned, bounded, checksummed, zero-panic [`NavigationPath`] binary serialization
//! (`encode_navigation_path`, `decode_navigation_path`).

use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError};
use nativeview_hash::xxh64;

use crate::route::Routable;

use super::RouterState;

/// 8-byte ASCII magic header identifying a serialized [`NavigationPath`] payload.
pub const NAVIGATION_PATH_MAGIC: [u8; 8] = *b"NV_PATH\0";
/// Current wire format version for [`NavigationPath`] payloads.
pub const NAVIGATION_PATH_VERSION: u16 = 1;
/// Default maximum stack depth accepted when encoding or decoding a [`NavigationPath`].
pub const DEFAULT_MAX_PATH_DEPTH: usize = 64;
/// Default maximum modal overlay depth accepted when encoding or decoding a [`NavigationPath`].
pub const DEFAULT_MAX_PATH_MODALS: usize = 16;
/// Default maximum total byte size (`64 KiB`) of a serialized [`NavigationPath`].
pub const DEFAULT_MAX_PATH_BYTES: usize = 64 * 1024;
/// Default maximum byte length of one encoded URI string.
pub const DEFAULT_MAX_PATH_URI_BYTES: usize = 4096;
/// Default maximum byte length of one encoded instance ID or tab ID string.
pub const DEFAULT_MAX_PATH_ID_BYTES: usize = 256;

const FLAG_HAS_ACTIVE_TAB: u16 = 1 << 0;
const KNOWN_FLAGS_MASK: u16 = FLAG_HAS_ACTIVE_TAB;
const HEADER_MIN_BYTES: usize = 8 + 2 + 4 + 2 + 4 + 4 + 4 + 8;

/// Strict resource limits enforced during [`NavigationPath`] encoding and decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathLimits {
    /// Maximum stack entries allowed (`>= 1`).
    pub max_depth: usize,
    /// Maximum modal entries allowed.
    pub max_modals: usize,
    /// Maximum serialized payload size in bytes.
    pub max_bytes: usize,
    /// Maximum byte length of any single route URI.
    pub max_uri_bytes: usize,
    /// Maximum byte length of any instance or tab identifier.
    pub max_id_bytes: usize,
}

impl Default for PathLimits {
    #[inline]
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_PATH_DEPTH,
            max_modals: DEFAULT_MAX_PATH_MODALS,
            max_bytes: DEFAULT_MAX_PATH_BYTES,
            max_uri_bytes: DEFAULT_MAX_PATH_URI_BYTES,
            max_id_bytes: DEFAULT_MAX_PATH_ID_BYTES,
        }
    }
}

/// One serializable route entry inside a [`NavigationPath`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationPathEntry<R> {
    /// Typed route payload.
    pub route: R,
    /// Optional per-instance identity key (`get_id`).
    pub instance_id: Option<String>,
}

impl<R> NavigationPathEntry<R> {
    /// Creates a path entry for `route` without an explicit instance key.
    #[inline]
    pub const fn new(route: R) -> Self {
        Self {
            route,
            instance_id: None,
        }
    }

    /// Creates a path entry for `route` with explicit `instance_id`.
    #[inline]
    pub fn with_id(route: R, instance_id: impl Into<String>) -> Self {
        Self {
            route,
            instance_id: Some(instance_id.into()),
        }
    }
}

/// Versioned, serializable snapshot of a router stack (plus optional active tab and modals) for
/// cold-restart restoration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationPath<R> {
    /// Application-defined route schema version checked during decoding.
    pub schema_version: u32,
    /// Main history stack entries (root first, non-empty).
    pub entries: Vec<NavigationPathEntry<R>>,
    /// Zero-based active cursor index within `entries` (`< entries.len()`).
    pub cursor: usize,
    /// Open modal overlay stack entries (bottom to top).
    pub modals: Vec<NavigationPathEntry<R>>,
    /// Optional active tab identifier for multi-tab routers.
    pub active_tab_id: Option<String>,
}

impl<R: Routable> NavigationPath<R> {
    /// Creates a [`NavigationPath`] with `schema_version = 1`, `entries`, and `cursor`.
    pub fn new(entries: Vec<NavigationPathEntry<R>>, cursor: usize) -> Self {
        Self {
            schema_version: 1,
            entries,
            cursor,
            modals: Vec::new(),
            active_tab_id: None,
        }
    }

    /// Captures a [`NavigationPath`] snapshot from `router` tagged with `schema_version`.
    pub fn from_router(router: &RouterState<R>, schema_version: u32) -> Self {
        let entries = router
            .entries()
            .iter()
            .map(|e| NavigationPathEntry {
                route: e.route.clone(),
                instance_id: e.instance_id.clone(),
            })
            .collect();
        let modals = router
            .modals()
            .iter()
            .map(|e| NavigationPathEntry {
                route: e.route.clone(),
                instance_id: e.instance_id.clone(),
            })
            .collect();
        Self {
            schema_version,
            entries,
            cursor: router.cursor(),
            modals,
            active_tab_id: None,
        }
    }

    /// Sets the application schema version.
    #[inline]
    pub fn with_schema_version(mut self, version: u32) -> Self {
        self.schema_version = version;
        self
    }

    /// Attaches open modal entries.
    #[inline]
    pub fn with_modals(mut self, modals: Vec<NavigationPathEntry<R>>) -> Self {
        self.modals = modals;
        self
    }

    /// Attaches the active tab identifier.
    #[inline]
    pub fn with_active_tab_id(mut self, tab_id: impl Into<String>) -> Self {
        self.active_tab_id = Some(tab_id.into());
        self
    }
}

/// Errors returned when encoding a [`NavigationPath`] into binary bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathEncodeError {
    /// Stack entries slice was empty.
    EmptyStack,
    /// `cursor` was out of bounds (`>= entries.len()`).
    InvalidCursor {
        /// Cursor value.
        cursor: usize,
        /// Number of stack entries.
        len: usize,
    },
    /// Stack entry count exceeded `limits.max_depth`.
    DepthLimitExceeded {
        /// Actual depth.
        len: usize,
        /// Configured limit.
        max: usize,
    },
    /// Modal count exceeded `limits.max_modals`.
    ModalLimitExceeded {
        /// Actual modal count.
        len: usize,
        /// Configured limit.
        max: usize,
    },
    /// One URI exceeded `limits.max_uri_bytes` or `u16::MAX`.
    UriTooLong(usize),
    /// One identifier exceeded `limits.max_id_bytes` or `u16::MAX`.
    IdTooLong(usize),
    /// Encoded payload exceeded `limits.max_bytes`.
    PayloadTooLarge {
        /// Encoded size.
        len: usize,
        /// Configured cap.
        max: usize,
    },
}

impl fmt::Display for PathEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyStack => write!(f, "navigation path cannot be empty"),
            Self::InvalidCursor { cursor, len } => {
                write!(f, "navigation path cursor {cursor} out of bounds for len {len}")
            }
            Self::DepthLimitExceeded { len, max } => {
                write!(f, "navigation path depth {len} exceeds max {max}")
            }
            Self::ModalLimitExceeded { len, max } => {
                write!(f, "navigation path modal count {len} exceeds max {max}")
            }
            Self::UriTooLong(len) => write!(f, "navigation path URI byte length {len} exceeds limit"),
            Self::IdTooLong(len) => write!(f, "navigation path identifier byte length {len} exceeds limit"),
            Self::PayloadTooLarge { len, max } => {
                write!(f, "navigation path size {len} bytes exceeds max {max} bytes")
            }
        }
    }
}

impl std::error::Error for PathEncodeError {}

/// Errors returned when decoding an untrusted [`NavigationPath`] binary payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathDecodeError {
    /// Payload exceeded `limits.max_bytes`.
    PayloadTooLarge {
        /// Input length.
        len: usize,
        /// Configured cap.
        max: usize,
    },
    /// Payload ended before expected framing completed.
    Truncated,
    /// Leading 8 bytes did not match [`NAVIGATION_PATH_MAGIC`].
    InvalidMagic([u8; 8]),
    /// Wire format version is unsupported.
    UnsupportedWireVersion(u16),
    /// Application schema version did not match `expected_schema_version`.
    SchemaVersionMismatch {
        /// Expected version.
        expected: u32,
        /// Found version.
        found: u32,
    },
    /// Unknown flag bits were set.
    InvalidFlags(u16),
    /// Trailing `xxh64` integrity checksum did not match payload contents.
    ChecksumMismatch,
    /// Stack entry count was zero or exceeded `limits.max_depth`.
    InvalidDepth {
        /// Decoded count.
        count: usize,
        /// Configured limit.
        max: usize,
    },
    /// Cursor index was out of range for the decoded stack.
    InvalidCursor {
        /// Decoded cursor.
        cursor: usize,
        /// Decoded stack length.
        len: usize,
    },
    /// Modal count exceeded `limits.max_modals`.
    InvalidModalCount {
        /// Decoded count.
        count: usize,
        /// Configured limit.
        max: usize,
    },
    /// Invalid UTF-8 in a decoded string field.
    InvalidUtf8(&'static str),
    /// Decoded string field length exceeded its configured byte limit.
    LimitExceeded {
        /// Name of the bounded field (`"uri"`, `"instance_id"`, or `"active_tab_id"`).
        field: &'static str,
        /// Observed byte length.
        len: usize,
        /// Configured upper bound.
        max: usize,
    },
    /// Invalid boolean/presence discriminant byte.
    InvalidTag(u8),
    /// Decoded URI failed `R::parse_uri`.
    UnparseableRoute(String),
    /// Unexpected trailing bytes followed the checksum.
    TrailingBytes(usize),
}

impl fmt::Display for PathDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLarge { len, max } => {
                write!(f, "navigation path payload {len} bytes exceeds max {max}")
            }
            Self::Truncated => write!(f, "truncated navigation path payload"),
            Self::InvalidMagic(m) => write!(f, "invalid navigation path magic {m:?}"),
            Self::UnsupportedWireVersion(v) => write!(f, "unsupported navigation path wire version {v}"),
            Self::SchemaVersionMismatch { expected, found } => {
                write!(f, "navigation path schema version mismatch: expected {expected}, found {found}")
            }
            Self::InvalidFlags(fl) => write!(f, "invalid navigation path flags 0x{fl:04x}"),
            Self::ChecksumMismatch => write!(f, "navigation path checksum mismatch"),
            Self::InvalidDepth { count, max } => {
                write!(f, "invalid navigation path depth {count} (max {max})")
            }
            Self::InvalidCursor { cursor, len } => {
                write!(f, "navigation path cursor {cursor} out of bounds for len {len}")
            }
            Self::InvalidModalCount { count, max } => {
                write!(f, "invalid navigation path modal count {count} (max {max})")
            }
            Self::InvalidUtf8(field) => write!(f, "invalid UTF-8 in navigation path field {field}"),
            Self::LimitExceeded { field, len, max } => {
                write!(f, "navigation path field {field} length {len} exceeds max {max}")
            }
            Self::InvalidTag(tag) => write!(f, "invalid navigation path tag byte 0x{tag:02x}"),
            Self::UnparseableRoute(uri) => write!(f, "unparseable navigation path route URI {uri:?}"),
            Self::TrailingBytes(n) => write!(f, "navigation path has {n} trailing byte(s)"),
        }
    }
}

impl std::error::Error for PathDecodeError {}

/// Encodes `path` with [`PathLimits::default()`].
pub fn encode_navigation_path<R: Routable>(
    path: &NavigationPath<R>,
) -> Result<Vec<u8>, PathEncodeError> {
    encode_navigation_path_with_limits(path, PathLimits::default())
}

/// Encodes `path` into a compact, versioned, checksummed binary buffer enforcing `limits`.
pub fn encode_navigation_path_with_limits<R: Routable>(
    path: &NavigationPath<R>,
    limits: PathLimits,
) -> Result<Vec<u8>, PathEncodeError> {
    if path.entries.is_empty() {
        return Err(PathEncodeError::EmptyStack);
    }
    let max_depth = limits.max_depth.max(1);
    if path.entries.len() > max_depth {
        return Err(PathEncodeError::DepthLimitExceeded {
            len: path.entries.len(),
            max: max_depth,
        });
    }
    if path.cursor >= path.entries.len() {
        return Err(PathEncodeError::InvalidCursor {
            cursor: path.cursor,
            len: path.entries.len(),
        });
    }
    if path.modals.len() > limits.max_modals {
        return Err(PathEncodeError::ModalLimitExceeded {
            len: path.modals.len(),
            max: limits.max_modals,
        });
    }

    let max_uri = limits.max_uri_bytes.min(usize::from(u16::MAX));
    let max_id = limits.max_id_bytes.min(usize::from(u16::MAX));
    let mut flags = 0u16;
    if let Some(tab_id) = &path.active_tab_id {
        if tab_id.len() > max_id {
            return Err(PathEncodeError::IdTooLong(tab_id.len()));
        }
        flags |= FLAG_HAS_ACTIVE_TAB;
    }

    let mut buf = Vec::with_capacity(HEADER_MIN_BYTES + path.entries.len() * 32);
    ByteWriter::with_buf(&mut buf, |w| {
        w.write_raw(&NAVIGATION_PATH_MAGIC);
        w.write_u16(NAVIGATION_PATH_VERSION);
        w.write_u32(path.schema_version);
        w.write_u16(flags);
        w.write_u32(path.entries.len() as u32);
        w.write_u32(path.cursor as u32);
        w.write_u32(path.modals.len() as u32);
        if let Some(tab_id) = &path.active_tab_id {
            w.write_str_u16(tab_id)
                .map_err(|_| PathEncodeError::IdTooLong(tab_id.len()))?;
        }
        write_entries(w, &path.entries, max_uri, max_id)?;
        write_entries(w, &path.modals, max_uri, max_id)?;
        Ok(())
    })?;

    let checksum = xxh64(&buf, 0);
    buf.extend_from_slice(&checksum.to_le_bytes());

    if buf.len() > limits.max_bytes {
        return Err(PathEncodeError::PayloadTooLarge {
            len: buf.len(),
            max: limits.max_bytes,
        });
    }
    Ok(buf)
}

fn write_entries<R: Routable>(
    w: &mut ByteWriter,
    entries: &[NavigationPathEntry<R>],
    max_uri: usize,
    max_id: usize,
) -> Result<(), PathEncodeError> {
    for entry in entries {
        let uri = entry.route.to_path();
        if uri.len() > max_uri {
            return Err(PathEncodeError::UriTooLong(uri.len()));
        }
        w.write_str_u16(&uri)
            .map_err(|_| PathEncodeError::UriTooLong(uri.len()))?;
        match &entry.instance_id {
            Some(id) => {
                if id.len() > max_id {
                    return Err(PathEncodeError::IdTooLong(id.len()));
                }
                w.write_u8(1);
                w.write_str_u16(id)
                    .map_err(|_| PathEncodeError::IdTooLong(id.len()))?;
            }
            None => w.write_u8(0),
        }
    }
    Ok(())
}

/// Decodes a [`NavigationPath`] verifying `expected_schema_version` with [`PathLimits::default()`].
pub fn decode_navigation_path<R: Routable>(
    bytes: &[u8],
    expected_schema_version: u32,
) -> Result<NavigationPath<R>, PathDecodeError> {
    decode_navigation_path_with_limits(bytes, expected_schema_version, PathLimits::default())
}

/// Decodes an untrusted [`NavigationPath`] buffer with strict version, checksum, UTF-8, route, and
/// resource-limit validation. Never panics on arbitrary input bytes.
pub fn decode_navigation_path_with_limits<R: Routable>(
    bytes: &[u8],
    expected_schema_version: u32,
    limits: PathLimits,
) -> Result<NavigationPath<R>, PathDecodeError> {
    if bytes.len() > limits.max_bytes {
        return Err(PathDecodeError::PayloadTooLarge {
            len: bytes.len(),
            max: limits.max_bytes,
        });
    }
    if bytes.len() < HEADER_MIN_BYTES {
        return Err(PathDecodeError::Truncated);
    }

    let body_len = bytes.len() - 8;
    let body = &bytes[..body_len];
    let expected_sum = xxh64(body, 0);
    let stored_sum = u64::from_le_bytes([
        bytes[body_len],
        bytes[body_len + 1],
        bytes[body_len + 2],
        bytes[body_len + 3],
        bytes[body_len + 4],
        bytes[body_len + 5],
        bytes[body_len + 6],
        bytes[body_len + 7],
    ]);
    if stored_sum != expected_sum {
        return Err(PathDecodeError::ChecksumMismatch);
    }

    let mut r = ByteReader::new(body);
    let magic = r.read_array::<8>().map_err(|_| PathDecodeError::Truncated)?;
    if magic != NAVIGATION_PATH_MAGIC {
        return Err(PathDecodeError::InvalidMagic(magic));
    }
    let wire_version = r.read_u16().map_err(|_| PathDecodeError::Truncated)?;
    if wire_version != NAVIGATION_PATH_VERSION {
        return Err(PathDecodeError::UnsupportedWireVersion(wire_version));
    }
    let schema_version = r.read_u32().map_err(|_| PathDecodeError::Truncated)?;
    if schema_version != expected_schema_version {
        return Err(PathDecodeError::SchemaVersionMismatch {
            expected: expected_schema_version,
            found: schema_version,
        });
    }
    let flags = r.read_u16().map_err(|_| PathDecodeError::Truncated)?;
    if (flags & !KNOWN_FLAGS_MASK) != 0 {
        return Err(PathDecodeError::InvalidFlags(flags));
    }

    let max_depth = limits.max_depth.max(1);
    let entry_count = r.read_u32().map_err(|_| PathDecodeError::Truncated)? as usize;
    if entry_count == 0 || entry_count > max_depth {
        return Err(PathDecodeError::InvalidDepth {
            count: entry_count,
            max: max_depth,
        });
    }
    let cursor = r.read_u32().map_err(|_| PathDecodeError::Truncated)? as usize;
    if cursor >= entry_count {
        return Err(PathDecodeError::InvalidCursor {
            cursor,
            len: entry_count,
        });
    }
    let modal_count = r.read_u32().map_err(|_| PathDecodeError::Truncated)? as usize;
    if modal_count > limits.max_modals {
        return Err(PathDecodeError::InvalidModalCount {
            count: modal_count,
            max: limits.max_modals,
        });
    }

    let max_uri = limits.max_uri_bytes.min(usize::from(u16::MAX));
    let max_id = limits.max_id_bytes.min(usize::from(u16::MAX));

    let active_tab_id = if (flags & FLAG_HAS_ACTIVE_TAB) != 0 {
        let s = r.read_str_u16(max_id).map_err(|err| map_str_err(err, "active_tab_id"))?;
        Some(s.to_owned())
    } else {
        None
    };

    let entries = read_entries::<R>(&mut r, entry_count, max_uri, max_id)?;
    let modals = read_entries::<R>(&mut r, modal_count, max_uri, max_id)?;

    r.finish().map_err(|err| match err {
        CodecError::TrailingBytes(n) => PathDecodeError::TrailingBytes(n),
        _ => PathDecodeError::Truncated,
    })?;

    Ok(NavigationPath {
        schema_version,
        entries,
        cursor,
        modals,
        active_tab_id,
    })
}

fn map_str_err(err: CodecError, field: &'static str) -> PathDecodeError {
    match err {
        CodecError::InvalidUtf8 => PathDecodeError::InvalidUtf8(field),
        CodecError::LenOverflow { len, max } => PathDecodeError::LimitExceeded { field, len, max },
        _ => PathDecodeError::Truncated,
    }
}

fn read_entries<R: Routable>(
    r: &mut ByteReader<'_>,
    count: usize,
    max_uri: usize,
    max_id: usize,
) -> Result<Vec<NavigationPathEntry<R>>, PathDecodeError> {
    let mut out = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let uri = r.read_str_u16(max_uri).map_err(|err| map_str_err(err, "uri"))?;
        let route = R::parse_uri(uri).ok_or_else(|| PathDecodeError::UnparseableRoute(uri.to_owned()))?;
        let has_id = r.read_u8().map_err(|_| PathDecodeError::Truncated)?;
        let instance_id = match has_id {
            0 => None,
            1 => {
                let id = r
                    .read_str_u16(max_id)
                    .map_err(|err| map_str_err(err, "instance_id"))?;
                Some(id.to_owned())
            }
            other => return Err(PathDecodeError::InvalidTag(other)),
        };
        out.push(NavigationPathEntry { route, instance_id });
    }
    Ok(out)
}
