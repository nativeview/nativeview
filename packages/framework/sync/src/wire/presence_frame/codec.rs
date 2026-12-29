//! Zero-allocation encoders and borrowed decoders for [`PresenceFrame`].

use nativeview_codec::{ByteReader, ByteSink, ByteWriter, SliceWriter};
use nativeview_wire_core::{NvWireChannel, NvWireFrame, NvWireFrameRef, NvWireKind};

use super::{
    MAX_PRESENCE_ENTRIES, MAX_PRESENCE_FRAME_BYTES, PRESENCE_ENTRY_HEADER_LEN,
    PRESENCE_FRAME_VERSION, PRESENCE_HEADER_LEN, PresenceEntry, PresenceEntryHeader,
    PresenceEntryRef, PresenceFrameHeader, PresenceOp,
};
use crate::error::SyncError;
use crate::handles::RoomId;

/// Owned `PresenceFrame` containing a 16-byte header and 1..=64 entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceFrame {
    /// Fixed 16-byte frame header.
    pub header: PresenceFrameHeader,
    /// Owned list of presence entries (`1..=MAX_PRESENCE_ENTRIES`).
    pub entries: Vec<PresenceEntry>,
}

impl PresenceFrame {
    /// Encodes into `out` (clearing `out` first) while enforcing the 1,180-byte MTU cap.
    pub fn encode_into(&self, out: &mut Vec<u8>) -> Result<(), SyncError> {
        let total = validate_encode_plan(self.header, self.entries.len(), |i| {
            let e = &self.entries[i];
            (e.header, e.meta.as_slice())
        })?;
        out.clear();
        ByteWriter::with_buf(out, |w| {
            w.reserve(total);
            self.header.write_to(w)?;
            for entry in &self.entries {
                entry.header.write_to(w)?;
                w.put_raw(&entry.meta)?;
            }
            Ok(())
        })
    }

    /// Encodes into a fresh `Vec<u8>`.
    pub fn encode(&self) -> Result<Vec<u8>, SyncError> {
        let mut out = Vec::with_capacity(PRESENCE_HEADER_LEN + self.entries.len() * 32);
        self.encode_into(&mut out)?;
        Ok(out)
    }

    /// Wraps this [`PresenceFrame`] in an `NvWireFrame` on `NvWireChannel::Presence`.
    ///
    /// `PresenceOp::Update` uses RFC 9221 datagram framing (`with_datagram(true)`, no outer
    /// `XXH64` so `16 + <= 1,180 <= 1,196 B` fits one QUIC MTU datagram); `BatchSnapshot` and
    /// `PeerLeft` ride the reliable stream (`with_datagram(false)`).
    pub fn to_wire_frame(&self, sequence: u32) -> Result<NvWireFrame, SyncError> {
        let payload = self.encode()?;
        let is_datagram = self.header.op == PresenceOp::Update;
        Ok(NvWireFrame::new(NvWireKind::Presence, sequence, payload)
            .with_channel(NvWireChannel::Presence)
            .with_datagram(is_datagram)
            .with_xxh64(!is_datagram))
    }
}

/// Zero-allocation encoder writing a complete `PresenceFrame` into caller-owned `dst` via
/// [`SliceWriter`]. Returns the exact number of bytes written (`<= MAX_PRESENCE_FRAME_BYTES`).
pub fn encode_presence_frame_into(
    header: PresenceFrameHeader,
    entries: &[PresenceEntryRef<'_>],
    dst: &mut [u8],
) -> Result<usize, SyncError> {
    let total =
        validate_encode_plan(header, entries.len(), |i| (entries[i].header, entries[i].meta))?;
    if dst.len() < total {
        return Err(SyncError::Codec(nativeview_codec::CodecError::Truncated {
            needed: total,
            remaining: dst.len(),
        }));
    }
    let mut w = SliceWriter::new(&mut dst[..total]);
    header.write_to(&mut w)?;
    for entry in entries {
        entry.header.write_to(&mut w)?;
        w.write_raw(entry.meta)?;
    }
    w.finish()?;
    Ok(total)
}

/// Zero-allocation helper encoding a single-peer presence update directly into a stack slice
/// (e.g. `[u8; PRESENCE_SINGLE_UPDATE_BUF_LEN]`).
#[inline]
pub fn encode_single_presence_into(
    room_id: RoomId,
    op: PresenceOp,
    epoch_ms: u32,
    entry: PresenceEntryRef<'_>,
    dst: &mut [u8],
) -> Result<usize, SyncError> {
    let header = PresenceFrameHeader::new(op, 1, room_id, epoch_ms);
    encode_presence_frame_into(header, core::slice::from_ref(&entry), dst)
}

/// Zero-allocation, pre-validated borrowed view over an encoded `PresenceFrame`.
///
/// Every header, flag, metadata bound (`<= 256 B`), MTU cap (`<= 1,180 B`), and exact EOF is
/// checked upfront in [`Self::decode`] with 0 heap allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceFrameView<'a> {
    /// Validated 16-byte frame header.
    pub header: PresenceFrameHeader,
    body: &'a [u8],
}

