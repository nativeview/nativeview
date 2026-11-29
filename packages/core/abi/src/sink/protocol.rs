//! Strict Direct-First FFI sink protocol helpers (Delta 2.1 matrix) and owner-thread
//! [`LocalAsyncTable`] for `cdylib` / `Direct<Name>Client` async continuations.

use core::ffi::c_void;
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::sync::Mutex;

use super::direct::NveModStatus;
use super::{with_bytes_sink_once, BytesSinkError, NveBytesSink};

/// Invokes a synchronous direct-FFI function returning `Result<T, E>` via a single-shot
/// [`NveBytesSink`], enforcing the complete Delta 2.1 protocol matrix:
/// - Any [`BytesSinkError`] (`CorruptSlice`, `Reentrant`, `DuplicateCall`) -> `Err(codec_err)`
/// - `status < 0` -> `Err(map_status(status))`
/// - `status == 0` with `1` sink call -> `decode(bytes)`
/// - `status == 0` with `0` sink calls -> `Err(codec_err)`
/// - `status > 0` (including `NVE_MOD_OK_NONE` on non-`Option`) -> `Err(codec_err)`
#[inline]
pub fn direct_call_bytes_sink<T, E>(
    call: impl FnOnce(NveBytesSink, *mut c_void) -> i32,
    decode: impl FnOnce(&[u8]) -> Result<T, E>,
    map_status: impl FnOnce(i32) -> E,
    codec_err: impl FnOnce() -> E,
) -> Result<T, E> {
    let mut decode = Some(decode);
    let mut decoded: Option<Result<T, E>> = None;
    let status = match with_bytes_sink_once(
        |bytes| {
            if let Some(f) = decode.take() {
                decoded = Some(f(bytes));
            }
        },
        call,
    ) {
        Ok(status) => status,
        Err(_violation) => return Err(codec_err()),
    };
    if status < 0 {
        return Err(map_status(status));
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(codec_err());
    }
    match decoded {
        Some(res) => res,
        None => Err(codec_err()),
    }
}

/// Invokes a synchronous direct-FFI function returning `Result<Option<T>, E>` via a single-shot
/// [`NveBytesSink`], enforcing the complete Delta 2.1 protocol matrix:
/// - Any [`BytesSinkError`] (`CorruptSlice`, `Reentrant`, `DuplicateCall`) -> `Err(codec_err)`
/// - `status < 0` -> `Err(map_status(status))`
/// - `status == 0` (`Ok`) with `1` sink call -> `decode(bytes).map(Some)` (including `Some("")`
///   via `(NULL, 0)`)
/// - `status == 0` with `0` sink calls -> `Err(codec_err)`
/// - `status == 1` (`OkNone`) with `0` sink calls -> `Ok(None)` (0 allocs)
/// - `status == 1` with `>= 1` sink call -> `Err(codec_err)`
/// - Any other `status > 1` -> `Err(codec_err)`
#[inline]
pub fn direct_call_opt_bytes_sink<T, E>(
    call: impl FnOnce(NveBytesSink, *mut c_void) -> i32,
    decode: impl FnOnce(&[u8]) -> Result<T, E>,
    map_status: impl FnOnce(i32) -> E,
    codec_err: impl FnOnce() -> E,
) -> Result<Option<T>, E> {
    let mut decode = Some(decode);
    let mut decoded: Option<Result<T, E>> = None;
    let status = match with_bytes_sink_once(
        |bytes| {
            if let Some(f) = decode.take() {
                decoded = Some(f(bytes));
            }
        },
        call,
    ) {
        Ok(status) => status,
        Err(_violation) => return Err(codec_err()),
    };
    if status < 0 {
        return Err(map_status(status));
    }
    if status == NveModStatus::OkNone.as_i32() {
        return if decoded.is_none() {
            Ok(None)
        } else {
            Err(codec_err())
        };
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(codec_err());
    }
    match decoded {
        Some(res) => res.map(Some),
        None => Err(codec_err()),
    }
}

/// Invokes a synchronous direct-FFI function returning `Result<(), E>` (or `Result<POD, E>` via
/// an out-pointer) with strict status validation (`0 => Ok`, `< 0 => Err(map_status)`,
/// `> 0 => Err(codec_err)`).
#[inline]
pub fn direct_check_status<E>(
    status: i32,
    map_status: impl FnOnce(i32) -> E,
    codec_err: impl FnOnce() -> E,
) -> Result<(), E> {
    if status == NveModStatus::Ok.as_i32() {
        Ok(())
    } else if status < 0 {
        Err(map_status(status))
    } else {
        Err(codec_err())
    }
}

