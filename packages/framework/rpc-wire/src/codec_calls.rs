//! Zero-allocation RPC call/reply/cancel views and reusable-buffer encoders backing
//! [`crate::codec`].

use nativeview_codec::{write_fixed, ByteReader, ByteSink, ByteWriter, CodecError};
use nativeview_rpc::{ProcId, ReplyKind, Tag64};

use crate::codec::{
    RpcOp, TagIter, WireCodecError, MAX_RPC_CALL_HEADERS, MAX_RPC_HEADER_NAME_BYTES,
    MAX_RPC_HEADER_VALUE_BYTES, MAX_RPC_REPLY_TAGS, RPC_CALL_HEADER_SIZE, RPC_CANCEL_SIZE,
    RPC_REPLY_FLAG_HAS_MORE_CHUNKS, RPC_REPLY_FLAG_INVALIDATE_ALL, RPC_REPLY_HEADER_SIZE,
    RPC_REPLY_KNOWN_FLAGS,
};

/// Zero-allocation iterator yielding validated `(name, value)` metadata headers from [`RpcCallView`].
#[derive(Debug, Clone)]
pub struct HeaderIter<'a> {
    raw: &'a [u8],
    pos: usize,
    remaining: u8,
}

impl<'a> Iterator for HeaderIter<'a> {
    type Item = (&'a str, &'a [u8]);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let mut r = ByteReader::new(&self.raw[self.pos..]);
        let name_len = r.read_u16().ok()? as usize;
        let name_bytes = r.read_exact(name_len).ok()?;
        let name = core::str::from_utf8(name_bytes).ok()?;
        let val_len = r.read_u16().ok()? as usize;
        let val = r.read_exact(val_len).ok()?;
        self.pos += r.pos();
        self.remaining -= 1;
        Some((name, val))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.remaining as usize;
        (n, Some(n))
    }
}

impl ExactSizeIterator for HeaderIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining as usize
    }
}

/// Zero-copy borrowed view of one decoded `RpcOp::Call` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RpcCallView<'a> {
    /// Per-connection client-assigned call correlation ID.
    pub call_id: u32,
    /// Target procedure identifier (`Procedure::ID`).
    pub proc_id: ProcId,
    header_count: u8,
    headers_raw: &'a [u8],
    /// Encoded RPC request arguments payload slice.
    pub body: &'a [u8],
    /// Byte offset of `body` within the input slice (enables zero-copy `Bytes::slice`).
    pub body_offset: usize,
}

impl<'a> RpcCallView<'a> {
    /// Returns the number of per-call metadata headers encoded in this call.
    #[inline]
    pub const fn header_count(&self) -> usize {
        self.header_count as usize
    }

