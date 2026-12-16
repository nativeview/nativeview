//! Zero-dependency Protobuf wire-format encoder and reader for SwiftUI `DisplayList` archives.

use crate::error::ChronoError;

/// Protobuf wire types used in `SwiftUICore` `ProtobufMessage` streams.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireType {
    Varint = 0,
    Fixed64 = 1,
    LengthDelimited = 2,
    Fixed32 = 5,
}

impl WireType {
    /// Decodes a 3-bit wire type tag.
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Varint),
            1 => Some(Self::Fixed64),
            2 => Some(Self::LengthDelimited),
            5 => Some(Self::Fixed32),
            _ => None,
        }
    }
}

/// Zero-dependency Protobuf wire encoder writing into an owned byte buffer.
#[derive(Debug, Default, Clone)]
pub struct ProtoWriter {
    buf: Vec<u8>,
}

impl ProtoWriter {
    /// Creates an empty Protobuf writer.
    #[inline]
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// Creates a Protobuf writer with pre-reserved capacity.
    #[inline]
    pub fn with_capacity(cap: usize) -> Self {
        Self { buf: Vec::with_capacity(cap) }
    }

    /// Returns the encoded bytes so far.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    /// Consumes the writer and returns the encoded bytes.
    #[inline]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// Returns `true` if no bytes have been written.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Writes a field tag `(field_number << 3) | wire_type`.
    #[inline]
    pub fn write_tag(&mut self, field: u32, wire_type: WireType) {
        let key = ((field as u64) << 3) | (wire_type as u64);
        self.write_raw_varint(key);
    }

    /// Writes a raw base-128 unsigned varint.
    #[inline]
    pub fn write_raw_varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.buf.push(((value as u8) & 0x7F) | 0x80);
            value >>= 7;
        }
        self.buf.push(value as u8);
    }

    /// Writes an unsigned varint field (`uint32` / `uint64` / `enum`).
    #[inline]
    pub fn write_varint(&mut self, field: u32, value: u64) {
        self.write_tag(field, WireType::Varint);
        self.write_raw_varint(value);
    }

    /// Writes a boolean field as varint `0` or `1`.
    #[inline]
    pub fn write_bool(&mut self, field: u32, value: bool) {
        self.write_varint(field, u64::from(value));
    }

    /// Writes a ZigZag-encoded signed varint (`sint64`).
    #[inline]
    pub fn write_sint64(&mut self, field: u32, value: i64) {
        let encoded = ((value << 1) ^ (value >> 63)) as u64;
        self.write_varint(field, encoded);
    }

    /// Writes a two's-complement signed varint (`int64`).
    #[inline]
    pub fn write_int64(&mut self, field: u32, value: i64) {
        self.write_varint(field, value as u64);
    }

    /// Writes a 32-bit little-endian `fixed32` field.
    #[inline]
    pub fn write_fixed32(&mut self, field: u32, value: u32) {
        self.write_tag(field, WireType::Fixed32);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes an IEEE-754 `f32` field (wire type `Fixed32`).
    #[inline]
    pub fn write_f32(&mut self, field: u32, value: f32) {
        self.write_fixed32(field, value.to_bits());
    }

    /// Writes an IEEE-754 `f32` field only when `value != 0.0` (matches SwiftUI's omit-default rule).
    #[inline]
    pub fn write_f32_if_nonzero(&mut self, field: u32, value: f32) {
        if value != 0.0 {
            self.write_f32(field, value);
        }
    }

    /// Writes a 64-bit little-endian `fixed64` field.
    #[inline]
    pub fn write_fixed64(&mut self, field: u32, value: u64) {
        self.write_tag(field, WireType::Fixed64);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes an IEEE-754 `f64` field (wire type `Fixed64`).
    #[inline]
    pub fn write_f64(&mut self, field: u32, value: f64) {
        self.write_fixed64(field, value.to_bits());
    }

    /// Writes a length-delimited byte slice (`bytes`).
    #[inline]
    pub fn write_bytes(&mut self, field: u32, data: &[u8]) {
        self.write_tag(field, WireType::LengthDelimited);
        self.write_raw_varint(data.len() as u64);
        self.buf.extend_from_slice(data);
    }

    /// Writes a length-delimited UTF-8 string (`string`).
    #[inline]
    pub fn write_str(&mut self, field: u32, s: &str) {
        self.write_bytes(field, s.as_bytes());
    }

    /// Encodes a nested message using `build` and writes it as a length-delimited field.
    pub fn write_message(&mut self, field: u32, build: impl FnOnce(&mut ProtoWriter)) {
        let mut child = ProtoWriter::new();
        build(&mut child);
        self.write_bytes(field, child.as_bytes());
    }

    /// Encodes a nested message and writes it only if the child emitted at least one byte.
    pub fn write_nonempty_message(&mut self, field: u32, build: impl FnOnce(&mut ProtoWriter)) {
        let mut child = ProtoWriter::new();
        build(&mut child);
        if !child.is_empty() {
            self.write_bytes(field, child.as_bytes());
        }
    }
}

/// One decoded Protobuf field from [`ProtoReader`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtoField<'a> {
    Varint { field: u32, value: u64 },
    Fixed64 { field: u32, value: u64 },
    Bytes { field: u32, data: &'a [u8] },
    Fixed32 { field: u32, value: u32 },
}

impl<'a> ProtoField<'a> {
    /// Returns the Protobuf field number.
    #[inline]
    pub const fn field(&self) -> u32 {
        match *self {
            Self::Varint { field, .. }
            | Self::Fixed64 { field, .. }
            | Self::Bytes { field, .. }
            | Self::Fixed32 { field, .. } => field,
        }
    }

    /// Interprets a `Fixed32` payload as `f32`.
    #[inline]
    pub const fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Fixed32 { value, .. } => Some(f32::from_bits(value)),
            _ => None,
        }
    }

    /// Interprets a `Fixed64` payload as `f64`.
    #[inline]
    pub const fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Fixed64 { value, .. } => Some(f64::from_bits(value)),
            _ => None,
        }
    }
}

