//! Error types for `.chrono-timeline` compilation and inspection.

use core::fmt;

/// Error returned while encoding, decoding, or compiling `.chrono-timeline` archives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChronoError {
    /// Input buffer is truncated or shorter than its declared header/trailer.
    Truncated(&'static str),
    /// Container magic did not match `0xD1561A71`.
    InvalidMagic(u32),
    /// Container TOC entry points out of bounds or overlaps the trailer.
    InvalidTocEntry { index: usize, offset: u64, length: u64 },
    /// Malformed Protobuf wire tag, varint, or length prefix.
    InvalidProtobuf(&'static str),
    /// Malformed Apple `bplist00` binary property list.
    InvalidBplist(&'static str),
    /// Invalid or empty `NvSceneView` / node graph.
    InvalidScene(&'static str),
    /// Non-finite numeric input or out-of-range configuration value.
    InvalidInput(&'static str),
}

impl fmt::Display for ChronoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated(ctx) => write!(f, "truncated chrono archive data: {ctx}"),
            Self::InvalidMagic(m) => write!(f, "invalid chrono archive magic 0x{m:08X} (expected 0xD1561A71)"),
            Self::InvalidTocEntry { index, offset, length } => {
                write!(f, "invalid chrono TOC entry #{index}: offset=0x{offset:x} len={length}")
            }
            Self::InvalidProtobuf(msg) => write!(f, "invalid protobuf wire data: {msg}"),
            Self::InvalidBplist(msg) => write!(f, "invalid bplist00 data: {msg}"),
            Self::InvalidScene(msg) => write!(f, "invalid NvSceneView for chrono compile: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid chrono compile input: {msg}"),
        }
    }
}

impl std::error::Error for ChronoError {}
