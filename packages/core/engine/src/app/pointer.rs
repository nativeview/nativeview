//! `NvPointerApi` (`NV_IFACE_POINTER`): app pointer-capture requests across the `cdylib` C ABI.
//! [`write_capture_requests`] is the `export_nv_app!` side, [`drain_capture_requests`] the
//! loader / runtime side; both bounded by [`MAX_ACTIVE_POINTERS`] with no allocation.

use nativeview_abi::{NvAppHandle, NvPointerApi, NvPointerCaptureRequest};

use crate::tracker::{PointerCaptureRequest, MAX_ACTIVE_POINTERS};
use crate::NvApp;

/// Drains `app`'s capture requests into `out[..cap]`, returning how many it wrote.
///
/// # Safety
/// `out` must be NULL or writable for `cap` records.
pub unsafe fn write_capture_requests<A: NvApp>(
    app: &mut A,
    out: *mut NvPointerCaptureRequest,
    cap: u32,
) -> u32 {
    let mut n = 0u32;
    app.drain_pointer_capture_requests(&mut |r| {
        if !out.is_null() && n < cap {
            // SAFETY: `n < cap` and the caller guarantees `out` is writable for `cap` records.
            unsafe { out.add(n as usize).write(r.to_abi()) };
            n += 1;
        }
    });
    n
}

/// Drains the capture requests of `api`'s app `handle` into `sink`, dropping malformed records.
///
/// # Safety
/// `handle` must be the live app handle of the module `api` was resolved from.
pub unsafe fn drain_capture_requests(
    api: NvPointerApi,
    handle: NvAppHandle,
    sink: &mut dyn FnMut(PointerCaptureRequest),
) {
    let mut out = [NvPointerCaptureRequest::default(); MAX_ACTIVE_POINTERS];
    // SAFETY: `out` is writable for `MAX_ACTIVE_POINTERS` records; the caller guarantees `handle`.
    let n = unsafe { (api.drain_capture_requests)(handle, out.as_mut_ptr(), out.len() as u32) };
    for r in out.iter().take(n as usize) {
        if let Some(r) = PointerCaptureRequest::from_abi(*r) {
            sink(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;

    use nativeview_abi::{
        FrameId, InterfaceId, NodeId, NvPointerApi, NvPointerCaptureRequest, NvSurfaceApi, SurfaceId,
        ValidatedEvents, NV_IFACE_POINTER, NV_IFACE_SURFACE,
    };

    use super::*;
    use crate::tracker::{PointerKey, PointerType};

    /// Queues one request per pointer `0..12` (more than `MAX_ACTIVE_POINTERS`) on each dispatch.
    struct CaptureApp(Vec<PointerCaptureRequest>);

    fn request(id: u32) -> PointerCaptureRequest {
        PointerCaptureRequest {
            key: PointerKey::new(PointerType::Touch, id),
            node: NodeId::from_raw_or_null(id + 1),
            capture: id.is_multiple_of(2),
            after_down: id.is_multiple_of(4),
        }
    }

    impl NvApp for CaptureApp {
        fn create(_: SurfaceId) -> Self {
            Self(Vec::new())
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            &[]
        }
        fn dispatch_events(&mut self, _: ValidatedEvents<'_>) -> bool {
            self.0 = (0..12).map(request).collect();
            false
        }
        fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
            self.0.drain(..).for_each(sink);
        }
    }

    crate::export_nv_app!(CaptureApp, symbol = test_capture_app_get_interface);

    unsafe extern "C" {
        fn test_capture_app_get_interface(interface_id: InterfaceId) -> *const c_void;
    }

    #[test]
    fn capture_requests_cross_the_cdylib_abi_bounded_and_validated() {
        // SAFETY: The locally exported `export_nv_app!` tables; the handle is destroyed below.
        unsafe {
            let surface = *(test_capture_app_get_interface(NV_IFACE_SURFACE) as *const NvSurfaceApi);
            let api = *(test_capture_app_get_interface(NV_IFACE_POINTER) as *const NvPointerApi);
            let mut out = [NvPointerCaptureRequest::default(); 4];
            assert_eq!((api.drain_capture_requests)(core::ptr::null_mut(), out.as_mut_ptr(), 4), 0);

            let handle = (surface.create)(SurfaceId::new(1, 0));
            let dispatch = |h| (surface.dispatch_events)(h, nativeview_abi::NvEventBatch::EMPTY);
            let _ = dispatch(handle);
            // The loader side keeps the first `MAX_ACTIVE_POINTERS` (oldest first), drops the rest.
            let mut got = Vec::new();
            drain_capture_requests(api, handle, &mut |r| got.push(r));
            assert_eq!(got, (0..MAX_ACTIVE_POINTERS as u32).map(request).collect::<Vec<_>>());
            // Drained: nothing left. A small `cap` and a NULL `out` write at most `cap` / nothing.
            assert_eq!((api.drain_capture_requests)(handle, out.as_mut_ptr(), 4), 0);
            let _ = dispatch(handle);
            assert_eq!((api.drain_capture_requests)(handle, out.as_mut_ptr(), 2), 2);
            assert_eq!(out[..2], [request(0).to_abi(), request(1).to_abi()]);
            let _ = dispatch(handle);
            assert_eq!((api.drain_capture_requests)(handle, core::ptr::null_mut(), 4), 0);
            (surface.destroy)(handle);
        }
        // Malformed records from a foreign module are dropped, valid ones round-trip.
        let ok = request(3).to_abi();
        assert_eq!(PointerCaptureRequest::from_abi(ok), Some(request(3)));
        for bad in [
            NvPointerCaptureRequest { kind: 9, ..ok },
            NvPointerCaptureRequest { capture: 3, ..ok },
            NvPointerCaptureRequest { _pad: 1, ..ok },
        ] {
            assert_eq!(PointerCaptureRequest::from_abi(bad), None);
        }
    }
}
