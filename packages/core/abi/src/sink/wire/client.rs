//! Generic zero-waste `ByteTransport` client core ([`WireClientCore`]) and wire dispatcher
//! encode/decode helpers lifted out of generated `pub mod wire` modules.

use nativeview_codec::{
    call_sync_decode_with_schema, try_with_stack_writer, try_write_fixed, with_stack_writer,
    ByteSink, ByteTransport, CodecError, NvDecode, SliceWriter, StackWriter, TransportDoneFn,
    TransportError,
};

use super::super::batch::{
    BatchError, NV_DIRECT_BATCH_NO_OP_INDEX, NV_DIRECT_METHOD_SUBMIT_BATCH,
};
use super::super::batch::call::{decode_wire_batch_reply, write_wire_batch_err};
use super::super::batch::replies::BatchReplyTable;
use super::super::direct::NvModStatus;

/// Generic core of every generated `wire::Wire<Name>Client<T>`.
pub struct WireClientCore<T: ByteTransport, const SERVICE_ID: u32, const SCHEMA_HASH: u64 = 0> {
    transport: T,
}

impl<T: ByteTransport, const SERVICE_ID: u32, const SCHEMA_HASH: u64>
    WireClientCore<T, SERVICE_ID, SCHEMA_HASH>
{
    /// Wraps `transport` in a wire client bound to `SERVICE_ID`.
    #[must_use]
    #[inline]
    pub const fn new(transport: T) -> Self {
        Self { transport }
    }

    /// Borrows the underlying [`ByteTransport`].
    #[must_use]
    #[inline]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Consumes this client and returns the underlying [`ByteTransport`].
    #[must_use]
    #[inline]
    pub fn into_inner(self) -> T {
        self.transport
    }

    /// Cancels an in-flight async request identified by `request_id`.
    #[inline]
    pub fn cancel_async(&self, request_id: u64) {
        self.transport.cancel_async(request_id);
    }

    /// Sync call passing a borrowed request slice (`Empty` / `RawStr` / `RawBytes`).
    #[inline]
    pub fn call_sync_bytes<R, E>(
        &self,
        method_id: u32,
        req: &[u8],
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError>,
        map_err: impl FnOnce(TransportError) -> E,
    ) -> Result<R, E> {
        call_sync_decode_with_schema(&self.transport, SERVICE_ID, SCHEMA_HASH, method_id, req, decode)
            .map_err(map_err)
    }

    /// Sync call encoding a fixed-size request (`FixedScalar` / `FixedStruct`) on the stack.
    #[inline]
    pub fn call_sync_fixed<const N: usize, R, E>(
        &self,
        method_id: u32,
        encode: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError>,
        map_err: impl FnOnce(TransportError) -> E,
    ) -> Result<R, E> {
        let res = match try_write_fixed::<N>(encode) {
            Ok(arr) => call_sync_decode_with_schema(
                &self.transport,
                SERVICE_ID,
                SCHEMA_HASH,
                method_id,
                &arr,
                decode,
            ),
            Err(ce) => Err(TransportError::Codec(ce)),
        };
        res.map_err(map_err)
    }

    /// Sync call encoding `Option<&[u8]>` (`OptRawStr` / `OptRawBytes`) stack-first.
    #[inline]
    pub fn call_sync_opt_bytes<R, E>(
        &self,
        method_id: u32,
        opt: Option<&[u8]>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError>,
        map_err: impl FnOnce(TransportError) -> E,
    ) -> Result<R, E> {
        let res = match opt {
            None => call_sync_decode_with_schema(
                &self.transport,
                SERVICE_ID,
                SCHEMA_HASH,
                method_id,
                &[0u8],
                decode,
            ),
            Some(bytes) => try_with_stack_writer::<512, _, TransportError>(
                |w| {
                    w.put_u8(1)?;
                    w.put_raw(bytes)
                },
                |buf| {
                    call_sync_decode_with_schema(
                        &self.transport,
                        SERVICE_ID,
                        SCHEMA_HASH,
                        method_id,
                        buf,
                        decode,
                    )
                },
            ),
        };
        res.map_err(map_err)
    }

    /// Sync call encoding a multi-field positional request via `StackWriter::<512>`.
    #[inline]
    pub fn call_sync_encoded<R, E>(
        &self,
        method_id: u32,
        encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError>,
        map_err: impl FnOnce(TransportError) -> E,
    ) -> Result<R, E> {
        try_with_stack_writer::<512, _, TransportError>(encode, |buf| {
            call_sync_decode_with_schema(
                &self.transport,
                SERVICE_ID,
                SCHEMA_HASH,
                method_id,
                buf,
                decode,
            )
        })
        .map_err(map_err)
    }

    #[inline]
    fn send_async_slice<R: 'static, E: 'static>(
        &self,
        method_id: u32,
        req: &[u8],
        on_done: Box<dyn FnOnce(Result<R, E>) + Send>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError> + Send + 'static,
        map_err: impl FnOnce(TransportError) -> E + Send + 'static,
    ) -> Option<u64> {
        let cb: TransportDoneFn = Box::new(move |r| {
            on_done(r.and_then(decode).map_err(map_err));
        });
        self.transport
            .call_async_cancellable_with_schema(SERVICE_ID, SCHEMA_HASH, method_id, req, cb)
    }

    /// Async call passing a borrowed request slice (`Empty` / `RawStr` / `RawBytes`).
    #[inline]
    pub fn call_async_bytes<R: 'static, E: 'static>(
        &self,
        method_id: u32,
        req: &[u8],
        on_done: Box<dyn FnOnce(Result<R, E>) + Send>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError> + Send + 'static,
        map_err: impl FnOnce(TransportError) -> E + Send + 'static,
    ) -> Option<u64> {
        self.send_async_slice(method_id, req, on_done, decode, map_err)
    }

    /// Async call encoding a fixed-size request (`FixedScalar` / `FixedStruct`) on the stack.
    #[inline]
    pub fn call_async_fixed<const N: usize, R: 'static, E: 'static>(
        &self,
        method_id: u32,
        encode: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
        on_done: Box<dyn FnOnce(Result<R, E>) + Send>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError> + Send + 'static,
        map_err: impl FnOnce(TransportError) -> E + Send + 'static,
    ) -> Option<u64> {
        match try_write_fixed::<N>(encode) {
            Ok(arr) => self.send_async_slice(method_id, &arr, on_done, decode, map_err),
            Err(ce) => {
                on_done(Err(map_err(TransportError::Codec(ce))));
                None
            }
        }
    }

    /// Async call encoding `Option<&[u8]>` (`OptRawStr` / `OptRawBytes`) stack-first.
    #[inline]
    pub fn call_async_opt_bytes<R: 'static, E: 'static>(
        &self,
        method_id: u32,
        opt: Option<&[u8]>,
        on_done: Box<dyn FnOnce(Result<R, E>) + Send>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError> + Send + 'static,
        map_err: impl FnOnce(TransportError) -> E + Send + 'static,
    ) -> Option<u64> {
        match opt {
            None => self.send_async_slice(method_id, &[0u8], on_done, decode, map_err),
            Some(bytes) => self.call_async_encoded(
                method_id,
                |w| {
                    w.put_u8(1)?;
                    w.put_raw(bytes)
                },
                on_done,
                decode,
                map_err,
            ),
        }
    }

    /// Async call encoding a multi-field positional request via `StackWriter::<512>`.
    #[inline]
    pub fn call_async_encoded<R: 'static, E: 'static>(
        &self,
        method_id: u32,
        encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
        on_done: Box<dyn FnOnce(Result<R, E>) + Send>,
        decode: impl FnOnce(&[u8]) -> Result<R, TransportError> + Send + 'static,
        map_err: impl FnOnce(TransportError) -> E + Send + 'static,
    ) -> Option<u64> {
        let mut stack = [0u8; 512];
        let mut writer = StackWriter::new(&mut stack);
        if let Err(ce) = encode(&mut writer) {
            on_done(Err(map_err(TransportError::Codec(ce))));
            return None;
        }
        self.send_async_slice(method_id, writer.as_slice(), on_done, decode, map_err)
    }

    /// Submits raw `#[batchable]` command-buffer bytes over `ByteTransport` and delivers the raw
    /// ok reply bytes to `on_ok`.
    #[inline]
    pub fn call_sync_batch<R, E>(
        &self,
        cmds: &[u8],
        has_string_err: bool,
        map_op_err: impl FnOnce(i32, Option<String>) -> Option<E>,
        on_ok: impl FnOnce(&[u8]) -> Result<R, BatchError<E>>,
    ) -> Result<R, BatchError<E>> {
        match call_sync_decode_with_schema(
            &self.transport,
            SERVICE_ID,
            SCHEMA_HASH,
            NV_DIRECT_METHOD_SUBMIT_BATCH,
            cmds,
            move |reply| {
                Ok(decode_wire_batch_reply(
                    reply,
                    has_string_err,
                    map_op_err,
                    on_ok,
                ))
            },
        ) {
            Ok(inner) => inner,
            Err(te) => Err(BatchError::protocol(NvModStatus::from(te))),
        }
    }

    /// Submits a reply-bearing command buffer and passes its validated [`BatchReplyTable`] to `read`.
    #[inline]
    pub fn submit_batch_with<R, E>(
        &self,
        cmds: Result<&[u8], NvModStatus>,
        batch_gen: u32,
        expected_replies: u32,
        has_string_err: bool,
        map_op_err: impl FnOnce(i32, Option<String>) -> Option<E>,
        read: impl FnOnce(BatchReplyTable<'_>) -> Result<R, BatchError<E>>,
    ) -> Result<R, BatchError<E>> {
        let cmds = cmds.map_err(BatchError::protocol)?;
        if cmds.is_empty() {
            return read(BatchReplyTable::empty(batch_gen));
        }
        self.call_sync_batch(cmds, has_string_err, map_op_err, |ok_bytes| {
            let tbl = BatchReplyTable::parse(ok_bytes, batch_gen, expected_replies)
                .map_err(BatchError::protocol)?;
            read(tbl)
        })
    }

    /// Submits a void-only command buffer over `ByteTransport`.
    #[inline]
    pub fn submit_batch_void<E>(
        &self,
        cmds: Result<&[u8], NvModStatus>,
        has_string_err: bool,
        map_op_err: impl FnOnce(i32, Option<String>) -> Option<E>,
    ) -> Result<(), BatchError<E>> {
        let cmds = cmds.map_err(BatchError::protocol)?;
        if cmds.is_empty() {
            return Ok(());
        }
        self.call_sync_batch(cmds, has_string_err, map_op_err, |ok_bytes| {
            if ok_bytes.is_empty() {
                Ok(())
            } else {
                Err(BatchError::protocol(NvModStatus::Codec))
            }
        })
    }
}

// ============================================================================
// Wire payload decode/reply & async/batch dispatch helpers
// ============================================================================

/// Maps a [`TransportError`] into a human-readable `String` error channel.
#[inline]
pub fn wire_map_transport_err_string(e: TransportError) -> String {
    match e {
        TransportError::Internal(m) | TransportError::Invalid(m) | TransportError::Io(m) => m,
        other => other.to_string(),
    }
}

/// Validates that a wire slice is empty (`WirePayloadShape::Empty`).
#[inline]
pub fn wire_decode_empty(slice: &[u8]) -> Result<(), TransportError> {
    if slice.is_empty() {
        Ok(())
    } else {
        Err(TransportError::Codec(CodecError::TrailingBytes(slice.len())))
    }
}

/// Decodes a raw UTF-8 wire slice (`WirePayloadShape::RawStr`).
#[inline]
pub fn wire_decode_raw_str(slice: &[u8]) -> Result<String, TransportError> {
    core::str::from_utf8(slice)
        .map(String::from)
        .map_err(|_| TransportError::Codec(CodecError::InvalidUtf8))
}

/// Decodes an optional raw byte slice (`WirePayloadShape::OptRawBytes`).
#[inline]
pub fn wire_decode_opt_raw_bytes(slice: &[u8]) -> Result<Option<Vec<u8>>, TransportError> {
    super::bridge::decode_opt_raw_bytes_ref(slice)
        .map(|opt| opt.map(<[u8]>::to_vec))
        .map_err(TransportError::Codec)
}

/// Decodes one `T: NvDecode` consuming the entire slice.
#[inline]
pub fn wire_decode_exact<T: NvDecode>(slice: &[u8]) -> Result<T, TransportError> {
    T::decode_exact(slice).map_err(TransportError::Codec)
}

/// Encodes `Option<&[u8]>` (`OptRawStr` / `OptRawBytes`) into `on_reply` stack-first.
#[inline]
pub fn wire_reply_opt_bytes(
    opt: Option<&[u8]>,
    on_reply: impl FnOnce(&[u8]),
) -> Result<(), TransportError> {
    match opt {
        None => {
            on_reply(&[0u8]);
            Ok(())
        }
        Some(bytes) => {
            with_stack_writer::<512, _>(
                |w| {
                    w.put_u8(1)?;
                    w.put_raw(bytes)
                },
                on_reply,
            )?;
            Ok(())
        }
    }
}

/// Encodes a fixed-size reply on the stack and invokes `on_reply`.
#[inline]
pub fn wire_reply_fixed<const N: usize>(
    encode: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
    on_reply: impl FnOnce(&[u8]),
) -> Result<(), TransportError> {
    let buf = try_write_fixed::<N>(encode)?;
    on_reply(&buf);
    Ok(())
}

/// Encodes a general positional reply stack-first (`512 B`) and invokes `on_reply`.
#[inline]
pub fn wire_reply_encoded(
    encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
    on_reply: impl FnOnce(&[u8]),
) -> Result<(), TransportError> {
    with_stack_writer::<512, _>(encode, on_reply)?;
    Ok(())
}

/// Completes a wire async dispatch returning `Result<(), E>`.
#[inline]
pub fn wire_dispatch_async_void<E>(
    res: Result<(), E>,
    on_done: TransportDoneFn,
    map_err: impl FnOnce(E) -> TransportError,
) {
    match res {
        Ok(()) => on_done(Ok(&[])),
        Err(e) => on_done(Err(map_err(e))),
    }
}

/// Completes a wire async dispatch returning `Result<T: AsRef<[u8]>, E>` (`RawStr` / `RawBytes`).
#[inline]
pub fn wire_dispatch_async_raw<T: AsRef<[u8]>, E>(
    res: Result<T, E>,
    on_done: TransportDoneFn,
    map_err: impl FnOnce(E) -> TransportError,
) {
    match res {
        Ok(v) => on_done(Ok(v.as_ref())),
        Err(e) => on_done(Err(map_err(e))),
    }
}

/// Completes a wire async dispatch returning `Result<Option<T: AsRef<[u8]>>, E>` (`OptRawStr` / `OptRawBytes`).
#[inline]
pub fn wire_dispatch_async_opt_raw<T: AsRef<[u8]>, E>(
    res: Result<Option<T>, E>,
    on_done: TransportDoneFn,
    map_err: impl FnOnce(E) -> TransportError,
) {
    match res {
        Ok(None) => on_done(Ok(&[0u8])),
        Ok(Some(v)) => wire_dispatch_async_reply(
            Ok::<_, E>(v),
            on_done,
            map_err,
            |v, w| {
                w.put_u8(1)?;
                w.put_raw(v.as_ref())
            },
        ),
        Err(e) => on_done(Err(map_err(e))),
    }
}

/// Completes a wire async dispatch by encoding `Ok(val)` via `StackWriter::<512>` into `on_done`
/// (ensuring `on_done` is invoked exactly once even on encode error).
#[inline]
pub fn wire_dispatch_async_reply<T, E>(
    res: Result<T, E>,
    on_done: TransportDoneFn,
    map_err: impl FnOnce(E) -> TransportError,
    encode: impl FnOnce(T, &mut StackWriter<'_>) -> Result<(), CodecError>,
) {
    match res {
        Ok(val) => {
            let mut done = Some(on_done);
            let enc = with_stack_writer::<512, _>(
                |w| encode(val, w),
                |b| {
                    if let Some(f) = done.take() {
                        f(Ok(b));
                    }
                },
            );
            if let Err(ce) = enc
                && let Some(f) = done.take()
            {
                f(Err(TransportError::Codec(ce)));
            }
        }
        Err(e) => on_done(Err(map_err(e))),
    }
}

#[inline]
fn write_batch_err_frame<E>(
    err: BatchError<E>,
    encode_op_err: impl FnOnce(&E) -> (i32, Option<&str>),
    on_reply: impl FnOnce(&[u8]),
) -> Result<(), TransportError> {
    match err {
        BatchError::Protocol { op_index, status } => write_wire_batch_err(
            op_index.unwrap_or(NV_DIRECT_BATCH_NO_OP_INDEX),
            status.as_i32(),
            None,
            on_reply,
        ),
        BatchError::Op { index, error } => {
            let (code, msg) = encode_op_err(&error);
            write_wire_batch_err(index, code, msg, on_reply)
        }
        BatchError::WrongBatch => write_wire_batch_err(
            NV_DIRECT_BATCH_NO_OP_INDEX,
            NvModStatus::Codec.as_i32(),
            None,
            on_reply,
        ),
    }
}

/// Dispatches a reply-bearing `NV_DIRECT_METHOD_SUBMIT_BATCH` wire frame (`[0, replies...]` vs `[1, ...]`).
#[inline]
pub fn wire_dispatch_batch_replies<E>(
    on_reply: impl FnOnce(&[u8]),
    exec: impl FnOnce(&mut dyn FnMut(&[u8])) -> Result<(), BatchError<E>>,
    encode_op_err: impl FnOnce(&E) -> (i32, Option<&str>),
) -> Result<(), TransportError> {
    let mut on_reply = Some(on_reply);
    let mut replied = false;
    let mut wire_err: Option<CodecError> = None;
    let mut reply_cb = |replies: &[u8]| {
        if !replied
            && let Some(f) = on_reply.take()
        {
            replied = true;
            if replies.is_empty() {
                f(&[0u8]);
            } else if let Err(ce) = with_stack_writer::<512, _>(
                |w| {
                    w.put_u8(0u8)?;
                    w.put_raw(replies)
                },
                f,
            ) {
                wire_err = Some(ce);
            }
        }
    };
    match exec(&mut reply_cb) {
        Ok(()) => {
            if let Some(ce) = wire_err {
                return Err(TransportError::Codec(ce));
            }
            if !replied
                && let Some(f) = on_reply.take()
            {
                f(&[0u8]);
            }
            Ok(())
        }
        Err(be) => {
            if let Some(ce) = wire_err {
                return Err(TransportError::Codec(ce));
            }
            let Some(f) = on_reply.take() else {
                return Err(TransportError::Codec(CodecError::BadVersion(0)));
            };
            write_batch_err_frame(be, encode_op_err, f)
        }
    }
}

/// Dispatches a void-only `NV_DIRECT_METHOD_SUBMIT_BATCH` wire frame (`[0]` vs `[1, ...]`).
#[inline]
pub fn wire_dispatch_batch_void<E>(
    on_reply: impl FnOnce(&[u8]),
    res: Result<(), BatchError<E>>,
    encode_op_err: impl FnOnce(&E) -> (i32, Option<&str>),
) -> Result<(), TransportError> {
    match res {
        Ok(()) => {
            on_reply(&[0u8]);
            Ok(())
        }
        Err(be) => write_batch_err_frame(be, encode_op_err, on_reply),
    }
}
