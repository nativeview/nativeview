//! Frame-0 `NV02` keyframe persistence (`Frame0File` / `frame0.nv02`).

use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::io;
use std::path::Path;

use nativeview_abi::xxh64;
use nativeview_codec::ByteReader;
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{NodeId, NodeStore};

use crate::store_backend::Frame0SubmitError;
use crate::{BackendApplyStats, StoreBackend, StoreWireReplica};

use super::{PersistenceError, remove_corrupt_frame0, write_file_atomic};
#[cfg(not(target_arch = "wasm32"))]
use super::{ReadBoundedError, read_file_bounded};

/// Default filename for persisted Frame-0 `NV02` keyframes.
pub const DEFAULT_FRAME0_FILE_NAME: &str = "frame0.nv02";
/// Byte size of the fixed little-endian [`Frame0Footer`].
pub const FRAME0_FOOTER_SIZE: usize = 40;
/// Maximum accepted `frame0.nv02` size (64 MiB) to bound memory against hostile/corrupt files.
pub const MAX_FRAME0_FILE_BYTES: usize = 64 * 1024 * 1024;

const FRAME0_XXH64_SEED: u64 = 0x4E56_4546_524D_3032;
#[cfg(not(target_arch = "wasm32"))]
const NV02_MAGIC_BYTES: [u8; 4] = *b"NV02";

/// Application build identifier stamped into `frame0.nv02` footers for cache invalidation.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct AppBuildId(pub u64);

impl PartialEq<u64> for AppBuildId {
    #[inline]
    fn eq(&self, other: &u64) -> bool {
        self.0 == *other
    }
}

impl fmt::Display for AppBuildId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Expected cache-validation metadata for a `frame0.nv02` snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Frame0Meta {
    /// Combined schema hash of all registered `NodeStore` tables.
    pub table_schema_hash: u64,
    /// Build identifier of the application binary.
    pub app_build_id: AppBuildId,
    /// Hash of environment properties affecting initial render (theme, viewport, locale).
    pub env_hash: u64,
}

impl Frame0Meta {
    /// Metadata of a frame that holds the core tables. Hosts get both ids from
    /// [`Frame0Environment::meta`](super::Frame0Environment::meta).
    pub fn core(app_build_id: AppBuildId, env_hash: u64) -> Self {
        Self {
            table_schema_hash: nativeview_tables::tables::core_tables_schema_hash(),
            app_build_id,
            env_hash,
        }
    }
}

/// Fixed 40-byte little-endian footer appended to every `frame0.nv02` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame0Footer {
    /// Number of live nodes encoded in the preceding `NV02` keyframe.
    pub node_count: u32,
    /// Reserved feature/format flags (currently `0`).
    pub flags: u32,
    /// Schema hash of registered `NodeStore` tables when the snapshot was captured.
    pub table_schema_hash: u64,
    /// Application build identifier for cache invalidation.
    pub app_build_id: AppBuildId,
    /// Environment hash for cache invalidation.
    pub env_hash: u64,
    /// `XXH64` checksum covering the `NV02` payload and the first 32 bytes of this footer.
    pub payload_xxh64: u64,
}

impl Frame0Footer {
    /// Serializes this footer into its fixed 40-byte little-endian representation.
    pub fn to_bytes(self) -> [u8; FRAME0_FOOTER_SIZE] {
        let mut out = [0u8; FRAME0_FOOTER_SIZE];
        out[0..4].copy_from_slice(&self.node_count.to_le_bytes());
        out[4..8].copy_from_slice(&self.flags.to_le_bytes());
        out[8..16].copy_from_slice(&self.table_schema_hash.to_le_bytes());
        out[16..24].copy_from_slice(&self.app_build_id.0.to_le_bytes());
        out[24..32].copy_from_slice(&self.env_hash.to_le_bytes());
        out[32..40].copy_from_slice(&self.payload_xxh64.to_le_bytes());
        out
    }