/// Streaming zero-copy Protobuf wire reader.
#[derive(Debug, Clone, Copy)]
pub struct ProtoReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    /// Creates a reader over `data`.
    #[inline]
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Returns `true` when all bytes have been consumed.
    #[inline]
    pub const fn is_eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    /// Reads the next wire field, or `Ok(None)` at EOF.
    pub fn next_field(&mut self) -> Result<Option<ProtoField<'a>>, ChronoError> {
        if self.pos >= self.data.len() {
            return Ok(None);
        }
        let key = self.read_varint()?;
        let field = u32::try_from(key >> 3).map_err(|_| ChronoError::InvalidProtobuf("field overflow"))?;
        if field == 0 {
            return Err(ChronoError::InvalidProtobuf("field number 0"));
        }
        let wt = WireType::from_u8((key & 7) as u8)
            .ok_or(ChronoError::InvalidProtobuf("unsupported wire type"))?;
        match wt {
            WireType::Varint => Ok(Some(ProtoField::Varint { field, value: self.read_varint()? })),
            WireType::Fixed64 => {
                let bytes = self.take(8)?;
                let mut arr = [0u8; 8];
                arr.copy_from_slice(bytes);
                Ok(Some(ProtoField::Fixed64 { field, value: u64::from_le_bytes(arr) }))
            }
            WireType::Fixed32 => {
                let bytes = self.take(4)?;
                let mut arr = [0u8; 4];
                arr.copy_from_slice(bytes);
                Ok(Some(ProtoField::Fixed32 { field, value: u32::from_le_bytes(arr) }))
            }
            WireType::LengthDelimited => {
                let len = usize::try_from(self.read_varint()?)
                    .map_err(|_| ChronoError::InvalidProtobuf("length overflow"))?;
                let slice = self.take(len)?;
                Ok(Some(ProtoField::Bytes { field, data: slice }))
            }
        }
    }

    /// Collects all fields in the current message.
    pub fn collect_all(mut self) -> Result<Vec<ProtoField<'a>>, ChronoError> {
        let mut out = Vec::new();
        while let Some(field) = self.next_field()? {
            out.push(field);
        }
        Ok(out)
    }

    fn read_varint(&mut self) -> Result<u64, ChronoError> {
        let mut result = 0u64;
        let mut shift = 0u32;
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            if shift >= 64 || (shift == 63 && (b & 0x7F) > 1) {
                return Err(ChronoError::InvalidProtobuf("varint overflow"));
            }
            result |= u64::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(result);
            }
            shift += 7;
        }
        Err(ChronoError::InvalidProtobuf("truncated varint"))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], ChronoError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(ChronoError::InvalidProtobuf("slice overflow"))?;
        if end > self.data.len() {
            return Err(ChronoError::InvalidProtobuf("truncated payload"));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_scalar_and_nested_fields() -> Result<(), ChronoError> {
        let mut w = ProtoWriter::new();
        w.write_varint(1, 137);
        w.write_f32(2, 164.33333);
        w.write_f64(3, 3.0);
        w.write_str(4, "WidgetKit");
        w.write_message(5, |m| {
            m.write_bool(1, true);
            m.write_sint64(2, -42);
        });

        let fields = ProtoReader::new(w.as_bytes()).collect_all()?;
        assert_eq!(fields.len(), 5);
        assert_eq!(fields[0], ProtoField::Varint { field: 1, value: 137 });
        assert_eq!(fields[1].as_f32(), Some(164.33333));
        assert_eq!(fields[2].as_f64(), Some(3.0));
        assert_eq!(fields[3], ProtoField::Bytes { field: 4, data: b"WidgetKit" });
        if let ProtoField::Bytes { field: 5, data } = fields[4] {
            let nested = ProtoReader::new(data).collect_all()?;
            assert_eq!(nested[0], ProtoField::Varint { field: 1, value: 1 });
            assert_eq!(nested[1], ProtoField::Varint { field: 2, value: 83 });
        } else {
            return Err(ChronoError::InvalidProtobuf("expected nested msg"));
        }
        Ok(())
    }
}