/// Invokes a synchronous direct-FFI function returning `Result<Option<POD>, E>` where `0 = Some`,
/// `1 = None`, `< 0 = Err`, and any other positive value = protocol error (`codec_err`).
#[inline]
pub fn direct_check_opt_status<E>(
    status: i32,
    map_status: impl FnOnce(i32) -> E,
    codec_err: impl FnOnce() -> E,
) -> Result<bool, E> {
    if status == NveModStatus::Ok.as_i32() {
        Ok(true)
    } else if status == NveModStatus::OkNone.as_i32() {
        Ok(false)
    } else if status < 0 {
        Err(map_status(status))
    } else {
        Err(codec_err())
    }
}

/// Invokes a synchronous direct-FFI function returning `Result<T, String>` via paired single-shot
/// `(on_ok, on_err)` [`NveBytesSink`] callbacks.
#[inline]
pub fn direct_call_string_err_bytes_sink<T>(
    call: impl FnOnce(NveBytesSink, *mut c_void, NveBytesSink, *mut c_void) -> i32,
    decode: impl FnOnce(&[u8]) -> Result<T, String>,
) -> Result<T, String> {
    let mut decode = Some(decode);
    let mut decoded: Option<Result<T, String>> = None;
    let mut err_msg: Option<String> = None;
    let outer = with_bytes_sink_once(
        |ok_bytes| {
            if let Some(f) = decode.take() {
                decoded = Some(f(ok_bytes));
            }
        },
        |ok_cb, ok_ctx| {
            with_bytes_sink_once(
                |err_bytes| {
                    err_msg = Some(String::from_utf8_lossy(err_bytes).into_owned());
                },
                |err_cb, err_ctx| call(ok_cb, ok_ctx, err_cb, err_ctx),
            )
        },
    );
    let status = match outer {
        Ok(Ok(status)) => status,
        Ok(Err(violation)) | Err(violation) => {
            return Err(format!("direct FFI sink protocol violation: {violation}"));
        }
    };
    if status < 0 {
        return Err(
            err_msg.unwrap_or_else(|| NveModStatus::from_i32(status).or_codec_err().to_string()),
        );
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(format!("unexpected direct FFI status {status}"));
    }
    match decoded {
        Some(res) => res,
        None => Err("direct FFI host returned Ok without invoking bytes sink".to_owned()),
    }
}

/// Invokes a synchronous direct-FFI function returning `Result<Option<T>, String>` via paired
/// single-shot `(on_ok, on_err)` [`NveBytesSink`] callbacks.
#[inline]
pub fn direct_call_opt_string_err_bytes_sink<T>(
    call: impl FnOnce(NveBytesSink, *mut c_void, NveBytesSink, *mut c_void) -> i32,
    decode: impl FnOnce(&[u8]) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let mut decode = Some(decode);
    let mut decoded: Option<Result<T, String>> = None;
    let mut err_msg: Option<String> = None;
    let outer = with_bytes_sink_once(
        |ok_bytes| {
            if let Some(f) = decode.take() {
                decoded = Some(f(ok_bytes));
            }
        },
        |ok_cb, ok_ctx| {
            with_bytes_sink_once(
                |err_bytes| {
                    err_msg = Some(String::from_utf8_lossy(err_bytes).into_owned());
                },
                |err_cb, err_ctx| call(ok_cb, ok_ctx, err_cb, err_ctx),
            )
        },
    );
    let status = match outer {
        Ok(Ok(status)) => status,
        Ok(Err(violation)) | Err(violation) => {
            return Err(format!("direct FFI sink protocol violation: {violation}"));
        }
    };
    if status < 0 {
        return Err(
            err_msg.unwrap_or_else(|| NveModStatus::from_i32(status).or_codec_err().to_string()),
        );
    }
    if status == NveModStatus::OkNone.as_i32() {
        return if decoded.is_none() {
            Ok(None)
        } else {
            Err("direct FFI host returned OkNone after invoking bytes sink".to_owned())
        };
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(format!("unexpected direct FFI status {status}"));
    }
    match decoded {
        Some(res) => res.map(Some),
        None => Err("direct FFI host returned Ok without invoking bytes sink".to_owned()),
    }
}

/// Validates a borrowed `(ptr, len)` C slice into `&str` (empty `(NULL, 0)` -> `""`; corrupt slice
/// or invalid UTF-8 -> [`NveModStatus::InvalidArg`]).
///
/// # Safety
/// Same as [`super::sink_bytes`].
#[inline]
pub unsafe fn direct_str_arg<'a>(ptr: *const u8, len: usize) -> Result<&'a str, NveModStatus> {
    // SAFETY: Forwarded caller contract.
    let bytes = unsafe { super::sink_bytes(ptr, len) }.ok_or(NveModStatus::InvalidArg)?;
    core::str::from_utf8(bytes).map_err(|_| NveModStatus::InvalidArg)
}