    /// Parses a 40-byte little-endian footer buffer.
    pub fn from_bytes(b: &[u8; FRAME0_FOOTER_SIZE]) -> Self {
        let mut r = ByteReader::new(b);
        Self {
            node_count: r.read_u32().unwrap_or(0),
            flags: r.read_u32().unwrap_or(0),
            table_schema_hash: r.read_u64().unwrap_or(0),
            app_build_id: AppBuildId(r.read_u64().unwrap_or(0)),
            env_hash: r.read_u64().unwrap_or(0),
            payload_xxh64: r.read_u64().unwrap_or(0),
        }
    }
}

/// Reason a persisted `frame0.nv02` snapshot could not be booted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame0Miss {
    /// Snapshot file does not exist on disk.
    NotFound,
    /// Filesystem I/O error while reading the snapshot.
    Io(String),
    /// Footer contained unsupported non-zero format flags.
    FlagsMismatch(u32),
    /// Snapshot failed checksum, header, or size validation.
    Corrupt(&'static str),
    /// Target [`StoreBackend`] rejected the decoded keyframe commit.
    Backend(String),
    /// Stored table schema hash differed from the running schema.
    SchemaMismatch {
        /// Expected schema hash.
        expected: u64,
        /// Schema hash stored in the footer.
        actual: u64,
    },
    /// Stored application build ID differed from the running build.
    BuildIdMismatch {
        /// Expected build ID.
        expected: u64,
        /// Build ID stored in the footer.
        actual: u64,
    },
    /// Stored environment hash differed from the current environment.
    EnvHashMismatch {
        /// Expected environment hash.
        expected: u64,
        /// Environment hash stored in the footer.
        actual: u64,
    },
}

impl fmt::Display for Frame0Miss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "frame0.nv02 not found"),
            Self::Io(e) => write!(f, "frame0.nv02 I/O error: {e}"),
            Self::FlagsMismatch(fl) => write!(f, "frame0.nv02 unsupported flags: {fl:#x}"),
            Self::Corrupt(m) => write!(f, "frame0.nv02 corrupt: {m}"),
            Self::Backend(e) => write!(f, "frame0.nv02 backend commit error: {e}"),
            Self::SchemaMismatch { expected, actual } => {
                write!(
                    f,
                    "frame0.nv02 schema mismatch: {expected:#x} != {actual:#x}"
                )
            }
            Self::BuildIdMismatch { expected, actual } => {
                write!(
                    f,
                    "frame0.nv02 build_id mismatch: {expected:#x} != {actual:#x}"
                )
            }
            Self::EnvHashMismatch { expected, actual } => {
                write!(
                    f,
                    "frame0.nv02 env_hash mismatch: {expected:#x} != {actual:#x}"
                )
            }
        }
    }
}

impl std::error::Error for Frame0Miss {}

/// Frame-0 `NV02` keyframe file (`frame0.nv02`) + 40-byte little-endian footer.
pub struct Frame0File;

impl Frame0File {
    /// Encodes a full `NodeStore` snapshot and its validated [`Frame0Footer`] into an envelope buffer.
    pub fn encode(store: &NodeStore, meta: Frame0Meta) -> Result<Vec<u8>, PersistenceError> {
        let live_nodes = store.stats().live_nodes;
        let node_count =
            u32::try_from(live_nodes).map_err(|_| PersistenceError::PayloadTooLarge(live_nodes))?;
        let mut out = Vec::with_capacity(live_nodes.saturating_mul(64) + FRAME0_FOOTER_SIZE + 64);
        WireEncoder::default().encode_full(store, &mut out);
        if out.len().saturating_add(FRAME0_FOOTER_SIZE) > MAX_FRAME0_FILE_BYTES {
            return Err(PersistenceError::PayloadTooLarge(out.len()));
        }
        append_footer(&mut out, node_count, meta);
        Ok(out)
    }