    /// Returns a zero-allocation iterator over validated `(name, value)` call headers.
    #[inline]
    pub fn headers(&self) -> HeaderIter<'a> {
        HeaderIter {
            raw: self.headers_raw,
            pos: 0,
            remaining: self.header_count,
        }
    }

    /// Decodes a standalone `RpcOp::Call` payload (validating header UTF-8 and exact body length).
    pub fn decode(bytes: &'a [u8], max_body_bytes: usize) -> Result<Self, WireCodecError> {
        let mut r = ByteReader::new(bytes);
        let raw_op = r.read_u8()?;
        let op = RpcOp::from_repr(raw_op).ok_or(WireCodecError::UnknownRpcOp(raw_op))?;
        if op != RpcOp::Call {
            return Err(WireCodecError::UnknownRpcOp(raw_op));
        }
        Self::decode_after_op(r, max_body_bytes)
    }

    pub(crate) fn decode_after_op(
        mut r: ByteReader<'a>,
        max_body_bytes: usize,
    ) -> Result<Self, WireCodecError> {
        let flags = r.read_u8()?;
        if flags != 0 {
            return Err(WireCodecError::UnsupportedFlags(flags));
        }
        let header_count = r.read_u8()?;
        if (header_count as usize) > MAX_RPC_CALL_HEADERS {
            return Err(WireCodecError::TooManyHeaders {
                count: header_count as usize,
                max: MAX_RPC_CALL_HEADERS,
            });
        }
        let reserved = r.read_u8()?;
        if reserved != 0 {
            return Err(WireCodecError::NonZeroReserved(u16::from(reserved)));
        }
        let call_id = r.read_u32()?;
        let proc_id = ProcId::from_raw(r.read_u64()?);
        let body_len = r.read_u32()? as usize;
        if body_len > max_body_bytes {
            return Err(WireCodecError::BodyTooLarge {
                len: body_len,
                max: max_body_bytes,
            });
        }
        debug_assert_eq!(r.pos(), RPC_CALL_HEADER_SIZE);

        let headers_start = r.pos();
        let full = r.remaining_slice();
        for _ in 0..header_count {
            let name_len = r.read_u16()? as usize;
            if name_len == 0 {
                return Err(WireCodecError::EmptyHeaderName);
            }
            if name_len > MAX_RPC_HEADER_NAME_BYTES {
                return Err(WireCodecError::HeaderNameTooLong {
                    len: name_len,
                    max: MAX_RPC_HEADER_NAME_BYTES,
                });
            }
            let name_bytes = r.read_exact(name_len)?;
            if core::str::from_utf8(name_bytes).is_err() {
                return Err(WireCodecError::Codec(CodecError::InvalidUtf8));
            }
            let val_len = r.read_u16()? as usize;
            if val_len > MAX_RPC_HEADER_VALUE_BYTES {
                return Err(WireCodecError::HeaderValueTooLong {
                    len: val_len,
                    max: MAX_RPC_HEADER_VALUE_BYTES,
                });
            }
            let _ = r.read_exact(val_len)?;
        }
        let headers_len = r.pos() - headers_start;
        let headers_raw = &full[..headers_len];
        let body_offset = r.pos();
        let body = r.read_exact(body_len)?;
        r.finish()?;
        Ok(Self {
            call_id,
            proc_id,
            header_count,
            headers_raw,
            body,
            body_offset,
        })
    }
}

/// Zero-copy borrowed view of one decoded `RpcOp::Reply` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RpcReplyView<'a> {
    /// Client-assigned call correlation ID matching the originating `RpcOp::Call`.
    pub call_id: u32,
    /// HTTP-equivalent status code (`200`, `401`, `422`, `429`, etc.).
    pub http_status: u16,
    /// Semantic reply classification (`Ok`, `Domain`, `FormValidation`, or `Protocol`).
    pub kind: ReplyKind,
    /// `true` when the server signaled wildcard cache invalidation (`*`).
    pub invalidate_all: bool,
    tags_raw: &'a [u8],
    /// Encoded RPC reply payload slice.
    pub body: &'a [u8],
    /// Byte offset of `body` within the input slice (enables zero-copy `Bytes::slice`).
    pub body_offset: usize,
}

impl<'a> RpcReplyView<'a> {
    /// Returns the number of explicit invalidated [`Tag64`] entries carried in this reply.
    #[inline]
    pub const fn tag_count(&self) -> usize {
        self.tags_raw.len() / 8
    }