/// Validates a borrowed `(ptr, len)` C slice into `&[u8]` (empty `(NULL, 0)` -> `&[]`; corrupt
/// slice -> [`NveModStatus::InvalidArg`]).
///
/// # Safety
/// Same as [`super::sink_bytes`].
#[inline]
pub unsafe fn direct_bytes_arg<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8], NveModStatus> {
    // SAFETY: Forwarded caller contract.
    unsafe { super::sink_bytes(ptr, len) }.ok_or(NveModStatus::InvalidArg)
}

/// Validates a `u8` boolean across direct C FFI (`0 => false`, `1 => true`, else `InvalidArg`).
#[inline]
pub const fn direct_bool_arg(raw: u8) -> Result<bool, NveModStatus> {
    match raw {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(NveModStatus::InvalidArg),
    }
}

/// Maps an [`NveAsyncBytesDone`] `(status, Result<&[u8], BytesSinkError>)` delivery into a decoded
/// `Result<T, E>` enforcing Delta 2.2 corrupt-slice surfacing.
#[inline]
pub fn decode_async_payload<T, E>(
    status: i32,
    payload: Result<&[u8], BytesSinkError>,
    decode: impl FnOnce(&[u8]) -> Result<T, E>,
    map_status: impl FnOnce(i32) -> E,
    codec_err: impl FnOnce() -> E,
) -> Result<T, E> {
    let bytes = match payload {
        Ok(b) => b,
        Err(_) => return Err(codec_err()),
    };
    if status < 0 {
        return Err(map_status(status));
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(codec_err());
    }
    decode(bytes)
}

/// Maps an [`NveAsyncBytesDone`] `(status, Result<&[u8], BytesSinkError>)` delivery for
/// `Result<Option<T>, E>`.
#[inline]
pub fn decode_async_opt_payload<T, E>(
    status: i32,
    payload: Result<&[u8], BytesSinkError>,
    decode: impl FnOnce(&[u8]) -> Result<T, E>,
    map_status: impl FnOnce(i32) -> E,
    codec_err: impl FnOnce() -> E,
) -> Result<Option<T>, E> {
    let bytes = match payload {
        Ok(b) => b,
        Err(_) => return Err(codec_err()),
    };
    if status < 0 {
        return Err(map_status(status));
    }
    if status == NveModStatus::OkNone.as_i32() {
        return if bytes.is_empty() {
            Ok(None)
        } else {
            Err(codec_err())
        };
    }
    if status != NveModStatus::Ok.as_i32() {
        return Err(codec_err());
    }
    decode(bytes).map(Some)
}

/// Process-wide monotonic generator for `LocalAsyncTable` request IDs so multiple
/// `LocalAsyncTable` instances within the same app or `.dylib` (e.g., `DioxusSurface` +
/// app-level host services, or rebuilt surfaces) never emit colliding `local_req_id` values.
static NEXT_LOCAL_REQ_ID: AtomicU64 = AtomicU64::new(1);

/// Callback stored strictly inside a reloaded app `.dylib` (never handed to non-reloaded host code).
pub type LocalAsyncCallback = Box<dyn FnOnce(i32, &[u8]) + Send>;

/// App-local async continuation table keyed by process-wide monotonic `local_req_id: u64`.
///
/// Kept strictly inside the app / `.dylib` instance and dropped inside `destroy` BEFORE `dlclose`,
/// so non-reloaded host code (`DirectAsyncSlab`) never holds a `.dylib` closure or code pointer.
#[derive(Default)]
pub struct LocalAsyncTable {
    pending: Mutex<HashMap<u64, LocalAsyncCallback>>,
    slab_to_local: Mutex<HashMap<u64, u64>>,
}