    /// Wraps an already-encoded `NV02` keyframe (`frame == 1`) with a [`Frame0Footer`].
    pub fn encode_nv02(
        nv02_payload: &[u8],
        node_count: u32,
        meta: Frame0Meta,
    ) -> Result<Vec<u8>, PersistenceError> {
        let (frame, _ops) = WireDecoder::validate_header(nv02_payload)?;
        if frame != 1 {
            return Err(PersistenceError::Corrupt(
                "NV02 frame0 must be keyframe (frame == 1)",
            ));
        }
        let max_nodes = (nv02_payload.len() / 4).min(NodeId::MAX_INDEX as usize);
        if (node_count as usize) > max_nodes {
            return Err(PersistenceError::Corrupt(
                "node_count exceeds NV02 payload capacity",
            ));
        }
        if nv02_payload.len().saturating_add(FRAME0_FOOTER_SIZE) > MAX_FRAME0_FILE_BYTES {
            return Err(PersistenceError::PayloadTooLarge(nv02_payload.len()));
        }
        let mut out = Vec::with_capacity(nv02_payload.len() + FRAME0_FOOTER_SIZE);
        out.extend_from_slice(nv02_payload);
        append_footer(&mut out, node_count, meta);
        Ok(out)
    }

    /// Encodes `store` and atomically writes the resulting `frame0.nv02` envelope to `path`.
    pub fn save(
        path: impl AsRef<Path>,
        store: &NodeStore,
        meta: Frame0Meta,
    ) -> Result<Frame0Footer, PersistenceError> {
        let bytes = Self::encode(store, meta)?;
        Self::save_bytes(path, &bytes)?;
        let arr: [u8; FRAME0_FOOTER_SIZE] = bytes[bytes.len() - FRAME0_FOOTER_SIZE..]
            .try_into()
            .map_err(|_| PersistenceError::Corrupt("footer slice"))?;
        Ok(Frame0Footer::from_bytes(&arr))
    }

    /// Atomically writes pre-encoded `frame0.nv02` envelope bytes to `path`, creating the cache
    /// directory when it does not exist yet.
    pub fn save_bytes(
        path: impl AsRef<Path>,
        envelope_bytes: &[u8],
    ) -> Result<(), PersistenceError> {
        let path = path.as_ref();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        write_file_atomic(path, envelope_bytes, true)
    }

    /// Validates an in-memory `frame0.nv02` envelope against `expected`, returning the footer and
    /// borrowed `NV02` payload slice without copying.
    pub fn validate_bytes(
        bytes: &[u8],
        expected: Frame0Meta,
    ) -> Result<(Frame0Footer, &[u8]), Frame0Miss> {
        if bytes.len() > MAX_FRAME0_FILE_BYTES {
            return Err(Frame0Miss::Corrupt("frame0.nv02 exceeds max size"));
        }
        if bytes.len() < FRAME0_FOOTER_SIZE {
            return Err(Frame0Miss::Corrupt("truncated below 40-byte footer"));
        }
        let split = bytes.len() - FRAME0_FOOTER_SIZE;
        let payload = &bytes[..split];
        let arr: [u8; FRAME0_FOOTER_SIZE] = bytes[split..]
            .try_into()
            .map_err(|_| Frame0Miss::Corrupt("invalid footer slice"))?;
        let footer = Frame0Footer::from_bytes(&arr);
        if xxh64(&bytes[..bytes.len() - 8], FRAME0_XXH64_SEED) != footer.payload_xxh64 {
            return Err(Frame0Miss::Corrupt("XXH64 checksum mismatch"));
        }
        let Ok((frame, _ops)) = WireDecoder::validate_header(payload) else {
            return Err(Frame0Miss::Corrupt("invalid NV02 keyframe header"));
        };
        if frame != 1 {
            return Err(Frame0Miss::Corrupt(
                "NV02 frame0 must be keyframe (frame == 1)",
            ));
        }
        let max_nodes = (payload.len() / 4).min(NodeId::MAX_INDEX as usize);
        if (footer.node_count as usize) > max_nodes {
            return Err(Frame0Miss::Corrupt(
                "footer node_count exceeds NV02 payload capacity",
            ));
        }
        if footer.flags != 0 {
            return Err(Frame0Miss::FlagsMismatch(footer.flags));
        }
        if footer.table_schema_hash != expected.table_schema_hash {
            return Err(Frame0Miss::SchemaMismatch {
                expected: expected.table_schema_hash,
                actual: footer.table_schema_hash,
            });
        }
        if footer.app_build_id != expected.app_build_id {
            return Err(Frame0Miss::BuildIdMismatch {
                expected: expected.app_build_id.0,
                actual: footer.app_build_id.0,
            });
        }
        if footer.env_hash != expected.env_hash {
            return Err(Frame0Miss::EnvHashMismatch {
                expected: expected.env_hash,
                actual: footer.env_hash,
            });
        }
        Ok((footer, payload))
    }

