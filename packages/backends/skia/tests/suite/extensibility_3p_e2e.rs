//! Out-of-tree 3P extensibility E2E test for `nativeview-backend-skia` (`SkiaTableSystem`).
//!
//! Proves that an external crate can define a custom `#[derive(NvTable)]` capability, paint onto
//! `PixelBuffer` via `SkiaTableRegistry`, emit zero-serialization uniform 64-byte `NvEvent`
//! records via `EventBatchBuf`, and round-trip over `NV02` with zero modifications to `nativeview-backend-skia`.

use nativeview_abi::{ColorRgba, EventBatchBuf, EventEnum, EventFlags, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    CompositorTableSystem, CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas,
    SkiaTableRegistry, SkiaTableSystem,
};
use skia_safe::{Color, Color4f, Paint, Rect};
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, TableSlot};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, EventEnum)]
enum MockMapEvent {
    PinTapped = 0,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(
    name = "acme.skia_map",
    storage = "sparse",
    flags = "publish",
    events = MockMapEvent
)]
struct MockSkiaMapTable {
    #[effect(paint)]
    pin_color: Rgba,
    #[effect(paint)]
    pin_x: f32,
    #[effect(paint)]
    pin_y: f32,
}

struct MockSkiaMapSystem;

impl CompositorTableSystem for MockSkiaMapSystem {
    fn slot(&self) -> TableSlot {
        MockSkiaMapTable::slot()
    }
}

impl SkiaTableSystem for MockSkiaMapSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<MockSkiaMapTable>(node) else {
            return false;
        };
        let c = ColorRgba::from(row.pin_color());
        let paint = Paint::new(Color4f::from(Color::from_argb(c.a, c.r, c.g, c.b)), None);
        let pin = Rect::from_xywh(row.pin_x().round(), row.pin_y().round(), 1.0, 1.0);
        target.canvas().draw_rect(pin, &paint);
        true
    }
}

#[test]
fn third_party_skia_table_system_paints_emits_events_and_roundtrips_nv02() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<MockSkiaMapTable>(node)
            .pin_color(Rgba::rgb(250, 100, 20))
            .pin_x(10.0)
            .pin_y(12.0);
        tx.commit_into(&mut changes);
    }

    // Round-trip over NV02 into a replica store.
    let mut enc = WireEncoder::default();
    let mut bytes = Vec::new();
    enc.encode(&store, &changes, &mut bytes);
    let mut replica = NodeStore::replica();
    let mut replica_changes = ChangeSet::default();
    {
        let mut rtx = replica.tx();
        WireDecoder::default().apply(&mut rtx, &bytes).unwrap();
        rtx.commit_into(&mut replica_changes);
    }

    let mut registry = SkiaTableRegistry::new();
    registry.register(MockSkiaMapSystem);

    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
    {
        let canvas = surface.canvas();
        canvas.clear(Color::BLACK);
        canvas.translate((2.0, 3.0));
        let target = PluginCanvas::new(canvas, 24.0, 24.0, Rgba::WHITE);
        let mut attached = registry.retained().attached(&replica, node);
        assert!(attached.next().expect("attached plugin").paint(&replica, node, &target));
        assert!(attached.next().is_none());
    }
    let mut buf = PixelBuffer::new(32, 32);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(12, 15), Some((250, 100, 20)));
    assert_eq!(buf.get_rgb(0, 0), Some((0, 0, 0)));

    let mut events = EventBatchBuf::new();
    events.push_event(nativeview_abi::TableEventInput { table: MockSkiaMapTable::KEY, surface: SurfaceId::ROOT, node, timestamp: TimestampUs(42), flags: EventFlags::EMPTY, payload: [99, 0, 0, 0, 0, 0] }, MockMapEvent::PinTapped, &[]);
    let view = events.as_validated();
    assert_eq!(view.len(), 1);
    let ev = view.get(0).unwrap();
    assert_eq!(ev.table(), MockSkiaMapTable::KEY);
    assert_eq!(ev.node(), node);
    assert_eq!(ev.event(), MockMapEvent::PinTapped.event_id());
    assert_eq!(ev.payload()[0], 99);
}
