//! Delta 2.1 / Patch D.1 Direct-FFI and `ByteTransport` batch call & callee execution helpers.

use core::cell::Cell;
use core::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

use nve_codec::{ByteReader, ByteSink, StackWriter, TransportError, DEFAULT_MAX_BYTES};

use super::{BatchError, NVE_DIRECT_BATCH_MAX_BYTES, NVE_DIRECT_BATCH_NO_OP_INDEX};
use super::replies::BatchReplyTable;
use super::super::direct::NveModStatus;
use super::super::{invoke_bytes_sink, sink_bytes, with_bytes_sink_once, NveBytesSink};

thread_local! {
    static ACTIVE_BATCH_OP: Cell<u32> = const { Cell::new(NVE_DIRECT_BATCH_NO_OP_INDEX) };
}

/// Updates the current thread's active batch op index so mid-batch panics report exact `op_index`.
#[inline]
pub fn set_current_batch_op(op_index: u32) {
    let _ = ACTIVE_BATCH_OP.try_with(|cell| cell.set(op_index));
}

struct ActiveBatchOpReset(u32);

impl Drop for ActiveBatchOpReset {
    #[inline]
    fn drop(&mut self) {
        let _ = ACTIVE_BATCH_OP.try_with(|cell| cell.set(self.0));
    }
}

/// Safely executes a C-ABI `submit_batch` callee entrypoint enforcing Patch C.2 & Patch D.1:
/// 1. Rejects non-null unaligned `out_failed_op` before touching memory.
/// 2. Rejects invalid handle (`!handle_valid`) with `NullHandle` and missing `on_ok` (when
///    `require_on_ok`) with `InvalidArg` before running any op.
/// 3. Tracks `ACTIVE_BATCH_OP` outside `catch_unwind` (nested-safe) so panics at op `k` report `k`.
/// 4. Drops the `cmds: &[u8]` borrow completely BEFORE writing `out_failed_op` once at exit.
///
/// # Safety
/// - When `out_failed_op` is non-null and aligned, it must be valid for a `u32` write.
/// - `(cmds_ptr, cmds_len)` must satisfy [`sink_bytes`] preconditions when valid.
#[inline]
pub unsafe fn run_direct_batch_ffi(
    handle_valid: bool,
    cmds_ptr: *const u8,
    cmds_len: usize,
    out_failed_op: *mut u32,
    require_on_ok: bool,
    on_ok: Option<NveBytesSink>,
    f: impl FnOnce(&[u8]) -> i32,
) -> i32 {
    if !out_failed_op.is_null() && !out_failed_op.is_aligned() {
        return NveModStatus::InvalidArg.as_i32();
    }
    if !handle_valid {
        if !out_failed_op.is_null() {
            // SAFETY: Non-null, verified aligned above, and no `cmds` slice borrow exists yet.
            unsafe { out_failed_op.write(NVE_DIRECT_BATCH_NO_OP_INDEX) };
        }
        return NveModStatus::NullHandle.as_i32();
    }
    if require_on_ok && on_ok.is_none() {
        if !out_failed_op.is_null() {
            // SAFETY: Non-null, verified aligned above, and no `cmds` slice borrow exists yet.
            unsafe { out_failed_op.write(NVE_DIRECT_BATCH_NO_OP_INDEX) };
        }
        return NveModStatus::InvalidArg.as_i32();
    }
    let prev_op = ACTIVE_BATCH_OP
        .try_with(|c| c.replace(NVE_DIRECT_BATCH_NO_OP_INDEX))
        .unwrap_or(NVE_DIRECT_BATCH_NO_OP_INDEX);
    let _reset = ActiveBatchOpReset(prev_op);

    let status = match catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Forwarded caller contract for `(cmds_ptr, cmds_len)`.
        let Some(cmds) = (unsafe { sink_bytes(cmds_ptr, cmds_len) }) else {
            return NveModStatus::InvalidArg.as_i32();
        };
        if cmds.len() > NVE_DIRECT_BATCH_MAX_BYTES {
            return NveModStatus::Codec.as_i32();
        }
        f(cmds)
    })) {
        Ok(rc) => rc,
        Err(_) => NveModStatus::InternalError.as_i32(),
    };
    let failed_op = if status == NveModStatus::Ok.as_i32() {
        NVE_DIRECT_BATCH_NO_OP_INDEX
    } else {
        ACTIVE_BATCH_OP
            .try_with(Cell::get)
            .unwrap_or(NVE_DIRECT_BATCH_NO_OP_INDEX)
    };
    // `cmds: &[u8]` ended inside `catch_unwind` before writing `out_failed_op`.
    if !out_failed_op.is_null() {
        // SAFETY: Non-null, aligned, and no live shared borrow of `cmds` remains.
        unsafe { out_failed_op.write(failed_op) };
    }
    status
}

