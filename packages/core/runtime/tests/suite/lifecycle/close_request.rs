//! Runtime close-request routing ([INV:close-request-single-path]): after an app reports an
//! unconsumed `Escape` / `GoBack` key down (`RuntimeApp::take_close_request`), `SurfaceRuntime`
//! dispatches exactly one target-only `Custom "close"` (`NO_BUBBLE`) to the topmost open overlay
//! that owns close requests, in the same `dispatch_events` call, with zero steady-state
//! allocations.


use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_test_support::count_allocs;
use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs, ValidatedEvents};
use nativeview_engine::Viewport;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, OverlayLayer};

/// What the app saw: `close` targets, close-request keys, and every event's node.
#[derive(Default)]
struct Log {
    closes: Mutex<Vec<(NodeId, EventFlags)>>,
    close_count: AtomicUsize,
    /// Timestamps of the routed `close` events (the triggering close key's).
    close_times: Mutex<Vec<u64>>,
    /// Keys the app saw before the first `close`.
    keys_before_close: Mutex<Vec<String>>,
    /// Timestamp of a close key the app consumes (a listener closed its own popup); 0: none.
    consume_at: AtomicU64,
}

struct CloseApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
    log: Arc<Log>,
    /// Report every close-key down as unconsumed (a surface with no consuming listener).
    report: bool,
    /// Close (clear `OPEN` on) the overlay a `close` targets, like a component's `onclose`.
    close_on_request: bool,
    close_request: bool,
}

impl RuntimeApp for CloseApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !std::mem::take(&mut self.dirty) {
            return AppFrame::Clean;
        }
        AppFrame::Direct { changes: &self.changes }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut changed = false;
        for ev in events.iter() {
            let consumed = ev.timestamp().0 == self.log.consume_at.load(Ordering::Relaxed);
            self.close_request |= self.report && ev.is_close_request_key_down() && !consumed;
            if ev.interaction() == Some(InteractionEvent::KeyDown)
                && self.close_on_request
                && self.log.close_count.load(Ordering::Relaxed) == 0
            {
                self.log.keys_before_close.lock().expect("close log").push(ev.key().to_owned());
            }
            if ev.is_custom() && ev.custom_name() == "close" {
                self.log.close_count.fetch_add(1, Ordering::Relaxed);
                if self.close_on_request {
                    self.log.close_times.lock().expect("close log").push(ev.timestamp().0);
                    self.log.closes.lock().expect("close log").push((ev.node(), ev.flags()));
                    self.changes = ChangeSet::default();
                    let mut tx = self.store.tx();
                    tx.edit::<Overlay>(ev.node()).options(OverlayFlags::CLOSE_ON_ESCAPE);
                    tx.commit_into(&mut self.changes);
                    self.dirty = true;
                    changed = true;
                }
            }
        }
        changed
    }

    fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

/// Mounts `ROOT -> [dialog, top]`: an escapable modal dialog under a top overlay built by `top`.
fn mount(
    top: OverlayFlags,
    top_layer: OverlayLayer,
    report: bool,
    close_on_request: bool,
) -> (SurfaceRuntime, Arc<Log>, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (dialog, upper) = {
        let mut tx = store.tx();
        let dialog = tx.create();
        let upper = tx.create();
        for (id, layer, flags) in [
            (dialog, OverlayLayer::Modal, OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE),
            (upper, top_layer, top),
        ] {
            tx.edit::<Layout>(id).width(Length::points(120.0)).height(Length::points(80.0));
            tx.edit::<Overlay>(id).layer(layer).options(flags);
        }
        tx.set_children(NodeId::ROOT, &[dialog, upper]);
        tx.commit_into(&mut changes);
        (dialog, upper)
    };
    let log = Arc::new(Log::default());
    let app = CloseApp {
        store,
        changes,
        dirty: true,
        log: log.clone(),
        report,
        close_on_request,
        close_request: false,
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    assert!(rt.tick(0.016).expect("mount"));
    (rt, log, dialog, upper)
}

fn key_batch(key: &str, flags: EventFlags) -> EventBatchBuf {
    let mut b = EventBatchBuf::with_capacity(2, 32);
    b.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(7), key, code: key, flags, key_code: 0 });
    b
}