    /// Validates an in-memory `frame0.nv02` envelope buffer against the expected schema hash,
    /// app build ID, and environment hash, returning the parsed footer and borrowed `NV02`
    /// keyframe payload slice without copying.
    pub fn read_and_validate_bytes(
        bytes: &[u8],
        expected_schema_hash: u64,
        expected_app_build_id: u64,
        expected_env_hash: u64,
    ) -> Result<(Frame0Footer, &[u8]), Frame0Miss> {
        Self::validate_bytes(
            bytes,
            Frame0Meta {
                table_schema_hash: expected_schema_hash,
                app_build_id: AppBuildId(expected_app_build_id),
                env_hash: expected_env_hash,
            },
        )
    }

    /// Reads and validates a `frame0.nv02` file from `path`, returning its footer and `NV02` bytes.
    pub fn read_and_validate(
        path: impl AsRef<Path>,
        expected: Frame0Meta,
    ) -> Result<(Frame0Footer, Vec<u8>), Frame0Miss> {
        let mut buf = Vec::new();
        let footer = Self::read_into_buf(path.as_ref(), expected, &mut buf)?;
        buf.truncate(buf.len() - FRAME0_FOOTER_SIZE);
        Ok((footer, buf))
    }

    /// Validates an in-memory `frame0.nv02` envelope and boots it directly into `replica`.
    pub fn boot_bytes_into_replica<B: StoreBackend>(
        bytes: &[u8],
        expected: Frame0Meta,
        replica: &mut StoreWireReplica<B>,
    ) -> Result<(Frame0Footer, BackendApplyStats), Frame0Miss> {
        let (footer, payload) = Self::validate_bytes(bytes, expected)?;
        Self::boot_validated_into_replica(footer, payload, replica, None)
    }

    /// Reads, validates, and boots a `frame0.nv02` file from `path` into `replica`.
    pub fn boot_into_replica<B: StoreBackend>(
        path: impl AsRef<Path>,
        expected: Frame0Meta,
        replica: &mut StoreWireReplica<B>,
    ) -> Result<(Frame0Footer, BackendApplyStats), Frame0Miss> {
        Self::boot_into_replica_with_buf(path, expected, &mut Vec::new(), replica)
    }

    /// Reads, validates, and boots a `frame0.nv02` file into `replica`, reusing `scratch`.
    pub fn boot_into_replica_with_buf<B: StoreBackend>(
        path: impl AsRef<Path>,
        expected: Frame0Meta,
        scratch: &mut Vec<u8>,
        replica: &mut StoreWireReplica<B>,
    ) -> Result<(Frame0Footer, BackendApplyStats), Frame0Miss> {
        let path = path.as_ref();
        let footer = Self::read_into_buf(path, expected, scratch)?;
        let payload = &scratch[..scratch.len() - FRAME0_FOOTER_SIZE];
        Self::boot_validated_into_replica(footer, payload, replica, Some(path))
    }