    /// Returns a zero-allocation iterator over the reply's invalidated [`Tag64`]s.
    #[inline]
    pub fn tags(&self) -> TagIter<'a> {
        TagIter::new(self.tags_raw)
    }

    /// Clears `out` and copies all invalidated tags from this reply into it.
    #[inline]
    pub fn copy_tags_into(&self, out: &mut Vec<Tag64>) {
        out.clear();
        out.extend(self.tags());
    }

    /// Extracts `call_id` from a raw `RpcOp::Reply` header without validating the body length,
    /// allowing client dispatchers to fail matching pending calls immediately on `BodyTooLarge`
    /// or malformed replies instead of hanging until timeout.
    pub fn peek_call_id(bytes: &[u8]) -> Option<u32> {
        let mut r = ByteReader::new(bytes);
        let raw_op = r.read_u8().ok()?;
        if RpcOp::from_repr(raw_op) != Some(RpcOp::Reply) {
            return None;
        }
        let _ = r.read_exact(3).ok()?;
        r.read_u32().ok()
    }

    /// Decodes a standalone `RpcOp::Reply` payload with zero heap allocations.
    pub fn decode(bytes: &'a [u8], max_body_bytes: usize) -> Result<Self, WireCodecError> {
        let mut r = ByteReader::new(bytes);
        let raw_op = r.read_u8()?;
        let op = RpcOp::from_repr(raw_op).ok_or(WireCodecError::UnknownRpcOp(raw_op))?;
        if op != RpcOp::Reply {
            return Err(WireCodecError::UnknownRpcOp(raw_op));
        }
        Self::decode_after_op(r, max_body_bytes)
    }

    pub(crate) fn decode_after_op(
        mut r: ByteReader<'a>,
        max_body_bytes: usize,
    ) -> Result<Self, WireCodecError> {
        let raw_kind = r.read_u8()?;
        let kind = ReplyKind::from_repr(raw_kind).ok_or(WireCodecError::UnknownReplyKind(raw_kind))?;
        let flags = r.read_u8()?;
        if (flags & RPC_REPLY_FLAG_HAS_MORE_CHUNKS) != 0 {
            return Err(WireCodecError::UnsupportedChunkedReply);
        }
        if (flags & !RPC_REPLY_KNOWN_FLAGS) != 0 {
            return Err(WireCodecError::UnsupportedFlags(flags));
        }
        let invalidate_all = (flags & RPC_REPLY_FLAG_INVALIDATE_ALL) != 0;
        let tag_count = r.read_u8()? as usize;
        if tag_count > MAX_RPC_REPLY_TAGS {
            return Err(WireCodecError::TooManyTags {
                count: tag_count,
                max: MAX_RPC_REPLY_TAGS,
            });
        }
        if invalidate_all && tag_count > 0 {
            return Err(WireCodecError::TagsWithInvalidateAll);
        }
        let call_id = r.read_u32()?;
        let http_status = r.read_u16()?;
        let reserved = r.read_u16()?;
        if reserved != 0 {
            return Err(WireCodecError::NonZeroReserved(reserved));
        }
        debug_assert_eq!(r.pos(), RPC_REPLY_HEADER_SIZE);

        let tags_raw = r.read_exact(tag_count * 8)?;
        let body_offset = r.pos();
        let body = r.remaining_slice();
        if body.len() > max_body_bytes {
            return Err(WireCodecError::BodyTooLarge {
                len: body.len(),
                max: max_body_bytes,
            });
        }
        Ok(Self {
            call_id,
            http_status,
            kind,
            invalidate_all,
            tags_raw,
            body,
            body_offset,
        })
    }
}