impl LocalAsyncTable {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(HashMap::new()),
            slab_to_local: Mutex::new(HashMap::new()),
        }
    }

    /// Inserts `callback` and returns a globally unique, non-zero `local_req_id`.
    pub fn insert(&self, callback: LocalAsyncCallback) -> u64 {
        let id = loop {
            let v = NEXT_LOCAL_REQ_ID.fetch_add(1, Ordering::Relaxed);
            if v != 0 {
                break v;
            }
        };
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, callback);
        id
    }

    /// Associates an allocated runtime slab `slab_req_id` with `local_req_id` so
    /// [`Self::remove_by_slab_id`] can reap the local continuation on explicit `cancel(slab_req_id)`.
    pub fn bind_slab_id(&self, local_req_id: u64, slab_req_id: u64) {
        if slab_req_id != 0 {
            self.slab_to_local
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(slab_req_id, local_req_id);
        }
    }

    /// Removes and invokes the callback for `local_req_id` strictly outside the table lock.
    /// Returns `true` iff a matching pending continuation existed.
    pub fn complete(&self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        let cb = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&local_req_id);
        self.slab_to_local
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, v| *v != local_req_id);
        match cb {
            Some(f) => {
                f(status, payload);
                true
            }
            None => false,
        }
    }

    /// Removes a pending continuation by its `local_req_id` without invoking it.
    pub fn remove(&self, local_req_id: u64) -> bool {
        self.slab_to_local
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, v| *v != local_req_id);
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&local_req_id)
            .is_some()
    }

    /// Removes a pending continuation by its runtime `slab_req_id` without invoking it.
    pub fn remove_by_slab_id(&self, slab_req_id: u64) -> bool {
        let local_id = self
            .slab_to_local
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&slab_req_id);
        match local_id {
            Some(id) => self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
                .is_some(),
            None => false,
        }
    }

    /// Drains and returns all runtime `slab_req_id`s currently bound to pending continuations so
    /// callers can invoke `NveDirectHostEnv::cancel_async_slot` strictly outside table locks.
    pub fn drain_slab_ids(&self) -> Vec<u64> {
        let mut guard = self
            .slab_to_local
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return Vec::new();
        }
        guard.drain().map(|(slab_id, _)| slab_id).collect()
    }

    /// Drops all pending continuations (invoked during app teardown before `dlclose`).
    pub fn clear(&self) {
        self.slab_to_local
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        let drained: Vec<_> = {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            guard.drain().map(|(_, cb)| cb).collect()
        };
        drop(drained);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Decodes a fixed-size `[T; N]` array in place from a [`crate::codec::ByteReader`] without
/// temporary `Vec` heap allocation, dropping any already-decoded prefix cleanly on error or panic.
pub fn read_fixed_array<T, const N: usize>(
    r: &mut crate::codec::ByteReader<'_>,
    mut decode: impl FnMut(&mut crate::codec::ByteReader<'_>) -> Result<T, crate::codec::CodecError>,
) -> Result<[T; N], crate::codec::CodecError> {
    struct InitGuard<T, const N: usize> {
        arr: [core::mem::MaybeUninit<T>; N],
        init: usize,
    }
    impl<T, const N: usize> Drop for InitGuard<T, N> {
        fn drop(&mut self) {
            for slot in &mut self.arr[..self.init] {
                // SAFETY: `self.arr[..self.init]` were initialized sequentially in the loop below.
                unsafe { slot.assume_init_drop() };
            }
        }
    }
    let mut guard = InitGuard::<T, N> {
        arr: [const { core::mem::MaybeUninit::uninit() }; N],
        init: 0,
    };
    while guard.init < N {
        let item = decode(r)?;
        guard.arr[guard.init].write(item);
        guard.init += 1;
    }
    let arr = core::mem::ManuallyDrop::new(guard);
    // SAFETY: All `N` elements are initialized (`arr.init == N`), `ManuallyDrop` suppresses
    // `InitGuard::drop`, and `[MaybeUninit<T>; N]` has identical layout to `[T; N]`.
    Ok(unsafe {
        core::ptr::read((&arr.arr as *const [core::mem::MaybeUninit<T>; N]).cast::<[T; N]>())
    })
}

#[cfg(test)]
mod tests {
    use super::LocalAsyncTable;

    #[test]
    fn local_async_table_allocates_disjoint_ids_across_instances_and_drains_slab_ids() {
        let a = LocalAsyncTable::new();
        let b = LocalAsyncTable::default();
        let id1 = a.insert(Box::new(|_, _| {}));
        let id2 = b.insert(Box::new(|_, _| {}));
        let id3 = a.insert(Box::new(|_, _| {}));
        assert_ne!(id1, 0);
        assert_ne!(id2, 0);
        assert_ne!(id3, 0);
        assert_ne!(id1, id2);
        assert_ne!(id2, id3);
        assert_ne!(id1, id3);

        a.bind_slab_id(id1, 101);
        a.bind_slab_id(id3, 303);
        a.bind_slab_id(id1, 0);
        let mut drained = a.drain_slab_ids();
        drained.sort_unstable();
        assert_eq!(drained, vec![101, 303]);
        assert!(a.drain_slab_ids().is_empty());
        assert_eq!(a.len(), 2);
        a.clear();
        assert!(a.is_empty());
    }
}