/// Dispatches `batch`, then commits the frame the app's `onclose` dirtied (the runtime renders
/// on the next tick). Returns whether the dispatch dirtied the app.
fn dispatch(rt: &mut SurfaceRuntime, batch: &EventBatchBuf) -> bool {
    let changed = rt.dispatch_events(batch.as_validated()).expect("dispatch");
    rt.tick(0.016).expect("tick");
    changed
}

fn closes(log: &Log) -> Vec<(NodeId, EventFlags)> {
    std::mem::take(&mut *log.closes.lock().expect("close log"))
}

#[test]
fn escape_closes_the_topmost_escapable_overlay_once_per_dispatch() {
    let escapable = OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE;
    let (mut rt, log, dialog, popover) = mount(escapable, OverlayLayer::Popover, true, true);

    // Popover paints above the modal dialog: it closes first, then the dialog, then nothing.
    let mut esc = key_batch("Escape", EventFlags::EMPTY);
    esc.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(8), key: "GoBack", code: "", flags: EventFlags::EMPTY, key_code: 0 });
    assert!(dispatch(&mut rt, &esc));
    let first = closes(&log);
    assert_eq!(first.len(), 1, "two close keys in one batch coalesce into one close: {first:?}");
    assert_eq!(first[0].0, popover);
    assert!(first[0].1.contains(EventFlags::NO_BUBBLE), "close is target-only");
    assert_eq!(rt.acquire_scene().expect("acquire").view().overlay_count, 1, "the popover closed");

    // Holding Escape: auto-repeats never close the next overlay.
    for _ in 0..3 {
        assert!(!dispatch(&mut rt, &key_batch("Escape", EventFlags::MOD_REPEAT)));
    }
    assert!(closes(&log).is_empty(), "an auto-repeat is no close request");
    assert_eq!(rt.acquire_scene().expect("acquire").view().overlay_count, 1, "the dialog stays open");

    assert!(dispatch(&mut rt, &key_batch("GoBack", EventFlags::EMPTY)));
    assert_eq!(closes(&log), [(dialog, first[0].1)]);
    assert_eq!(rt.acquire_scene().expect("acquire").view().overlay_count, 0);

    assert!(!dispatch(&mut rt, &key_batch("Escape", EventFlags::EMPTY)));
    assert!(closes(&log).is_empty(), "no open overlay, no close");
}

#[test]
fn composing_and_non_close_keys_and_unreported_requests_close_nothing() {
    let escapable = OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE;
    let (mut rt, log, ..) = mount(escapable, OverlayLayer::Popover, true, true);
    for (key, flags) in [
        ("Escape", EventFlags::COMPOSING),
        ("Escape", EventFlags::MOD_REPEAT),
        ("GoBack", EventFlags::MOD_REPEAT),
        // Only the W3C key values: the legacy IE/Edge `Esc` spelling is no close key.
        ("Esc", EventFlags::EMPTY),
        ("Backspace", EventFlags::EMPTY),
        ("Enter", EventFlags::EMPTY),
    ] {
        assert!(!dispatch(&mut rt, &key_batch(key, flags)));
    }
    assert!(closes(&log).is_empty());

    // The app consumed the key (its surface reports no request): nothing closes.
    let (mut rt, log, ..) = mount(escapable, OverlayLayer::Popover, false, true);
    assert!(!dispatch(&mut rt, &key_batch("Escape", EventFlags::EMPTY)));
    assert!(closes(&log).is_empty());
}