    fn boot_validated_into_replica<B: StoreBackend>(
        footer: Frame0Footer,
        payload: &[u8],
        replica: &mut StoreWireReplica<B>,
        disk_path: Option<&Path>,
    ) -> Result<(Frame0Footer, BackendApplyStats), Frame0Miss> {
        let res = replica.submit_frame0_nv02(payload, footer.node_count as usize);
        map_frame0_submit_result(res, footer, disk_path)
    }

    /// Returns `true` iff `path` exists, is readable, and begins with the 4-byte `NV02` magic
    /// header (prevents corrupt-file cleanup from deleting unrelated files).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn file_has_nv02_magic(path: &Path) -> bool {
        use std::io::Read as _;
        let Ok(mut f) = std::fs::File::open(path) else {
            return false;
        };
        let mut magic = [0u8; 4];
        f.read_exact(&mut magic).is_ok() && magic == NV02_MAGIC_BYTES
    }

    fn read_into_buf(
        path: &Path,
        expected: Frame0Meta,
        buf: &mut Vec<u8>,
    ) -> Result<Frame0Footer, Frame0Miss> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (path, expected, buf);
            Err(Frame0Miss::NotFound)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut file = match std::fs::File::open(path) {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Frame0Miss::NotFound),
                Err(e) => return Err(Frame0Miss::Io(e.to_string())),
            };
            match read_file_bounded(&mut file, MAX_FRAME0_FILE_BYTES, buf) {
                Ok(()) => {}
                Err(ReadBoundedError::Io(e)) => return Err(Frame0Miss::Io(e.to_string())),
                Err(ReadBoundedError::TooLarge) => {
                    drop(file);
                    if Self::file_has_nv02_magic(path) {
                        let _ = std::fs::remove_file(path);
                    }
                    return Err(Frame0Miss::Corrupt("frame0.nv02 exceeds max size"));
                }
            }
            drop(file);
            Self::validate_bytes(buf, expected)
                .map(|(f, _)| f)
                .map_err(|miss| {
                    if matches!(miss, Frame0Miss::Corrupt(_)) && buf.starts_with(&NV02_MAGIC_BYTES) {
                        let _ = std::fs::remove_file(path);
                    }
                    miss
                })
        }
    }
}

fn map_frame0_submit_result(
    res: Result<BackendApplyStats, Frame0SubmitError>,
    footer: Frame0Footer,
    disk_path: Option<&Path>,
) -> Result<(Frame0Footer, BackendApplyStats), Frame0Miss> {
    match res {
        Ok(stats) => Ok((footer, stats)),
        Err(Frame0SubmitError::NodeCountMismatch) => {
            remove_corrupt_frame0(disk_path);
            Err(Frame0Miss::Corrupt("footer node_count mismatch"))
        }
        Err(Frame0SubmitError::Wire) => {
            remove_corrupt_frame0(disk_path);
            Err(Frame0Miss::Corrupt("NV02 decode failed"))
        }
        Err(Frame0SubmitError::Alloc) => {
            Err(Frame0Miss::Backend("NV02 allocation failed".to_string()))
        }
        Err(Frame0SubmitError::Backend(err)) => Err(Frame0Miss::Backend(err.to_string())),
    }
}