impl<'a> PresenceFrameView<'a> {
    /// Validates and decodes a `PresenceFrame` directly from `bytes` with zero heap allocations.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, SyncError> {
        if bytes.len() > MAX_PRESENCE_FRAME_BYTES {
            return Err(SyncError::PayloadTooLarge {
                kind: "presence_frame",
                len: bytes.len(),
                max: MAX_PRESENCE_FRAME_BYTES,
            });
        }
        let mut r = ByteReader::new(bytes);
        let header = PresenceFrameHeader::decode_from(&mut r)?;
        let body_start = r.pos();
        for _ in 0..header.entry_count {
            let entry_hdr = PresenceEntryHeader::decode_from(&mut r)?;
            let _ = r.read_exact(usize::from(entry_hdr.meta_len))?;
        }
        r.finish()?;
        Ok(Self {
            header,
            body: &bytes[body_start..],
        })
    }

    /// Decodes a `PresenceFrameView` carried inside a validated `NvWireFrameRef`.
    pub fn from_wire_frame(wire: NvWireFrameRef<'a>) -> Result<Self, SyncError> {
        if wire.header.channel != NvWireChannel::Presence
            || wire.header.kind != NvWireKind::Presence
        {
            return Err(SyncError::InvalidValue(
                "expected NvWireChannel::Presence + NvWireKind::Presence",
            ));
        }
        Self::decode(wire.payload)
    }

    /// Returns a zero-allocation iterator over every validated [`PresenceEntryRef`] in this frame.
    #[inline]
    pub fn entries(&self) -> PresenceEntriesIter<'a> {
        PresenceEntriesIter {
            reader: ByteReader::new(self.body),
            remaining: self.header.entry_count,
        }
    }

    /// Converts this validated borrowed view into an owned [`PresenceFrame`].
    pub fn to_owned(&self) -> PresenceFrame {
        let mut entries = Vec::with_capacity(usize::from(self.header.entry_count));
        for entry in self.entries() {
            entries.push(PresenceEntry {
                header: entry.header,
                meta: entry.meta.to_vec(),
            });
        }
        PresenceFrame {
            header: self.header,
            entries,
        }
    }
}

/// Zero-allocation iterator over validated [`PresenceEntryRef`] entries inside a [`PresenceFrameView`].
#[derive(Debug, Clone)]
pub struct PresenceEntriesIter<'a> {
    reader: ByteReader<'a>,
    remaining: u16,
}

impl<'a> Iterator for PresenceEntriesIter<'a> {
    type Item = PresenceEntryRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let header = PresenceEntryHeader::decode_from(&mut self.reader).ok()?;
        let meta = self.reader.read_exact(usize::from(header.meta_len)).ok()?;
        Some(PresenceEntryRef { header, meta })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = usize::from(self.remaining);
        (n, Some(n))
    }
}

impl ExactSizeIterator for PresenceEntriesIter<'_> {}

fn validate_encode_plan<'a>(
    header: PresenceFrameHeader,
    count: usize,
    get_entry: impl Fn(usize) -> (PresenceEntryHeader, &'a [u8]),
) -> Result<usize, SyncError> {
    if header.version != PRESENCE_FRAME_VERSION {
        return Err(SyncError::UnsupportedVersion(header.version));
    }
    if count == 0 || count > MAX_PRESENCE_ENTRIES {
        return Err(SyncError::InvalidEntryCount {
            count,
            min: 1,
            max: MAX_PRESENCE_ENTRIES,
        });
    }
    if usize::from(header.entry_count) != count {
        return Err(SyncError::InvalidEntryCount {
            count: usize::from(header.entry_count),
            min: count,
            max: count,
        });
    }
    let mut total = PRESENCE_HEADER_LEN;
    for i in 0..count {
        let (ehdr, meta) = get_entry(i);
        ehdr.validate()?;
        if usize::from(ehdr.meta_len) != meta.len() {
            return Err(SyncError::InvalidValue(
                "presence entry header.meta_len does not match meta slice length",
            ));
        }
        total = total.saturating_add(PRESENCE_ENTRY_HEADER_LEN + meta.len());
    }
    if total > MAX_PRESENCE_FRAME_BYTES {
        return Err(SyncError::PayloadTooLarge {
            kind: "presence_frame",
            len: total,
            max: MAX_PRESENCE_FRAME_BYTES,
        });
    }
    Ok(total)
}
