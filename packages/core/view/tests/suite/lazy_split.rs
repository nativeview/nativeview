use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_tables::tables::TextContent;
use nativeview_view::prelude::*;
use nativeview_view::{
    clear_wasm_chunk_loader, is_valid_chunk_id, is_wasm_chunk_loaded, load_wasm_chunk,
    reset_wasm_chunk_cache, set_wasm_chunk_loader, split_export_symbol, validate_chunk_id,
    SplitChunkError, MAX_CHUNK_ID_LEN, SPLIT_CHUNK_FILE_PREFIX, SPLIT_HOST_FN, SPLIT_HOST_OBJECT,
    SPLIT_SYMBOL_PREFIX,
};

struct NoopWaker;
impl Wake for NoopWaker {
    fn wake(self: Arc<Self>) {}
}

fn noop_waker() -> Waker {
    Waker::from(Arc::new(NoopWaker))
}

/// Manually-resolvable `!Send` oneshot future for deterministic async UI tests.
struct ManualFuture<T> {
    state: Rc<RefCell<ManualState<T>>>,
}

struct ManualState<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

struct ManualResolver<T> {
    state: Rc<RefCell<ManualState<T>>>,
}

impl<T> ManualResolver<T> {
    fn resolve(self, val: T) {
        let waker = {
            let mut st = self.state.borrow_mut();
            st.value = Some(val);
            st.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

fn manual_future<T>() -> (ManualFuture<T>, ManualResolver<T>) {
    let state = Rc::new(RefCell::new(ManualState {
        value: None,
        waker: None,
    }));
    (
        ManualFuture {
            state: Rc::clone(&state),
        },
        ManualResolver { state },
    )
}

impl<T> Future for ManualFuture<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut st = self.state.borrow_mut();
        if let Some(val) = st.value.take() {
            return Poll::Ready(val);
        }
        st.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

fn read_child_texts(surface: &ReactiveSurface, parent: NodeId) -> Vec<String> {
    surface
        .store()
        .children(parent)
        .iter()
        .filter_map(|&id| surface.store().try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

#[test]
fn lazy_view_fallback_to_loaded_transition() {
    let (fut, resolver) = manual_future::<String>();
    let calls = Rc::new(Cell::new(0u32));
    let calls_loader = Rc::clone(&calls);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().child(LazyView::with_fallback(
            move || {
                calls_loader.set(calls_loader.get() + 1);
                async move {
                    let msg = fut.await;
                    Text(msg)
                }
            },
            || Text("loading..."),
        ))
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(read_child_texts(&surface, container), vec!["loading..."]);
    assert_eq!(calls.get(), 1);

    // Poll while pending: still shows fallback.
    let waker = noop_waker();
    surface.poll_work(&waker);
    surface.reconcile(FrameId(2));
    assert_eq!(read_child_texts(&surface, container), vec!["loading..."]);

    // Resolve the future: transitions cleanly to loaded view.
    resolver.resolve("loaded-panel".to_string());
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(3));
    assert_eq!(read_child_texts(&surface, container), vec!["loaded-panel"]);
    assert_eq!(calls.get(), 1);
}

#[test]
fn lazy_view_error_fallback_and_error_boundary_integration() {
    let (fut1, res1) = manual_future::<Result<&'static str, String>>();
    let (fut2, res2) = manual_future::<Result<&'static str, String>>();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(
                LazyView::try_with_fallback(
                    move || async move { fut1.await.map(Text) },
                    || Text("loading-1"),
                )
                .error_fallback(|err| Text(format!("local-err:{err}"))),
            )
            .child({
                let fut2 = RefCell::new(Some(fut2));
                ErrorBoundary::new(
                    move || {
                        let f = fut2.borrow_mut().take().expect("once");
                        LazyView::try_with_fallback(
                            move || async move { f.await.map(Text) },
                            || Text("loading-2"),
                        )
                    },
                    |report, _reset| Text(format!("boundary-err:{}", report.message)),
                )
            })
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        read_child_texts(&surface, container),
        vec!["loading-1", "loading-2"]
    );

    res1.resolve(Err("chunk-404".to_string()));
    res2.resolve(Err("chunk-500".to_string()));
    let waker = noop_waker();
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(2));

    assert_eq!(
        read_child_texts(&surface, container),
        vec!["local-err:chunk-404", "boundary-err:chunk-500"]
    );
}

#[test]
fn lazy_view_integrates_with_enclosing_suspense_boundary() {
    let (fut, resolver) = manual_future::<&'static str>();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().child(SuspenseBoundary::new(
            LazyView::new(move || async move { Text(fut.await) }),
            || Text("suspense-fallback"),
        ))
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        read_child_texts(&surface, container),
        vec!["suspense-fallback"]
    );

    resolver.resolve("suspense-resolved");
    let waker = noop_waker();
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(2));
    assert_eq!(
        read_child_texts(&surface, container),
        vec!["suspense-resolved"]
    );
}