/// Zero-copy decoded message from `NvWireChannel::Rpc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcMessageView<'a> {
    /// Incoming procedure invocation.
    Call(RpcCallView<'a>),
    /// Procedure execution reply.
    Reply(RpcReplyView<'a>),
    /// Client cancellation notice for an in-flight call.
    Cancel {
        /// Identifier of the in-flight call to abort.
        call_id: u32,
    },
}

impl<'a> RpcMessageView<'a> {
    /// Decodes any `NvWireChannel::Rpc` message while enforcing `max_body_bytes`.
    pub fn decode(bytes: &'a [u8], max_body_bytes: usize) -> Result<Self, WireCodecError> {
        let mut r = ByteReader::new(bytes);
        let raw_op = r.read_u8()?;
        let op = RpcOp::from_repr(raw_op).ok_or(WireCodecError::UnknownRpcOp(raw_op))?;
        match op {
            RpcOp::Call => Ok(Self::Call(RpcCallView::decode_after_op(r, max_body_bytes)?)),
            RpcOp::Reply => Ok(Self::Reply(RpcReplyView::decode_after_op(
                r,
                max_body_bytes,
            )?)),
            RpcOp::Cancel => {
                let flags = r.read_u8()?;
                if flags != 0 {
                    return Err(WireCodecError::UnsupportedFlags(flags));
                }
                let reserved = r.read_u16()?;
                if reserved != 0 {
                    return Err(WireCodecError::NonZeroReserved(reserved));
                }
                let call_id = r.read_u32()?;
                r.finish()?;
                Ok(Self::Cancel { call_id })
            }
        }
    }
}

/// Encodes `RpcOp::Call` into `out` (clearing `out` first; zero allocations when `out` has capacity).
pub fn encode_rpc_call_into(
    call_id: u32,
    proc_id: ProcId,
    headers: &[(&str, &[u8])],
    body: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    if headers.len() > MAX_RPC_CALL_HEADERS {
        return Err(WireCodecError::TooManyHeaders {
            count: headers.len(),
            max: MAX_RPC_CALL_HEADERS,
        });
    }
    let body_len = u32::try_from(body.len()).map_err(|_| WireCodecError::BodyTooLarge {
        len: body.len(),
        max: u32::MAX as usize,
    })?;
    let mut headers_bytes = 0usize;
    for &(name, val) in headers {
        if name.is_empty() {
            return Err(WireCodecError::EmptyHeaderName);
        }
        if name.len() > MAX_RPC_HEADER_NAME_BYTES {
            return Err(WireCodecError::HeaderNameTooLong {
                len: name.len(),
                max: MAX_RPC_HEADER_NAME_BYTES,
            });
        }
        if val.len() > MAX_RPC_HEADER_VALUE_BYTES {
            return Err(WireCodecError::HeaderValueTooLong {
                len: val.len(),
                max: MAX_RPC_HEADER_VALUE_BYTES,
            });
        }
        headers_bytes += 4 + name.len() + val.len();
    }

    out.clear();
    ByteWriter::with_buf(out, |w| {
        w.reserve(RPC_CALL_HEADER_SIZE + headers_bytes + body.len());
        w.write_u8(RpcOp::Call as u8);
        w.write_u8(0);
        w.write_u8(headers.len() as u8);
        w.write_u8(0);
        w.write_u32(call_id);
        w.write_u64(proc_id.raw());
        w.write_u32(body_len);
        for &(name, val) in headers {
            w.write_u16(name.len() as u16);
            w.write_raw(name.as_bytes());
            w.write_u16(val.len() as u16);
            w.write_raw(val);
        }
        w.write_raw(body);
    });
    Ok(())
}

/// Encodes `RpcOp::Reply` into `out` (clearing `out` first; zero allocations when `out` has capacity).
pub fn encode_rpc_reply_into(
    call_id: u32,
    http_status: u16,
    kind: ReplyKind,
    tags: &[Tag64],
    invalidate_all: bool,
    body: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    let eff_all = invalidate_all || tags.len() > MAX_RPC_REPLY_TAGS;
    let eff_tags: &[Tag64] = if eff_all { &[] } else { tags };
    let flags = if eff_all {
        RPC_REPLY_FLAG_INVALIDATE_ALL
    } else {
        0
    };
    out.clear();
    ByteWriter::with_buf(out, |w| {
        w.reserve(RPC_REPLY_HEADER_SIZE + eff_tags.len() * 8 + body.len());
        w.write_u8(RpcOp::Reply as u8);
        w.write_u8(kind as u8);
        w.write_u8(flags);
        w.write_u8(eff_tags.len() as u8);
        w.write_u32(call_id);
        w.write_u16(http_status);
        w.write_u16(0);
        for &tag in eff_tags {
            w.write_u64(tag.raw());
        }
        w.write_raw(body);
    });
    Ok(())
}

/// Encodes an exact 8-byte `RpcOp::Cancel` payload on the stack (zero heap allocation).
#[inline]
pub fn encode_rpc_cancel(call_id: u32) -> [u8; RPC_CANCEL_SIZE] {
    write_fixed::<RPC_CANCEL_SIZE>(|w| {
        w.put_u8(RpcOp::Cancel as u8)?;
        w.put_u8(0)?;
        w.put_u16(0)?;
        w.put_u32(call_id)
    })
}

/// Encodes `RpcOp::Cancel` into `out` (clearing `out` first).
#[inline]
pub fn encode_rpc_cancel_into(call_id: u32, out: &mut Vec<u8>) {
    out.clear();
    out.extend_from_slice(&encode_rpc_cancel(call_id));
}
