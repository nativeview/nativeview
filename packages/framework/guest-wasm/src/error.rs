//! Structured error, trap-state, and bounded guest console log types for `nativeview-guest-wasm`.

use std::collections::VecDeque;
use std::fmt;

use nativeview_abi::ReprEnum;
use nativeview_store::wire::WireError;

/// Maximum UTF-8 byte length stored per `nv_host_log` record (4 KiB).
pub const MAX_LOG_MESSAGE_BYTES: usize = 4096;

/// Maximum number of log records retained in a session's [`GuestLogBuffer`].
pub const MAX_LOG_RECORDS: usize = 512;

/// Severity level emitted by a guest via `nv_host_log(level, ptr, len)`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
pub enum GuestLogLevel {
    /// `NV_HOST_LOG_ERROR` (`0`).
    Error = 0,
    /// `NV_HOST_LOG_WARN` (`1`).
    Warn = 1,
    /// `NV_HOST_LOG_INFO` (`2`).
    Info = 2,
    /// `NV_HOST_LOG_DEBUG` (`3`).
    Debug = 3,
}

impl GuestLogLevel {
    /// Converts a raw `nv_host_log` level discriminant into [`GuestLogLevel`].
    #[must_use]
    #[inline]
    pub const fn from_raw(raw: u32) -> Self {
        match Self::try_from_u32(raw) {
            Some(level) => level,
            None => Self::Debug,
        }
    }
}

/// One bounded UTF-8 console record captured from `nv_host_log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestLogRecord {
    /// Record severity.
    pub level: GuestLogLevel,
    /// Monotonic milliseconds since surface start when logged.
    pub monotonic_ms: u64,
    /// UTF-8 message truncated to at most [`MAX_LOG_MESSAGE_BYTES`] bytes on a char boundary.
    pub message: String,
}

/// Bounded ring buffer (512 messages, 4 KiB/message) inspectable by the host Dev Sheet.
#[derive(Debug, Clone, Default)]
pub struct GuestLogBuffer {
    records: VecDeque<GuestLogRecord>,
    dropped_count: u64,
}

impl GuestLogBuffer {
    /// Creates an empty bounded log buffer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            records: VecDeque::new(),
            dropped_count: 0,
        }
    }

    /// Appends one bounded UTF-8 message (evicting the oldest record when full).
    pub fn push(&mut self, level: GuestLogLevel, monotonic_ms: u64, raw_bytes: &[u8]) {
        let clamped = if raw_bytes.len() > MAX_LOG_MESSAGE_BYTES {
            &raw_bytes[..MAX_LOG_MESSAGE_BYTES]
        } else {
            raw_bytes
        };
        let message = String::from_utf8_lossy(clamped).into_owned();
        if self.records.len() >= MAX_LOG_RECORDS {
            let _ = self.records.pop_front();
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        self.records.push_back(GuestLogRecord {
            level,
            monotonic_ms,
            message,
        });
    }

    /// Iterates over retained log records in oldest-to-newest order.
    pub fn iter(&self) -> impl Iterator<Item = &GuestLogRecord> {
        self.records.iter()
    }

    /// Snapshots all retained records into an owned vector.
    #[must_use]
    pub fn snapshot(&self) -> Vec<GuestLogRecord> {
        self.records.iter().cloned().collect()
    }

    /// Number of currently retained records (`<= MAX_LOG_RECORDS`).
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether no records are retained.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Total records evicted because the ring buffer reached [`MAX_LOG_RECORDS`].
    #[must_use]
    pub const fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    /// Clears all retained records and resets the drop counter.
    pub fn clear(&mut self) {
        self.records.clear();
        self.dropped_count = 0;
    }
}

/// Classification of a fatal guest execution failure triggering unconditional teardown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestTrapKind {
    /// Guest exceeded its configured `wasmi` fuel budget (infinite loop or runaway compute).
    FuelExhausted,
    /// Guest exceeded linear memory or table `ResourceLimiter` limits.
    MemoryLimit,
    /// Uncaught WebAssembly trap (`unreachable`, out-of-bounds, divide-by-zero, etc.).
    WasmTrap,
    /// Guest returned an invalid pointer/length, reserved tick bits, or malformed ABI frame.
    InvalidAbiOutput,
    /// Guest emitted a forbidden URI in an `NV02` scene delta.
    SanitizeViolation,
}

/// Structured diagnostic snapshot captured when a guest traps, exposed to host recovery UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestTrapState {
    /// Root trap classification.
    pub kind: GuestTrapKind,
    /// Guest export or lifecycle step that trapped (e.g. `"nv_guest_render"`).
    pub operation: &'static str,
    /// Human-readable diagnostic detail.
    pub message: String,
    /// Remaining fuel at the time of trap (0 on fuel exhaustion).
    pub fuel_remaining: u64,
    /// Approximate linear memory size in bytes at the time of trap.
    pub memory_bytes: usize,
    /// Origin identifier (32-char hex) owning the trapped instance.
    pub origin_id: String,
    /// Reload generation fence active when the trap occurred.
    pub reload_gen: u64,
}

