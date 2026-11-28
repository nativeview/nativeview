//! Zero-copy [`ByteTransport`] bridge over [`HostServiceProvider`] and wire-dispatcher reply helper.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use nve_abi::NveModStatus;
use nve_codec::{ByteTransport, TransportDoneFn, TransportError};

use crate::completion::HandlerReply;
use crate::error::ServiceError;
use crate::provider::HostServiceProvider;
use crate::response_buf::ResponseBuf;

/// Thin zero-copy [`ByteTransport`] adapter over any [`HostServiceProvider`].
///
/// - Synchronous calls invoke [`HostServiceProvider::invoke_sync`] and pass the inline
///   [`ResponseBuf`] slice directly to `on_reply` with zero extra copies, zero locks, and zero
///   heap allocations on replies `<= FFI_STACK_BUF_SIZE` (4096 B).
/// - This adapter is single-call when recovering a detailed [`ServiceError`] via [`Self::finish`]:
///   each call consumes the transport by value (`wire.into_inner().finish(res)`), recovering the
///   exact original [`ServiceError`] (including [`ServiceError::Pending`],
///   [`ServiceError::BufferTooSmall`], and diagnostic strings on
///   `InvalidArg`/`IoError`/`InternalError`/`Codec`) without lossy narrowing through
///   [`NveModStatus`].
/// - Asynchronous calls bridge onto [`HostServiceProvider::invoke_with_transport_callback`] so
///   `Pending` slots on providers like [`crate::FfiHostServices`] remain tracked and resolve or
///   cancel cleanly without leaking slots or double-boxing callbacks.
pub struct HostServiceByteTransport<'a, P: HostServiceProvider + ?Sized> {
    provider: &'a P,
    has_error: AtomicBool,
    last_error: Mutex<Option<ServiceError>>,
}

impl<'a, P: HostServiceProvider + ?Sized> HostServiceByteTransport<'a, P> {
    #[inline]
    pub const fn new(provider: &'a P) -> Self {
        Self {
            provider,
            has_error: AtomicBool::new(false),
            last_error: Mutex::new(None),
        }
    }

    #[inline]
    pub const fn provider(&self) -> &'a P {
        self.provider
    }

    /// Consumes this single-call transport and converts a generated `Wire*Client` result into
    /// [`Result<T, ServiceError>`], recovering the exact [`ServiceError`] captured by
    /// [`Self::call_sync`] (preserving `Pending { request_id }`, `BufferTooSmall { required }`,
    /// and exact error messages) before falling back to `ServiceError::from(status)` for
    /// wire-decode failures.
    ///
    /// On the `Ok` fast path this performs zero atomic/mutex operations and zero heap allocations;
    /// on `Err` it recovers the error via [`Mutex::into_inner`] with zero lock acquisition or
    /// atomic swap.
    #[inline]
    pub fn finish<T>(self, res: Result<T, NveModStatus>) -> Result<T, ServiceError> {
        match res {
            Ok(v) => Ok(v),
            Err(status) => {
                if let Some(err) = self
                    .last_error
                    .into_inner()
                    .unwrap_or_else(|e| e.into_inner())
                {
                    return Err(err);
                }
                Err(ServiceError::from(status))
            }
        }
    }
}

impl<P: HostServiceProvider + ?Sized> fmt::Debug for HostServiceByteTransport<'_, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostServiceByteTransport")
            .field("has_error", &self.has_error.load(Ordering::Acquire))
            .finish()
    }
}

impl<P: HostServiceProvider + ?Sized> ByteTransport for HostServiceByteTransport<'_, P> {
    #[inline]
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if self.has_error.load(Ordering::Acquire) {
            let mut slot = self.last_error.lock().unwrap_or_else(|e| e.into_inner());
            *slot = None;
            self.has_error.store(false, Ordering::Release);
        }
        match self.provider.invoke_sync(service_id, method_id, req) {
            Ok(resp) => {
                on_reply(resp.as_slice());
                Ok(())
            }
            Err(err) => {
                let te = TransportError::from(err.clone());
                let mut slot = self.last_error.lock().unwrap_or_else(|e| e.into_inner());
                *slot = Some(err);
                self.has_error.store(true, Ordering::Release);
                Err(te)
            }
        }
    }

    fn call_async(&self, service_id: u32, method_id: u32, req: &[u8], on_done: TransportDoneFn) {
        self.provider
            .invoke_with_transport_callback(service_id, method_id, req, on_done);
    }
}

/// Adapts a generated `wire::dispatch_<mod>_wire` call into a [`HandlerReply`], keeping replies
/// `<= FFI_STACK_BUF_SIZE` (4096 B) inline with zero heap allocation and zero 4 KiB stack zero-fill.
#[inline]
pub fn dispatch_wire_to_reply<F>(dispatch: F) -> Result<HandlerReply, ServiceError>
where
    F: FnOnce(&mut dyn FnMut(&[u8])) -> Result<(), TransportError>,
{
    let mut reply = ResponseBuf::empty();
    dispatch(&mut |bytes| {
        if !bytes.is_empty() {
            reply = ResponseBuf::from_slice_or_vec(bytes);
        }
    })
    .map_err(ServiceError::from)?;
    Ok(HandlerReply::Ready(reply))
}
