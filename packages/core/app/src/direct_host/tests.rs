//! Soundness of [`DirectHostHandle::client`]: window-bound clients never outlive their binding
//! and a bound window never escapes to the app-wide registry.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{DirectClient, LocalAsyncTable, NvDirectHostEnv, SurfaceToken};

use super::DirectHostHandle;

/// Host context whose env provides the probe module; any other `env_ctx` omits it.
static PROVIDES_PROBE: u8 = 0;
static OMITS_PROBE: u8 = 0;

thread_local! {
    static FROM_ENV_CALLS: Cell<u32> = const { Cell::new(0) };
}

#[derive(Debug, PartialEq, Eq)]
enum Probe {
    Window(*mut c_void),
    AppWide,
}

// SAFETY: `Probe` is not `Clone` and exposes nothing env-bound.
unsafe impl DirectClient for Probe {
    fn for_surface(surface: SurfaceToken) -> Option<Self> {
        assert!(surface.is_null());
        Some(Self::AppWide)
    }

    unsafe fn from_env(env: NvDirectHostEnv, _local_async: Arc<LocalAsyncTable>) -> Option<Self> {
        FROM_ENV_CALLS.with(|c| c.set(c.get() + 1));
        std::ptr::eq(env.env_ctx.cast_const().cast::<u8>(), &PROVIDES_PROBE)
            .then_some(Self::Window(env.env_ctx))
    }
}

fn env(ctx: &'static u8) -> NvDirectHostEnv {
    NvDirectHostEnv {
        env_ctx: (ctx as *const u8).cast_mut().cast(),
        ..NvDirectHostEnv::EMPTY
    }
}

fn from_env_calls() -> u32 {
    FROM_ENV_CALLS.with(Cell::get)
}

#[test]
fn unbound_handle_connects_app_wide() {
    let host = DirectHostHandle::unbound();
    let before = from_env_calls();
    assert_eq!(*host.client::<Probe>().unwrap(), Probe::AppWide);
    assert_eq!(from_env_calls(), before);
}

#[test]
fn bound_window_connects_through_its_env() {
    let host = DirectHostHandle::unbound();
    let bound = env(&PROVIDES_PROBE);
    assert!(host.bind_in_root_scope(Some(bound)));
    assert_eq!(*host.client::<Probe>().unwrap(), Probe::Window(bound.env_ctx));
}

#[test]
fn bound_window_without_module_never_escapes_to_app_wide_registry() {
    let host = DirectHostHandle::unbound();
    assert!(host.bind_in_root_scope(Some(env(&OMITS_PROBE))));
    let before = from_env_calls();
    assert!(host.client::<Probe>().is_none());
    assert_eq!(from_env_calls(), before + 1);
}

#[test]
fn client_after_unbind_never_touches_released_env() {
    let host = DirectHostHandle::unbound();
    let clone = host.clone();
    assert!(host.bind_in_root_scope(Some(env(&PROVIDES_PROBE))));
    drop(clone.client::<Probe>().unwrap());
    assert!(host.bind_in_root_scope(None));

    let before = from_env_calls();
    assert_eq!(*clone.client::<Probe>().unwrap(), Probe::AppWide);
    assert_eq!(from_env_calls(), before, "unbound handle must not read the released env");
}

#[test]
fn clients_dropped_before_rebind_and_teardown_are_released() {
    let host = DirectHostHandle::unbound();
    assert!(host.bind_in_root_scope(Some(env(&PROVIDES_PROBE))));
    {
        let a = host.client::<Probe>().unwrap();
        let b = host.clone().client::<Probe>().map(|c| matches!(*c, Probe::Window(_)));
        assert!(matches!(*a, Probe::Window(_)));
        assert_eq!(b, Some(true));
    }
    assert!(host.bind_in_root_scope(Some(env(&OMITS_PROBE))));
    host.unbind_for_drop();
    assert!(host.peek_env().is_none());
}

#[test]
fn app_wide_clients_do_not_block_binding() {
    let host = DirectHostHandle::unbound();
    let app_wide = host.client::<Probe>().unwrap();
    assert!(host.bind_in_root_scope(Some(env(&PROVIDES_PROBE))));
    assert!(host.bind_in_root_scope(None));
    assert_eq!(*app_wide, Probe::AppWide);
}

#[test]
fn unbinding_while_window_client_is_alive_aborts_even_under_catch_unwind() {
    if std::env::var_os("NV_TEST_ABORT_UNBIND_LIVE_CLIENT").is_some() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let host = DirectHostHandle::unbound();
            assert!(host.bind_in_root_scope(Some(env(&PROVIDES_PROBE))));
            let clone = host.clone();
            let _client = clone.client::<Probe>().unwrap();
            host.bind_in_root_scope(None);
        }));
        return;
    }
    let exe = std::env::current_exe().expect("test exe");
    let status = std::process::Command::new(exe)
        .arg("--exact")
        .arg("direct_host::tests::unbinding_while_window_client_is_alive_aborts_even_under_catch_unwind")
        .arg("--nocapture")
        .env("NV_TEST_ABORT_UNBIND_LIVE_CLIENT", "1")
        .status()
        .expect("spawn abort subprocess");
    assert!(!status.success(), "must abort rather than return through catch_unwind");
}

#[test]
fn leaked_window_client_aborts_on_teardown_even_under_catch_unwind() {
    if std::env::var_os("NV_TEST_ABORT_LEAKED_CLIENT").is_some() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let host = DirectHostHandle::unbound();
            assert!(host.bind_in_root_scope(Some(env(&PROVIDES_PROBE))));
            std::mem::forget(host.client::<Probe>().unwrap());
            host.unbind_for_drop();
        }));
        return;
    }
    let exe = std::env::current_exe().expect("test exe");
    let status = std::process::Command::new(exe)
        .arg("--exact")
        .arg("direct_host::tests::leaked_window_client_aborts_on_teardown_even_under_catch_unwind")
        .arg("--nocapture")
        .env("NV_TEST_ABORT_LEAKED_CLIENT", "1")
        .status()
        .expect("spawn abort subprocess");
    assert!(!status.success(), "must abort rather than return through catch_unwind");
}

#[test]
fn take_env_from_moves_binding_so_previous_handle_cannot_alias() {
    let prev = DirectHostHandle::unbound();
    let next = DirectHostHandle::unbound();
    let bound = env(&PROVIDES_PROBE);
    assert!(prev.bind_in_root_scope(Some(bound)));
    next.take_env_from(&prev);
    assert!(prev.peek_env().is_none(), "prev must be cleared after transfer");
    assert_eq!(next.peek_env().map(|e| e.env_ctx), Some(bound.env_ctx));
    // Dropping/unbinding prev leaves next intact without double-unbinding.
    prev.unbind_for_drop();
    assert_eq!(next.peek_env().map(|e| e.env_ctx), Some(bound.env_ctx));
}

#[test]
fn rebinding_same_env_with_live_client_is_a_no_op() {
    let host = DirectHostHandle::unbound();
    let bound = env(&PROVIDES_PROBE);
    assert!(host.bind_in_root_scope(Some(bound)));
    let client = host.client::<Probe>().unwrap();
    assert!(!host.bind_in_root_scope(Some(bound)));
    assert_eq!(*client, Probe::Window(bound.env_ctx));
}