#[test]
fn lazy_cache_loads_once_and_renders_synchronously_on_remount() {
    let (fut, resolver) = manual_future::<String>();
    let loader_calls = Rc::new(Cell::new(0u32));
    let loader_calls_c = Rc::clone(&loader_calls);
    let show_sig_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sh = Rc::clone(&show_sig_h);

    let cache = LazyCache::new(move || {
        loader_calls_c.set(loader_calls_c.get() + 1);
        async move {
            let label = fut.await;
            move || Text(label.clone())
        }
    });

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sh.borrow_mut() = Some(show);
        let cache = cache.clone();
        Node::new().child(
            Show::new(show, move || {
                LazyView::from_cached(cache.clone()).fallback(|| Text("cache-loading"))
            })
            .fallback(|| Text("hidden")),
        )
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(read_child_texts(&surface, container), vec!["cache-loading"]);
    assert_eq!(loader_calls.get(), 1);

    resolver.resolve("cached-ready".to_string());
    let waker = noop_waker();
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(2));
    assert_eq!(read_child_texts(&surface, container), vec!["cached-ready"]);
    assert_eq!(loader_calls.get(), 1);

    // Unmount and remount: must resolve synchronously on the same frame without calling loader again!
    surface.run_in_runtime(|| show_sig_h.borrow().expect("show").set(false));
    surface.reconcile(FrameId(3));
    assert_eq!(read_child_texts(&surface, container), vec!["hidden"]);

    surface.run_in_runtime(|| show_sig_h.borrow().expect("show").set(true));
    surface.reconcile(FrameId(4));
    assert_eq!(read_child_texts(&surface, container), vec!["cached-ready"]);
    assert_eq!(loader_calls.get(), 1);
}

define_split_view!(test_settings_split, "settings_panel", || Text("Settings Ready"));
define_split_view!(
    test_profile_split,
    "user-profile-1",
    |user: String| Text(format!("Profile:{user}"))
);

#[test]
fn split_chunk_and_define_split_view_resolve_synchronously_on_native() {
    let settings = test_settings_split();
    assert_eq!(settings.chunk_id(), "settings_panel");
    assert_eq!(
        settings.export_symbol().expect("valid symbol"),
        "__nv_split_settings_panel"
    );

    let profile = test_profile_split("Ada".to_string());
    assert_eq!(profile.chunk_id(), "user-profile-1");
    assert_eq!(
        profile.export_symbol().expect("valid symbol"),
        "__nv_split_user-profile-1"
    );

    // On native, both resolve synchronously on Frame 0 without mounting fallback.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(lazy_split_view!(settings, || Text("never-shown")))
            .child(profile)
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        read_child_texts(&surface, container),
        vec!["Settings Ready", "Profile:Ada"]
    );
}

