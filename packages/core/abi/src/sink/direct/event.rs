//! Typed Direct-First push-event trait ([`DirectEvent`]) and zero-allocation emit/decode helpers
//! lifted out of generated `emit_<mod>_<ev>` / `decode_<mod>_<ev>` bindings.

use nve_codec::{with_stack_writer, ByteSink, CodecError, NveDecode, NveEncode, SliceWriter, StackWriter};

use crate::host::HostServiceId;

use super::{NveDirectEventSink, NveModStatus};
use super::super::SurfaceToken;

/// Typed Direct-First push event metadata & wire framing contract implemented by every generated
/// `<Module><Event>Event` struct.
pub trait DirectEvent: NveEncode + NveDecode {
    /// Owning capability module's [`HostServiceId`].
    const SERVICE_ID: HostServiceId;
    /// Module-scoped 1-based event identifier.
    const EVENT_ID: u32;
    /// Whether the event is `#[event(retained)]`.
    const RETAINED: bool;
    /// Exact encoded byte length when fixed-size (`Some(0)` for empty, `Some(n)` for fixed scalar/struct),
    /// or `None` for variable-length / zero-framing raw payloads.
    const FIXED_SIZE: Option<usize>;

    /// Emits `self` through `sink` targeting `target`, preserving its exact canonical wire shape.
    #[inline]
    fn emit_to(&self, sink: NveDirectEventSink, target: SurfaceToken) -> NveModStatus {
        match Self::FIXED_SIZE {
            Some(0) => sink.emit_bytes(target, Self::SERVICE_ID, Self::EVENT_ID, Self::RETAINED, &[]),
            Some(n) if n <= 64 => {
                let mut buf = [0u8; 64];
                let mut sw = SliceWriter::new(&mut buf[..n]);
                if self.encode(&mut sw).is_err() || sw.remaining() != 0 {
                    return NveModStatus::Codec;
                }
                sink.emit_bytes(
                    target,
                    Self::SERVICE_ID,
                    Self::EVENT_ID,
                    Self::RETAINED,
                    sw.written(),
                )
            }
            _ => emit_encoded_event(
                sink,
                target,
                Self::SERVICE_ID,
                Self::EVENT_ID,
                Self::RETAINED,
                |w| self.encode(w),
            ),
        }
    }

    /// Decodes a direct push event payload from `bytes`, preserving its exact canonical wire shape.
    #[inline]
    fn decode_payload(bytes: &[u8]) -> Result<Self, CodecError> {
        if Self::FIXED_SIZE == Some(0) && !bytes.is_empty() {
            return Err(CodecError::TrailingBytes(bytes.len()));
        }
        Self::decode_exact(bytes)
    }
}

/// Emits a [`DirectEvent`] through `sink` with zero heap allocation on small/fixed payloads.
#[inline]
pub fn emit_event<E: DirectEvent>(
    sink: NveDirectEventSink,
    target: SurfaceToken,
    event: &E,
) -> NveModStatus {
    event.emit_to(sink, target)
}

/// Decodes a [`DirectEvent`] from its direct push event payload bytes.
#[inline]
pub fn decode_event<E: DirectEvent>(bytes: &[u8]) -> Result<E, CodecError> {
    E::decode_payload(bytes)
}

/// Emits a zero-framing optional raw byte payload (`[0]` for `None`, `[1, bytes...]` for `Some`)
/// using a stack-first `512 B` buffer.
#[inline]
pub fn emit_opt_raw_event(
    sink: NveDirectEventSink,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    retained: bool,
    opt: Option<&[u8]>,
) -> NveModStatus {
    match opt {
        None => sink.emit_bytes(target, service_id, event_id, retained, &[0u8]),
        Some(bytes) => emit_encoded_event(sink, target, service_id, event_id, retained, |w| {
            w.put_u8(1)?;
            w.put_raw(bytes)
        }),
    }
}

/// Encodes a positional event payload into a stack-first `512 B` [`StackWriter`] and emits it.
#[inline]
pub fn emit_encoded_event(
    sink: NveDirectEventSink,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    retained: bool,
    encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
) -> NveModStatus {
    match with_stack_writer::<512, _>(encode, |bytes| {
        sink.emit_bytes(target, service_id, event_id, retained, bytes)
    }) {
        Ok(st) => st,
        Err(_) => NveModStatus::Codec,
    }
}

/// Decodes a zero-framing raw UTF-8 string event payload (`WirePayloadShape::RawStr`).
#[inline]
pub fn decode_raw_str_event(bytes: &[u8]) -> Result<String, CodecError> {
    core::str::from_utf8(bytes)
        .map(String::from)
        .map_err(|_| CodecError::InvalidUtf8)
}

/// Decodes a zero-framing optional raw byte event payload (`WirePayloadShape::OptRawBytes`).
#[inline]
pub fn decode_opt_raw_bytes_event(bytes: &[u8]) -> Result<Option<Vec<u8>>, CodecError> {
    super::super::wire::bridge::decode_opt_raw_bytes_ref(bytes).map(|opt| opt.map(<[u8]>::to_vec))
}