fn append_footer(out: &mut Vec<u8>, node_count: u32, meta: Frame0Meta) {
    let f = Frame0Footer {
        node_count,
        flags: 0,
        table_schema_hash: meta.table_schema_hash,
        app_build_id: meta.app_build_id,
        env_hash: meta.env_hash,
        payload_xxh64: 0,
    };
    let start = out.len();
    out.extend_from_slice(&f.to_bytes());
    let hash = xxh64(&out[..start + 32], FRAME0_XXH64_SEED);
    out[start + 32..start + 40].copy_from_slice(&hash.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame0_submit_alloc_error_maps_to_backend_miss_and_preserves_disk_file() {
        let path = std::env::temp_dir().join(format!(
            "nv_frame0_alloc_preserve_{}.nv02",
            std::process::id()
        ));
        std::fs::write(&path, b"valid-cache-sentinel").expect("write sentinel");
        let footer = Frame0Footer {
            node_count: 1,
            flags: 0,
            table_schema_hash: 0,
            app_build_id: AppBuildId(0),
            env_hash: 0,
            payload_xxh64: 0,
        };
        assert!(matches!(
            map_frame0_submit_result(Err(Frame0SubmitError::Alloc), footer, Some(&path)),
            Err(Frame0Miss::Backend(ref msg)) if msg.contains("allocation")
        ));
        assert!(
            path.exists(),
            "transient Frame0SubmitError::Alloc must preserve disk cache"
        );
        assert!(matches!(
            map_frame0_submit_result(Err(Frame0SubmitError::Wire), footer, Some(&path)),
            Err(Frame0Miss::Corrupt(_))
        ));
        assert!(
            !path.exists(),
            "deterministic Frame0SubmitError::Wire / Budget must remove corrupt disk cache"
        );
    }

    #[test]
    fn frame0_rejects_table_schema_hash_when_only_resource_kind_changes() {
        use nativeview_store::{FlatResource, NvTable, Res, ValidatedWords};

        struct KindAlpha;
        impl FlatResource for KindAlpha {
            const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.frame0.kind_alpha");
            type View<'a> = &'a [u32];
            fn write_words(&self, out: &mut Vec<u32>) -> bool {
                out.push(1);
                true
            }
            fn validate(w: &[u32]) -> bool {
                w.len() == 1
            }
            fn view(w: ValidatedWords<'_, Self>) -> &[u32] {
                w.as_slice()
            }
        }

        struct KindBeta;
        impl FlatResource for KindBeta {
            const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.frame0.kind_beta");
            type View<'a> = &'a [u32];
            fn write_words(&self, out: &mut Vec<u32>) -> bool {
                out.push(2);
                true
            }
            fn validate(w: &[u32]) -> bool {
                w.len() == 1
            }
            fn view(w: ValidatedWords<'_, Self>) -> &[u32] {
                w.as_slice()
            }
        }

        #[expect(dead_code, reason = "test NvTable schema exercised via SchemaAlpha::DESC")]
        #[derive(nativeview_store::NvTable)]
        #[nv_table(name = "test.frame0.res_kind_schema", storage = "sparse")]
        struct SchemaAlpha {
            #[effect(paint)]
            payload: Res<KindAlpha>,
        }

        #[expect(dead_code, reason = "test NvTable schema exercised via SchemaBeta::DESC")]
        #[derive(nativeview_store::NvTable)]
        #[nv_table(name = "test.frame0.res_kind_schema", storage = "sparse")]
        struct SchemaBeta {
            #[effect(paint)]
            payload: Res<KindBeta>,
        }

        let store = NodeStore::new();
        let meta_alpha = Frame0Meta {
            table_schema_hash: nativeview_store::tables_schema_hash(&[&SchemaAlpha::DESC]),
            app_build_id: AppBuildId(1),
            env_hash: 0,
        };
        let meta_beta = Frame0Meta {
            table_schema_hash: nativeview_store::tables_schema_hash(&[&SchemaBeta::DESC]),
            app_build_id: AppBuildId(1),
            env_hash: 0,
        };
        assert_ne!(meta_alpha.table_schema_hash, meta_beta.table_schema_hash);
        let bytes = Frame0File::encode(&store, meta_alpha).expect("encode frame0");
        assert_eq!(
            Frame0File::validate_bytes(&bytes, meta_beta).unwrap_err(),
            Frame0Miss::SchemaMismatch {
                expected: meta_beta.table_schema_hash,
                actual: meta_alpha.table_schema_hash,
            }
        );
    }
}