#[test]
fn split_chunk_naming_constants_and_validation() {
    assert_eq!(SPLIT_SYMBOL_PREFIX, "__nv_split_");
    assert_eq!(SPLIT_HOST_OBJECT, "__nvHost");
    assert_eq!(SPLIT_HOST_FN, "loadWasmChunk");
    assert_eq!(SPLIT_CHUNK_FILE_PREFIX, "chunk_");

    assert!(is_valid_chunk_id("settings"));
    assert!(is_valid_chunk_id("charts_2d-v1"));
    assert_eq!(
        split_export_symbol("charts_2d-v1").as_deref(),
        Ok("__nv_split_charts_2d-v1")
    );

    assert!(!is_valid_chunk_id(""));
    assert_eq!(validate_chunk_id(""), Err(SplitChunkError::Empty));

    assert!(!is_valid_chunk_id("Settings"));
    assert_eq!(
        validate_chunk_id("Settings"),
        Err(SplitChunkError::InvalidChar {
            index: 0,
            byte: b'S',
        })
    );
    assert!(!is_valid_chunk_id("a/b"));
    assert!(!is_valid_chunk_id("a.b"));
    assert!(!is_valid_chunk_id("a b"));

    let too_long = "a".repeat(MAX_CHUNK_ID_LEN + 1);
    assert!(!is_valid_chunk_id(&too_long));
    assert_eq!(
        validate_chunk_id(&too_long),
        Err(SplitChunkError::TooLong {
            len: MAX_CHUNK_ID_LEN + 1,
            max: MAX_CHUNK_ID_LEN,
        })
    );
}

#[test]
fn load_wasm_chunk_deduplicates_concurrent_loads_caches_success_and_allows_retry_on_error() {
    reset_wasm_chunk_cache();
    clear_wasm_chunk_loader();

    let calls = Rc::new(Cell::new(0u32));
    let pending: Rc<RefCell<Vec<ManualResolver<Result<(), String>>>>> =
        Rc::new(RefCell::new(Vec::new()));

    let calls_c = Rc::clone(&calls);
    let pending_c = Rc::clone(&pending);
    set_wasm_chunk_loader(move |_chunk_id| {
        calls_c.set(calls_c.get() + 1);
        let (fut, resolver) = manual_future::<Result<(), String>>();
        pending_c.borrow_mut().push(resolver);
        Box::pin(fut)
    });

    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);

    // Invalid chunk_id fails immediately without invoking loader.
    let mut bad = Box::pin(load_wasm_chunk("Bad/Id"));
    assert!(matches!(bad.as_mut().poll(&mut cx), Poll::Ready(Err(_))));
    assert_eq!(calls.get(), 0);

    // Two concurrent loads for the same chunk_id trigger ONLY ONE loader invocation.
    let mut f1 = Box::pin(load_wasm_chunk("charts"));
    let mut f2 = Box::pin(load_wasm_chunk("charts"));
    assert!(matches!(f1.as_mut().poll(&mut cx), Poll::Pending));
    assert!(matches!(f2.as_mut().poll(&mut cx), Poll::Pending));
    assert_eq!(calls.get(), 1);
    assert!(!is_wasm_chunk_loaded("charts"));

    // Fail the first attempt: both waiters get Err, and chunk is NOT cached so retry works.
    pending
        .borrow_mut()
        .pop()
        .expect("resolver")
        .resolve(Err("network-offline".to_string()));
    assert_eq!(
        f1.as_mut().poll(&mut cx),
        Poll::Ready(Err("network-offline".to_string()))
    );
    assert_eq!(
        f2.as_mut().poll(&mut cx),
        Poll::Ready(Err("network-offline".to_string()))
    );
    assert!(!is_wasm_chunk_loaded("charts"));

    // Retry succeeds and caches loaded state.
    let mut f3 = Box::pin(load_wasm_chunk("charts"));
    assert!(matches!(f3.as_mut().poll(&mut cx), Poll::Pending));
    assert_eq!(calls.get(), 2);
    pending.borrow_mut().pop().expect("resolver").resolve(Ok(()));
    assert_eq!(f3.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    assert!(is_wasm_chunk_loaded("charts"));

    // Subsequent load resolves immediately from cache with zero loader calls.
    let mut f4 = Box::pin(load_wasm_chunk("charts"));
    assert_eq!(f4.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    assert_eq!(calls.get(), 2);

    clear_wasm_chunk_loader();
    reset_wasm_chunk_cache();
}
