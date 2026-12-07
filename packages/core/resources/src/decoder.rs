//! Pluggable, capability-agnostic resource decoding seam ([`ResourceDecoder`]) and the ordered
//! [`DecoderChain`] (with one process-wide instance per `(T, P, E)`). The error type `E` defaults
//! to [`ResourceDecodeError`]; a capability with its own typed error (images) uses that instead,
//! so errors reach callers without conversion.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock, RwLock};

use crate::chain::ArcChain;

/// Decoded resource value paired with its approximate resident memory footprint in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedResource<T> {
    /// Decoded domain value.
    pub value: T,
    /// Approximate resident memory footprint in bytes for LRU budgeting.
    pub cost_bytes: usize,
}

impl<T> DecodedResource<T> {
    /// Pairs a decoded `value` with its estimated `cost_bytes` footprint.
    #[inline]
    pub const fn new(value: T, cost_bytes: usize) -> Self {
        Self { value, cost_bytes }
    }
}

/// Errors produced by a [`ResourceDecoder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceDecodeError {
    /// Input bytes did not match any supported format.
    UnsupportedFormat,
    /// Input bytes were malformed or failed integrity validation.
    Corrupt(String),
    /// Decoded output or input exceeded the configured size cap.
    TooLarge {
        /// Observed size in bytes.
        size: usize,
        /// Configured upper bound in bytes.
        limit: usize,
    },
    /// Catch-all decoder error message.
    Other(String),
}

impl fmt::Display for ResourceDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => write!(f, "unsupported resource format"),
            Self::Corrupt(msg) => write!(f, "corrupt resource payload: {msg}"),
            Self::TooLarge { size, limit } => write!(f, "resource too large: {size} bytes exceeds limit of {limit} bytes"),
            Self::Other(msg) => write!(f, "resource decode error: {msg}"),
        }
    }
}

impl std::error::Error for ResourceDecodeError {}

/// Capability-agnostic extension point implemented by format/codec decoders (raster codecs,
/// vector flat/markup parsers, fonts, audio/animation containers, etc.).
pub trait ResourceDecoder<T: Send + Sync + 'static, P: Send + Sync + 'static = (), E: 'static = ResourceDecodeError>: Send + Sync {
    /// Stable name; registering a decoder replaces any registered decoder with the same name.
    fn name(&self) -> &'static str;

    /// Cheap magic-byte check: `true` iff this decoder recognizes `bytes`.
    fn can_decode(&self, bytes: &[u8]) -> bool;

    /// Decodes `bytes`: `None` when unrecognized (sniffed once, here), otherwise the result.
    fn decode(&self, bytes: &[u8], params: &P) -> Option<Result<DecodedResource<T>, E>>;
}

/// Ordered, thread-safe chain of [`ResourceDecoder`]s. Dispatch iterates a copy-on-write snapshot
/// with no lock held and allocates nothing; decoders may register re-entrantly while decoding.
pub struct DecoderChain<T: Send + Sync + 'static, P: Send + Sync + 'static = (), E: 'static = ResourceDecodeError> {
    decoders: ArcChain<dyn ResourceDecoder<T, P, E>>,
}

impl<T: Send + Sync + 'static, P: Send + Sync + 'static, E: 'static> Default for DecoderChain<T, P, E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Send + Sync + 'static, P: Send + Sync + 'static, E: 'static> fmt::Debug for DecoderChain<T, P, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecoderChain").field("len", &self.len()).finish()
    }
}

type GlobalChains = RwLock<HashMap<TypeId, &'static (dyn Any + Send + Sync)>>;

impl<T: Send + Sync + 'static, P: Send + Sync + 'static, E: 'static> DecoderChain<T, P, E> {
    /// Creates an empty [`DecoderChain`].
    pub fn new() -> Self {
        Self::with_decoders([])
    }

    /// A chain holding `decoders` in priority order.
    pub fn with_decoders(decoders: impl IntoIterator<Item = Arc<dyn ResourceDecoder<T, P, E>>>) -> Self {
        Self { decoders: ArcChain::new(decoders) }
    }

    /// The process-wide chain for `(T, P)`: codec modules register here (e.g. Skia raster codecs
    /// for images) and every consumer of that resource type falls back to it. Consumers cache the
    /// returned reference (one registry lookup per process), as `image_decoders()` does.
    #[expect(
        clippy::disallowed_methods,
        reason = "generic statics are impossible in Rust: one cold TypeId-keyed downcast per (T, P) registry lookup, never per node"
    )]
    pub fn global() -> &'static Self {
        static CHAINS: OnceLock<GlobalChains> = OnceLock::new();
        let chains = CHAINS.get_or_init(Default::default);
        let key = TypeId::of::<Self>();
        let found = chains.read().unwrap_or_else(|e| e.into_inner()).get(&key).copied();
        let entry = found.unwrap_or_else(|| {
            *chains
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .entry(key)
                .or_insert_with(|| Box::leak(Box::new(Self::new())))
        });
        entry.downcast_ref::<Self>().expect("global DecoderChain registry is keyed by its own TypeId")
    }

    /// Registers `decoder` at the highest priority, replacing any decoder with the same name.
    pub fn register(&self, decoder: Arc<dyn ResourceDecoder<T, P, E>>) {
        let name = decoder.name();
        self.decoders.register(decoder, |d| d.name() == name);
    }

    /// Appends `decoder` at the lowest priority (built-in fallbacks), replacing any decoder with
    /// the same name.
    pub fn push(&self, decoder: Arc<dyn ResourceDecoder<T, P, E>>) {
        let name = decoder.name();
        self.decoders.push(decoder, |d| d.name() == name);
    }

    /// Removes the decoder named `name`; `true` if one was registered.
    pub fn unregister(&self, name: &str) -> bool {
        self.decoders.unregister(|d| d.name() == name)
    }

    /// Returns the number of registered decoders in this chain.
    pub fn len(&self) -> usize {
        self.decoders.len()
    }

    /// Returns `true` if no decoders are registered in this chain.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `true` iff any registered decoder recognizes `bytes`.
    pub fn can_decode(&self, bytes: &[u8]) -> bool {
        self.decoders.any(|dec| dec.can_decode(bytes))
    }

    /// Decodes `bytes` with the first decoder that succeeds; otherwise the first error, or `None`
    /// when no decoder recognizes `bytes`.
    pub fn decode(&self, bytes: &[u8], params: &P) -> Option<Result<DecodedResource<T>, E>> {
        self.decoders.dispatch(|dec| dec.decode(bytes, params))
    }
}