impl fmt::Display for GuestTrapState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "guest trap ({:?}) during {} [origin={} gen={}]: {}",
            self.kind, self.operation, self.origin_id, self.reload_gen, self.message
        )
    }
}

/// Errors returned while compiling, validating, or instantiating a WASM guest module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestLoadError {
    /// `nv_guest_abi_info` reported an incompatible ABI version or core table schema hash.
    IncompatibleAbi {
        /// Host's required `NV_GUEST_ABI_VERSION`.
        expected_version: u32,
        /// Guest's reported `abi_version`.
        actual_version: u32,
        /// Host's `core_tables_schema_hash()`.
        expected_schema_hash: u64,
        /// Guest's reported `table_schema_hash`.
        actual_schema_hash: u64,
    },
    /// Invalid host configuration (e.g. memory cap > 128 MiB).
    InvalidConfig(String),
    /// `wasmi` failed to validate or compile the `.wasm` bytes.
    Compile(String),
    /// `wasmi` failed to instantiate the module or bind `nv_host` imports.
    Instantiate(String),
    /// A required `nv_guest` export or linear `memory` export was missing or had wrong signature.
    MissingExport(&'static str),
    /// `nv_guest_abi_info` trapped, returned wrong byte count, or wrote invalid bytes.
    AbiHandshakeFailed(String),
    /// `nv_guest_create` returned handle `0` (guest initialization refused).
    CreateFailed,
    /// Guest trapped during `nv_guest_abi_info` or `nv_guest_create`.
    Trap(GuestTrapState),
}

impl fmt::Display for GuestLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncompatibleAbi {
                expected_version,
                actual_version,
                expected_schema_hash,
                actual_schema_hash,
            } => write!(
                f,
                "incompatible guest ABI (expected v{expected_version} schema 0x{expected_schema_hash:016x}, got v{actual_version} schema 0x{actual_schema_hash:016x})"
            ),
            Self::InvalidConfig(msg) => write!(f, "invalid guest config: {msg}"),
            Self::Compile(msg) => write!(f, "wasm compile error: {msg}"),
            Self::Instantiate(msg) => write!(f, "wasm instantiate error: {msg}"),
            Self::MissingExport(name) => write!(f, "missing or mismatched wasm export `{name}`"),
            Self::AbiHandshakeFailed(msg) => write!(f, "nv_guest_abi_info failed: {msg}"),
            Self::CreateFailed => write!(f, "nv_guest_create returned null handle 0"),
            Self::Trap(t) => write!(f, "{t}"),
        }
    }
}

impl std::error::Error for GuestLoadError {}

/// Errors produced by [`crate::sanitize::Nv02Sanitizer`] when inspecting a guest `NV02` commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SanitizeError {
    /// Underlying `NV02` framing was malformed.
    Wire(WireError),
    /// A URI violated origin/scheme/traversal policy.
    ForbiddenUri {
        /// Resource kind or table context (e.g. `"nv.res.image_src"`).
        context: &'static str,
        /// Rejection explanation.
        reason: String,
    },
    /// Inline `data:` URI exceeded the configured byte cap.
    OversizedDataUri {
        /// Actual byte length.
        len: usize,
        /// Maximum permitted byte length.
        max: usize,
    },
    /// Inline `ImageSrc::EncodedBytes` or URL resource had malformed word layout.
    MalformedResource {
        /// Resource kind key.
        kind: u64,
        /// Diagnostic reason.
        reason: &'static str,
    },
    /// `manifest.asset_base` was missing or invalid when resolving an `asset://` URI.
    InvalidAssetBase(String),
}

impl fmt::Display for SanitizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wire(e) => write!(f, "invalid NV02 frame: {e}"),
            Self::ForbiddenUri { context, reason } => {
                write!(f, "forbidden URI in {context}: {reason}")
            }
            Self::OversizedDataUri { len, max } => {
                write!(f, "data: URI length {len} exceeds cap {max}")
            }
            Self::MalformedResource { kind, reason } => {
                write!(f, "malformed NV02 resource 0x{kind:016x}: {reason}")
            }
            Self::InvalidAssetBase(msg) => write!(f, "invalid asset_base: {msg}"),
        }
    }
}

impl std::error::Error for SanitizeError {}

impl From<WireError> for SanitizeError {
    fn from(err: WireError) -> Self {
        Self::Wire(err)
    }
}
