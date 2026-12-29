use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_store::NodeId;
use nativeview_tables::tables::{Scroll, ScrollAxes};
use nativeview_view::{Node, ReactiveSurface, ScrollProps};

fn find_scroll_node(surface: &ReactiveSurface) -> NodeId {
    let store = surface.store();
    let mut stack = vec![NodeId::ROOT];
    let mut found = None;
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT && store.has::<Scroll>(id) {
            found = Some(id);
            break;
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    found.expect("no Scroll node found")
}

fn dispatch_scroll(surface: &mut ReactiveSurface, sid: SurfaceId, node: NodeId, x: f32, y: f32) {
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: sid,
        node,
        timestamp: TimestampUs(1000),
        x,
        y,
        content_width: 2000.0,
        content_height: 4000.0,
    });
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn scroll_props_persists_and_restores_offset_by_default() {
    let sid1 = SurfaceId::from_raw_or_null(1);
    let mut surface = ReactiveSurface::new(sid1, || {
        Node::new().with(ScrollProps::new().axes(ScrollAxes::Both))
    });
    let _ = surface.reconcile(FrameId(1));

    let scroll_node = find_scroll_node(&surface);
    let sc0 = surface.store().try_row::<Scroll>(scroll_node).unwrap();
    assert_eq!(sc0.requested_scroll_seq(), 0);

    dispatch_scroll(&mut surface, sid1, scroll_node, 18.0, 320.0);

    let snap = surface.dump_persisted_state();

    let sid2 = SurfaceId::from_raw_or_null(2);
    let mut restored = ReactiveSurface::with_state_snapshot(sid2, &snap, || {
        Node::new().with(ScrollProps::new().axes(ScrollAxes::Both))
    })
    .expect("valid snapshot");
    let _ = restored.reconcile(FrameId(1));

    let rnode = find_scroll_node(&restored);
    let sc1 = restored.store().try_row::<Scroll>(rnode).unwrap();
    assert_eq!(sc1.requested_scroll_x(), Some(18.0));
    assert_eq!(sc1.requested_scroll_y(), Some(320.0));
    assert_eq!(sc1.requested_scroll_seq(), 1);
}

#[test]
fn scroll_props_restore_scroll_false_opts_out() {
    let sid1 = SurfaceId::from_raw_or_null(1);
    let mut surface = ReactiveSurface::new(sid1, || {
        Node::new().with(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
                .restore_scroll(false),
        )
    });
    let _ = surface.reconcile(FrameId(1));

    let scroll_node = find_scroll_node(&surface);
    dispatch_scroll(&mut surface, sid1, scroll_node, 0.0, 500.0);

    let snap = surface.dump_persisted_state();

    let sid2 = SurfaceId::from_raw_or_null(2);
    let mut restored = ReactiveSurface::with_state_snapshot(sid2, &snap, || {
        Node::new().with(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
                .restore_scroll(false),
        )
    })
    .expect("valid snapshot");
    let _ = restored.reconcile(FrameId(1));

    let rnode = find_scroll_node(&restored);
    let sc1 = restored.store().try_row::<Scroll>(rnode).unwrap();
    assert_eq!(sc1.requested_scroll_seq(), 0);
}