#[inline]
fn decode_batch_status<E>(
    status: i32,
    failed_op: u32,
    map_op_err: impl FnOnce(i32) -> Option<E>,
) -> BatchError<E> {
    let op_index = (failed_op != NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(failed_op);
    if let Some(index) = op_index
        && let Some(error) = map_op_err(status)
    {
        return BatchError::Op { index, error };
    }
    BatchError::Protocol {
        op_index,
        status: NveModStatus::from_i32(status).or_codec_err(),
    }
}

/// Invokes a void-only `submit_batch` C-ABI slot (`NveModStatus` or custom error enum).
#[inline]
pub fn direct_call_batch_void<E>(
    call: impl FnOnce(*mut u32) -> i32,
    map_op_err: impl FnOnce(i32) -> Option<E>,
) -> Result<(), BatchError<E>> {
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    let status = call(&mut failed_op);
    if status == NveModStatus::Ok.as_i32() {
        return Ok(());
    }
    if status < 0 {
        return Err(decode_batch_status(status, failed_op, map_op_err));
    }
    Err(BatchError::protocol(NveModStatus::Codec))
}

/// Invokes a void-only `submit_batch` C-ABI slot whose error channel is `String`.
#[inline]
pub fn direct_call_batch_void_string_err(
    call: impl FnOnce(*mut u32, NveBytesSink, *mut c_void) -> i32,
) -> Result<(), BatchError<String>> {
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    let mut err_msg: Option<String> = None;
    let status = match with_bytes_sink_once(
        |err_bytes| {
            err_msg = Some(String::from_utf8_lossy(err_bytes).into_owned());
        },
        |err_cb, err_ctx| call(&mut failed_op, err_cb, err_ctx),
    ) {
        Ok(st) => st,
        Err(_) => return Err(BatchError::protocol(NveModStatus::Codec)),
    };
    if status == NveModStatus::Ok.as_i32() {
        return if err_msg.is_none() {
            Ok(())
        } else {
            Err(BatchError::protocol(NveModStatus::Codec))
        };
    }
    if status < 0 {
        let op_index = (failed_op != NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(failed_op);
        if let (Some(index), Some(error)) = (op_index, err_msg) {
            return Err(BatchError::Op { index, error });
        }
        return Err(BatchError::Protocol {
            op_index,
            status: NveModStatus::from_i32(status).or_codec_err(),
        });
    }
    Err(BatchError::protocol(NveModStatus::Codec))
}

/// Invokes a value-returning `submit_batch` C-ABI slot enforcing the full Delta 2.1 / Patch C.2
/// `on_ok` contract (`on_ok` called exact once on `Ok`, 0 times on `< 0`, `expected_replies` match).
#[inline]
pub fn direct_call_batch_replies<R, E>(
    batch_gen: u32,
    expected_replies: u32,
    call: impl FnOnce(*mut u32, NveBytesSink, *mut c_void) -> i32,
    map_op_err: impl FnOnce(i32) -> Option<E>,
    consume: impl FnOnce(BatchReplyTable<'_>) -> Result<R, BatchError<E>>,
) -> Result<R, BatchError<E>> {
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    let mut consume = Some(consume);
    let mut decoded: Option<Result<R, BatchError<E>>> = None;
    let status = match with_bytes_sink_once(
        |ok_bytes| {
            if let Some(f) = consume.take() {
                decoded = Some(
                    match BatchReplyTable::parse(ok_bytes, batch_gen, expected_replies) {
                        Ok(table) => f(table),
                        Err(st) => Err(BatchError::protocol(st)),
                    },
                );
            }
        },
        |ok_cb, ok_ctx| call(&mut failed_op, ok_cb, ok_ctx),
    ) {
        Ok(st) => st,
        Err(_) => return Err(BatchError::protocol(NveModStatus::Codec)),
    };
    if status < 0 {
        if decoded.is_some() {
            return Err(BatchError::protocol(NveModStatus::Codec));
        }
        return Err(decode_batch_status(status, failed_op, map_op_err));
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(BatchError::protocol(NveModStatus::Codec));
    }
    match decoded {
        Some(res) => res,
        None => Err(BatchError::protocol(NveModStatus::Codec)),
    }
}

/// Invokes a value-returning `submit_batch` C-ABI slot whose error channel is `String`.
#[inline]
pub fn direct_call_batch_replies_string_err<R>(
    batch_gen: u32,
    expected_replies: u32,
    call: impl FnOnce(*mut u32, NveBytesSink, *mut c_void, NveBytesSink, *mut c_void) -> i32,
    consume: impl FnOnce(BatchReplyTable<'_>) -> Result<R, BatchError<String>>,
) -> Result<R, BatchError<String>> {
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    let mut consume = Some(consume);
    let mut decoded: Option<Result<R, BatchError<String>>> = None;
    let mut err_msg: Option<String> = None;
    let outer = with_bytes_sink_once(
        |ok_bytes| {
            if let Some(f) = consume.take() {
                decoded = Some(
                    match BatchReplyTable::parse(ok_bytes, batch_gen, expected_replies) {
                        Ok(table) => f(table),
                        Err(st) => Err(BatchError::protocol(st)),
                    },
                );
            }
        },
        |ok_cb, ok_ctx| {
            with_bytes_sink_once(
                |err_bytes| {
                    err_msg = Some(String::from_utf8_lossy(err_bytes).into_owned());
                },
                |err_cb, err_ctx| call(&mut failed_op, ok_cb, ok_ctx, err_cb, err_ctx),
            )
        },
    );
    let status = match outer {
        Ok(Ok(st)) => st,
        Ok(Err(_)) | Err(_) => return Err(BatchError::protocol(NveModStatus::Codec)),
    };
    if status < 0 {
        if decoded.is_some() {
            return Err(BatchError::protocol(NveModStatus::Codec));
        }
        let op_index = (failed_op != NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(failed_op);
        if let (Some(index), Some(error)) = (op_index, err_msg) {
            return Err(BatchError::Op { index, error });
        }
        return Err(BatchError::Protocol {
            op_index,
            status: NveModStatus::from_i32(status).or_codec_err(),
        });
    }
    if status != NveModStatus::Ok.as_i32() || err_msg.is_some() {
        return Err(BatchError::protocol(NveModStatus::Codec));
    }
    match decoded {
        Some(res) => res,
        None => Err(BatchError::protocol(NveModStatus::Codec)),
    }
}

/// Encodes a `ByteTransport` batch failure frame (`[1u8, failed_op: u32, status: i32]` + optional
/// `[len: u32, utf8...]` when `err_str` is `Some`) on the stack with zero allocations for small messages.
#[inline]
pub fn write_wire_batch_err(
    failed_op: u32,
    status: i32,
    err_str: Option<&str>,
    on_reply: impl FnOnce(&[u8]),
) -> Result<(), TransportError> {
    nve_codec::with_stack_writer::<256, _>(
        |w| {
            w.put_u8(1u8)?;
            w.put_u32(failed_op)?;
            w.put_i32(status)?;
            if let Some(msg) = err_str {
                w.put_str_max(msg, DEFAULT_MAX_BYTES)?;
            }
            Ok(())
        },
        on_reply,
    )?;
    Ok(())
}

/// Decodes a `ByteTransport` batch reply frame `[0u8, replies...]` vs `[1u8, failed_op, status, ...]`.
#[inline]
pub fn decode_wire_batch_reply<R, E>(
    reply: &[u8],
    has_string_err: bool,
    map_op_err: impl FnOnce(i32, Option<String>) -> Option<E>,
    on_ok: impl FnOnce(&[u8]) -> Result<R, BatchError<E>>,
) -> Result<R, BatchError<E>> {
    let Some((&tag, rest)) = reply.split_first() else {
        return Err(BatchError::protocol(NveModStatus::Codec));
    };
    match tag {
        0 => on_ok(rest),
        1 => {
            let mut r = ByteReader::new(rest);
            let Ok(failed_op) = r.read_u32() else {
                return Err(BatchError::protocol(NveModStatus::Codec));
            };
            let Ok(status) = r.read_i32() else {
                return Err(BatchError::protocol(NveModStatus::Codec));
            };
            let err_msg = if has_string_err && r.remaining() > 0 {
                match r.read_string(DEFAULT_MAX_BYTES) {
                    Ok(s) => Some(s),
                    Err(_) => return Err(BatchError::protocol(NveModStatus::Codec)),
                }
            } else {
                None
            };
            if r.finish().is_err() || status >= 0 {
                return Err(BatchError::protocol(NveModStatus::Codec));
            }
            let op_index = (failed_op != NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(failed_op);
            if let Some(index) = op_index
                && let Some(error) = map_op_err(status, err_msg)
            {
                return Err(BatchError::Op { index, error });
            }
            Err(BatchError::Protocol {
                op_index,
                status: NveModStatus::from_i32(status).or_codec_err(),
            })
        }
        _ => Err(BatchError::protocol(NveModStatus::Codec)),
    }
}

/// Converts a callee [`BatchError`] into a C-ABI `submit_batch` status code, updating
/// `ACTIVE_BATCH_OP` and delivering optional `on_err` UTF-8 bytes when `on_op_err` returns `Some`.
///
/// # Safety
/// When `on_err` is `Some`, `(on_err, err_ctx)` must satisfy the [`NveBytesSink`] C ABI contract.
#[inline]
pub unsafe fn batch_err_to_ffi_status<E>(
    err: BatchError<E>,
    on_err: Option<NveBytesSink>,
    err_ctx: *mut c_void,
    map_op_err: impl FnOnce(E) -> (i32, Option<String>),
) -> i32 {
    match err {
        BatchError::Protocol { op_index, status } => {
            set_current_batch_op(op_index.unwrap_or(NVE_DIRECT_BATCH_NO_OP_INDEX));
            status.as_i32()
        }
        BatchError::Op { index, error } => {
            set_current_batch_op(index);
            let (code, msg) = map_op_err(error);
            if let Some(m) = msg {
                // SAFETY: Forwarded caller contract.
                let _ = unsafe { invoke_bytes_sink(on_err, err_ctx, m.as_bytes()) };
            }
            code
        }
        BatchError::WrongBatch => {
            set_current_batch_op(NVE_DIRECT_BATCH_NO_OP_INDEX);
            NveModStatus::Codec.as_i32()
        }
    }
}

/// Runs a reply-bearing callee `execute_batch` closure and delivers its single reply slice to
/// `on_ok`, returning the C-ABI status code.
///
/// # Safety
/// `(on_ok, ok_ctx)` and `(on_err, err_ctx)` must satisfy the [`NveBytesSink`] C ABI contract.
#[inline]
pub unsafe fn finish_direct_batch_replies<E>(
    on_ok: Option<NveBytesSink>,
    ok_ctx: *mut c_void,
    on_err: Option<NveBytesSink>,
    err_ctx: *mut c_void,
    exec: impl FnOnce(&mut dyn FnMut(&[u8])) -> Result<(), BatchError<E>>,
    map_op_err: impl FnOnce(E) -> (i32, Option<String>),
) -> i32 {
    let mut sent = false;
    let res = exec(&mut |replies| {
        if !sent {
            sent = true;
            // SAFETY: Forwarded caller contract.
            let _ = unsafe { invoke_bytes_sink(on_ok, ok_ctx, replies) };
        }
    });
    match res {
        Ok(()) => {
            if !sent {
                // SAFETY: Forwarded caller contract.
                let _ = unsafe { invoke_bytes_sink(on_ok, ok_ctx, &[]) };
            }
            NveModStatus::Ok.as_i32()
        }
        Err(be) => {
            // SAFETY: Forwarded caller contract for `(on_err, err_ctx)`.
            unsafe { batch_err_to_ffi_status(be, on_err, err_ctx, map_op_err) }
        }
    }
}

/// Forwards raw `submit_batch` reply bytes from a C-ABI host op straight to `on_replies`
/// (stack-first `512 B` capture so `on_replies` runs only after `status == Ok`).
#[inline]
pub fn direct_call_batch_raw_replies<E>(
    call: impl FnOnce(*mut u32, NveBytesSink, *mut c_void) -> i32,
    map_op_err: impl FnOnce(i32) -> Option<E>,
    on_replies: &mut dyn FnMut(&[u8]),
) -> Result<(), BatchError<E>> {
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    let mut ok_called = false;
    let mut ok_overflow = false;
    let mut ok_stack = [0u8; 512];
    let mut ok_buf = StackWriter::new(&mut ok_stack);
    let status = match with_bytes_sink_once(
        |bytes| {
            ok_called = true;
            if bytes.len() > NVE_DIRECT_BATCH_MAX_BYTES || ok_buf.put_raw(bytes).is_err() {
                ok_overflow = true;
            }
        },
        |ok_cb, ok_ctx| call(&mut failed_op, ok_cb, ok_ctx),
    ) {
        Ok(st) => st,
        Err(_) => return Err(BatchError::protocol(NveModStatus::Codec)),
    };
    if status < 0 {
        if ok_called {
            return Err(BatchError::protocol(NveModStatus::Codec));
        }
        return Err(decode_batch_status(status, failed_op, map_op_err));
    }
    if status != NveModStatus::Ok.as_i32() || !ok_called || ok_overflow {
        return Err(BatchError::protocol(NveModStatus::Codec));
    }
    on_replies(ok_buf.as_slice());
    Ok(())
}

/// String-error companion to [`direct_call_batch_raw_replies`].
#[inline]
pub fn direct_call_batch_raw_replies_string_err(
    call: impl FnOnce(*mut u32, NveBytesSink, *mut c_void, NveBytesSink, *mut c_void) -> i32,
    on_replies: &mut dyn FnMut(&[u8]),
) -> Result<(), BatchError<String>> {
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    let mut ok_called = false;
    let mut ok_overflow = false;
    let mut ok_stack = [0u8; 512];
    let mut ok_buf = StackWriter::new(&mut ok_stack);
    let mut err_msg: Option<String> = None;
    let outer = with_bytes_sink_once(
        |bytes| {
            ok_called = true;
            if bytes.len() > NVE_DIRECT_BATCH_MAX_BYTES || ok_buf.put_raw(bytes).is_err() {
                ok_overflow = true;
            }
        },
        |ok_cb, ok_ctx| {
            with_bytes_sink_once(
                |eb| {
                    err_msg = Some(String::from_utf8_lossy(eb).into_owned());
                },
                |err_cb, err_ctx| call(&mut failed_op, ok_cb, ok_ctx, err_cb, err_ctx),
            )
        },
    );
    let status = match outer {
        Ok(Ok(st)) => st,
        Ok(Err(_)) | Err(_) => return Err(BatchError::protocol(NveModStatus::Codec)),
    };
    if status < 0 {
        if ok_called {
            return Err(BatchError::protocol(NveModStatus::Codec));
        }
        let op_index = (failed_op != NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(failed_op);
        if let (Some(index), Some(error)) = (op_index, err_msg) {
            return Err(BatchError::Op { index, error });
        }
        return Err(BatchError::Protocol {
            op_index,
            status: NveModStatus::from_i32(status).or_codec_err(),
        });
    }
    if status != NveModStatus::Ok.as_i32() || !ok_called || ok_overflow || err_msg.is_some() {
        return Err(BatchError::protocol(NveModStatus::Codec));
    }
    on_replies(ok_buf.as_slice());
    Ok(())
}
