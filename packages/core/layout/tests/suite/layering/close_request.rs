//! [`LaidOutScene::try_dispatch_routing_close_request`], the funnel of every host that owns a scene
//! itself ([INV:close-request-single-path]).

use nativeview_abi::{DispatchResult, EventBatchBuf, EventFlags, KeyEventInput, SurfaceId, TimestampUs, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, OverlayLayer};

fn scene_with_open_dialog() -> (LaidOutScene<TaffyStoreLayout>, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let dialog = tx.create();
    tx.edit::<Layout>(dialog).width(Length::points(120.0)).height(Length::points(80.0));
    tx.edit::<Overlay>(dialog)
        .layer(OverlayLayer::Modal)
        .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
    tx.set_children(NodeId::ROOT, &[dialog]);
    tx.commit_into(&mut changes);
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    (scene, dialog)
}

fn keys(keys: &[(u64, &str)]) -> EventBatchBuf {
    let mut batch = EventBatchBuf::new();
    for &(ts, key) in keys {
        batch.push_key_down(KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(ts), key, code: key, flags: EventFlags::EMPTY, key_code: 0 });
    }
    batch
}

/// What the app received, in order: a key, or `close` with its target.
fn record(log: &mut Vec<(u64, String, NodeId)>, events: ValidatedEvents<'_>) {
    for ev in events.iter() {
        let name = if ev.is_custom() { ev.custom_name() } else { ev.key() };
        log.push((ev.timestamp().0, name.to_owned(), ev.node()));
    }
}

/// Dispatches to an app that leaves every close key unconsumed except the one at `consumed`.
fn route(batch: &EventBatchBuf, consumed: u64) -> (bool, Vec<(u64, String, NodeId)>, NodeId) {
    let (scene, dialog) = scene_with_open_dialog();
    let mut log = Vec::new();
    let dirty = scene.dispatch_routing_close_request(batch.as_validated(), &mut EventBatchBuf::new(), |part| {
        record(&mut log, part);
        let close = part.iter().any(|ev| ev.is_close_request_key_down() && ev.timestamp().0 != consumed);
        DispatchResult::new(part.iter().any(|ev| ev.is_custom()), close)
    });
    (dirty, log, dialog)
}

#[test]
fn the_close_follows_its_key_and_precedes_the_next_one() {
    let (dirty, log, dialog) = route(&keys(&[(1, "a"), (2, "Escape"), (3, "b")]), 0);
    assert!(dirty);
    let seen: Vec<_> = log.iter().map(|(ts, name, _)| (*ts, name.as_str())).collect();
    assert_eq!(seen, [(1, "a"), (2, "Escape"), (2, "close"), (3, "b")]);
    assert_eq!(log[2].2, dialog);
}

#[test]
fn two_close_keys_close_once_for_the_first_unconsumed_one() {
    for (consumed, closes_at) in [(0, 7), (7, 8), (8, 7)] {
        let (_, log, _) = route(&keys(&[(7, "Escape"), (8, "GoBack")]), consumed);
        let closes: Vec<u64> = log.iter().filter(|(_, name, _)| name == "close").map(|(ts, ..)| *ts).collect();
        assert_eq!(closes, [closes_at], "key consumed at {consumed}");
    }
}

#[test]
fn an_error_ends_the_batch_even_while_dispatching_the_close() {
    let (scene, _) = scene_with_open_dialog();
    let batch = keys(&[(1, "Escape"), (2, "a")]);
    for failing in ["Escape", "close"] {
        let mut log = Vec::new();
        let res = scene.try_dispatch_routing_close_request(batch.as_validated(), &mut EventBatchBuf::new(), |part| {
            record(&mut log, part);
            if log.last().is_some_and(|(_, name, _)| name == failing) {
                return Err(());
            }
            Ok(DispatchResult::new(false, part.iter().any(|ev| ev.is_close_request_key_down())))
        });
        assert_eq!(res, Err(()));
        assert_eq!(log.last().unwrap().1, failing, "nothing is dispatched after the error");
    }
}
