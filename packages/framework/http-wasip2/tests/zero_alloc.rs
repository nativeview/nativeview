//! Zero-allocation heap-guard suite for `nve-http-wasip2` hot paths.
//!
//! Run with `--test-threads=1` to eliminate cross-test noise on the global allocator counter.

#![cfg(not(target_arch = "wasm32"))]

use core::alloc::{GlobalAlloc, Layout};
use core::cell::Cell;
use std::alloc::System;
use std::hint::black_box;
use std::sync::Mutex;

use nve_http_wasip2::{
    block_on, wait_either_pollable, wait_pollable, wasi_method_to_http, PollRace, Pollable,
    ResponseOutparamGuard, WasiCallFailed, WasiHttpConfig, WasiMethod, WasiOutgoingBody,
    WasiOutgoingResponse, WasiOutputStream, WasiResponseOutparam, WasiStreamError,
};

struct CountingAlloc;

thread_local! {
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[inline]
fn bump_alloc_count() {
    let _ = ALLOC_COUNT.try_with(|c| c.set(c.get().wrapping_add(1)));
}

#[inline]
fn thread_alloc_count() -> usize {
    ALLOC_COUNT.with(Cell::get)
}

#[inline]
fn measure_allocs<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = thread_alloc_count();
    let out = f();
    let after = thread_alloc_count();
    (out, after.wrapping_sub(before))
}

// SAFETY: Every allocation method forwards unchanged arguments to `System`, upholding `GlobalAlloc`.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump_alloc_count();
        // SAFETY: `layout` is forwarded unchanged to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump_alloc_count();
        // SAFETY: `layout` is forwarded unchanged to `System`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` came from a prior `System` allocation.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump_alloc_count();
        // SAFETY: `ptr`/`layout` came from a prior `System` allocation.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

struct NoopStream;
impl WasiOutputStream for NoopStream {
    fn check_write(&self) -> Result<u64, WasiStreamError> {
        Ok(4096)
    }
    fn write(&self, _bytes: &[u8]) -> Result<(), WasiStreamError> {
        Ok(())
    }
    fn flush(&self) -> Result<(), WasiStreamError> {
        Ok(())
    }
    fn subscribe(&self) -> Pollable {
        Pollable::ready_now()
    }
}

struct NoopBody;
impl WasiOutgoingBody for NoopBody {
    type Stream = NoopStream;
    fn write(&self) -> Result<Self::Stream, WasiCallFailed> {
        Ok(NoopStream)
    }
    fn finish(self) -> Result<(), String> {
        Ok(())
    }
}

struct NoopResponse;
impl WasiOutgoingResponse for NoopResponse {
    type Body = NoopBody;
    fn set_status_code(&self, _status: u16) -> Result<(), WasiCallFailed> {
        Ok(())
    }
    fn body(&self) -> Result<Self::Body, WasiCallFailed> {
        Ok(NoopBody)
    }
}

struct CountingOutparam<'a>(&'a Cell<usize>);
impl WasiResponseOutparam for CountingOutparam<'_> {
    type Response = NoopResponse;
    fn set_ok(self, _response: Self::Response) {
        self.0.set(self.0.get() + 1);
    }
    fn set_internal_error(self, _message: &str) {
        self.0.set(self.0.get() + 100);
    }
}

#[test]
fn counting_alloc_positive_probe() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (buf, allocs) = measure_allocs(|| black_box(vec![1u8; 64]));
    drop(buf);
    assert!(
        allocs >= 1,
        "positive probe failed: Vec allocation must increment CountingAlloc (got {allocs})"
    );
}

#[test]
fn block_on_ready_fast_path_and_ready_pollables_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Warm TLS slots once before measuring steady-state zero-alloc behavior.
    let _ = block_on(async { 1usize });

    let (result, allocs) = measure_allocs(|| {
        block_on(async {
            wait_pollable(Pollable::ready_now())
                .await
                .expect("active reactor");
            let race = wait_either_pollable(Pollable::ready_now(), Pollable::ready_now())
                .await
                .expect("active reactor");
            assert_eq!(race, PollRace::Both);
            black_box(41usize) + 1
        })
        .expect("ready-on-first-poll future must succeed")
    });

    assert_eq!(result, 42);
    assert_eq!(
        allocs, 0,
        "ready-on-first-poll block_on + ready Pollable awaits must perform 0 heap allocs (did {allocs})"
    );
}

#[test]
fn two_pollable_reactor_dispatch_is_zero_alloc_in_steady_state() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Warm the thread-local reactor slot Vec once with a 2-pollable race.
    let _ = block_on(async {
        wait_either_pollable(Pollable::after_polls(1), Pollable::after_polls(2)).await
    });

    // Pre-construct the two pollables so we measure strictly the reactor's `drive_reactor_once`.
    let p1 = Pollable::after_polls(1);
    let p2 = Pollable::after_polls(3);

    let (race, allocs) = measure_allocs(|| {
        block_on(async move {
            wait_either_pollable(p1, p2)
                .await
                .expect("active reactor")
        })
        .expect("2-pollable race must resolve")
    });

    assert_eq!(race, PollRace::First);
    assert_eq!(
        allocs, 0,
        "steady-state 2-pollable reactor dispatch must perform 0 heap allocs (did {allocs})"
    );
}

#[test]
fn standard_method_translation_and_outparam_guard_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sets = Cell::new(0usize);

    let (total_len, allocs) = measure_allocs(|| {
        let cfg = black_box(WasiHttpConfig::new().with_max_header_count(64));
        let m1 = wasi_method_to_http(black_box(WasiMethod::Standard(http::Method::POST)))
            .expect("POST");
        let m2 = wasi_method_to_http(black_box(WasiMethod::Standard(http::Method::OPTIONS)))
            .expect("OPTIONS");
        let guard = ResponseOutparamGuard::new(CountingOutparam(&sets));
        guard.set_ok(NoopResponse);
        m1.as_str().len() + m2.as_str().len() + cfg.max_header_count
    });

    assert_eq!(sets.get(), 1);
    assert_eq!(total_len, 4 + 7 + 64);
    assert_eq!(
        allocs, 0,
        "standard method translation and ResponseOutparamGuard must perform 0 heap allocs (did {allocs})"
    );
}