#[test]
fn non_escapable_modal_on_top_swallows_the_request() {
    // `closedby="none"` alert over the escapable dialog: the alert owns the request and does not
    // close, so the dialog beneath it must not close either.
    let (mut rt, log, ..) = mount(OverlayFlags::OPEN, OverlayLayer::Modal, true, true);
    assert!(!dispatch(&mut rt, &key_batch("Escape", EventFlags::EMPTY)));
    assert_eq!(log.close_count.load(Ordering::Relaxed), 0);

    // A non-escapable, non-modal popover is skipped: the dialog beneath it closes.
    let (mut rt, log, dialog, _) = mount(OverlayFlags::OPEN, OverlayLayer::Popover, true, true);
    assert!(dispatch(&mut rt, &key_batch("Escape", EventFlags::EMPTY)));
    assert_eq!(closes(&log).iter().map(|c| c.0).collect::<Vec<_>>(), [dialog]);
}

/// A `close` reaches the app right after its key, before the keys typed after it.
#[test]
fn the_close_precedes_later_keys_of_the_same_batch() {
    let escapable = OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE;
    let (mut rt, log, ..) = mount(escapable, OverlayLayer::Popover, true, true);
    let mut batch = EventBatchBuf::with_capacity(2, 32);
    for (ts, key) in [(7, "Escape"), (8, "a")] {
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(ts), key, code: key, flags: EventFlags::EMPTY, key_code: 0 });
    }
    assert!(dispatch(&mut rt, &batch));
    assert_eq!(*log.keys_before_close.lock().expect("close log"), ["Escape"]);
}

/// The routed `close` names the unconsumed close key (its timestamp), not the batch's last
/// close key: a consumed key before or after it changes nothing.
#[test]
fn the_close_follows_the_unconsumed_close_key_of_a_batch() {
    let escapable = OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE;
    for (consumed, unconsumed) in [(7, 8), (8, 7)] {
        let (mut rt, log, _, popover) = mount(escapable, OverlayLayer::Popover, true, true);
        log.consume_at.store(consumed, Ordering::Relaxed);
        let mut batch = EventBatchBuf::with_capacity(3, 32);
        for ts in [7, 8] {
            batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(ts), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 0 });
        }
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(9), key: "a", code: "KeyA", flags: EventFlags::EMPTY, key_code: 0 });
        assert!(dispatch(&mut rt, &batch));
        assert_eq!(*log.close_times.lock().expect("close log"), [unconsumed], "consumed key at {consumed}");
        assert_eq!(closes(&log).iter().map(|c| c.0).collect::<Vec<_>>(), [popover], "one close per batch");

        // Both consumed: nothing closes.
        let (mut rt, log, ..) = mount(escapable, OverlayLayer::Popover, true, true);
        log.consume_at.store(7, Ordering::Relaxed);
        assert!(!dispatch(&mut rt, &key_batch("Escape", EventFlags::EMPTY)));
        assert_eq!(log.close_count.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn close_request_routing_is_zero_alloc_in_steady_state() {
    // The app ignores `close` (a vetoing `onclose`), so every Escape routes a close again without
    // changing the scene.
    let escapable = OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE;
    let (mut rt, log, ..) = mount(escapable, OverlayLayer::Popover, true, false);
    let routed = key_batch("Escape", EventFlags::EMPTY);
    let unrouted = key_batch("Tab", EventFlags::EMPTY);
    for _ in 0..2 {
        rt.dispatch_events(routed.as_validated()).expect("warm");
        rt.dispatch_events(unrouted.as_validated()).expect("warm");
    }
    let before = log.close_count.load(Ordering::Relaxed);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..8 {
            rt.dispatch_events(routed.as_validated()).expect("dispatch");
            rt.dispatch_events(unrouted.as_validated()).expect("dispatch");
        }
    });
    assert_eq!(log.close_count.load(Ordering::Relaxed) - before, 8, "every Escape routed one close");
    assert_eq!(allocs, 0, "close-request routing allocated");

    // Positive control: the counter sees allocations on this thread.
    let (v, allocs) = count_allocs(|| vec![1u8; 64]);
    assert_eq!(v.len(), 64);
    assert!(allocs > 0);
}
