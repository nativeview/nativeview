//! `NveSceneView::commands` publication contract:
//! - Commands queued via `Transaction::command` (direct store) and `Op::Commands` (NVE2 wire)
//!   publish in order with resolved table `Key64` and contiguous `command_bytes`.
//! - Dead nodes (removed in the same transaction or in a later pump of the same tick) are filtered.
//! - Subsequent frames without new commands publish `command_count == 0` with zero stale payload.
//! - Steady-state command frames perform zero heap allocations once capacities warm.

use std::hint::black_box;
use std::sync::Mutex;

use nve_abi::{FrameId, Key64, NveTableCommand, ValidatedEvents};
use nve_engine::Viewport;
use nve_runtime::{AppFrame, RuntimeApp, RuntimeBuilder};
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};

#[path = "support/counting_alloc.rs"]
mod counting_alloc;
use counting_alloc::count_allocs;

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[derive(NveTable)]
#[nve_table(name = "nve.test_cmd_table", storage = "sparse", flags = "publish")]
struct CmdTable {
    #[effect(paint)]
    #[expect(dead_code)]
    pub active: bool,
}

struct CommandApp {
    store: NodeStore,
    changes: ChangeSet,
    step: u32,
    node_a: NodeId,
    node_b: NodeId,
    pending_pumps: u32,
}

impl CommandApp {
    fn new() -> Self {
        Self {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            step: 0,
            node_a: NodeId::NULL,
            node_b: NodeId::NULL,
            pending_pumps: 0,
        }
    }
}

impl RuntimeApp for CommandApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        self.step += 1;
        let mut tx = self.store.tx();
        match self.step {
            // Frame 1: create two nodes and queue commands on both.
            1 => {
                self.node_a = tx.create();
                self.node_b = tx.create();
                tx.set_children(NodeId::ROOT, &[self.node_a, self.node_b]);
                tx.edit::<CmdTable>(self.node_a).active(true);
                tx.edit::<CmdTable>(self.node_b).active(true);
                tx.command::<CmdTable>(self.node_a, 1, b"https://a.example");
                tx.command::<CmdTable>(self.node_b, 2, &[]);
                tx.commit_into(&mut self.changes);
                AppFrame::Direct {
                    changes: &self.changes,
                }
            }
            // Frame 2 (multi-pump tick): pump 1 commands node_a & node_b; pump 2 removes node_a.
            2 => {
                tx.command::<CmdTable>(self.node_a, 10, b"doomed");
                tx.command::<CmdTable>(self.node_b, 11, b"alive");
                tx.commit_into(&mut self.changes);
                self.pending_pumps = 1;
                AppFrame::Direct {
                    changes: &self.changes,
                }
            }
            3 => {
                tx.remove(self.node_a);
                tx.commit_into(&mut self.changes);
                AppFrame::Direct {
                    changes: &self.changes,
                }
            }
            // Frame 3: edit without commands -> published commands must clear.
            4 => {
                tx.edit::<CmdTable>(self.node_b).active(false);
                tx.commit_into(&mut self.changes);
                AppFrame::Direct {
                    changes: &self.changes,
                }
            }
            _ => AppFrame::Clean,
        }
    }

    fn poll_async_work(&mut self) -> bool {
        if self.pending_pumps > 0 {
            self.pending_pumps -= 1;
            true
        } else {
            false
        }
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        true
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

fn read_commands(view: &nve_abi::NveSceneView) -> Vec<(Key64, u32, u32, Vec<u8>)> {
    let cmds: &[NveTableCommand] = if view.command_count == 0 {
        &[]
    } else {
        // SAFETY: `view` is borrowed from a live `SceneReadGuard` whose `commands` slab holds `command_count` items.
        unsafe { core::slice::from_raw_parts(view.commands, view.command_count as usize) }
    };
    let bytes: &[u8] = if view.command_bytes_len.raw() == 0 {
        &[]
    } else {
        // SAFETY: `view` is borrowed from a live `SceneReadGuard` whose `command_bytes` slab holds `command_bytes_len` bytes.
        unsafe {
            core::slice::from_raw_parts(view.command_bytes, view.command_bytes_len.as_usize())
        }
    };
    cmds.iter()
        .map(|c| {
            let key = Key64((c.table_key_lo as u64) | ((c.table_key_hi as u64) << 32));
            let off = c.payload_off.as_usize();
            let len = c.payload_len.as_usize();
            (key, c.node.raw(), c.op, bytes[off..off + len].to_vec())
        })
        .collect()
}

#[test]
fn published_commands_preserve_order_filter_dead_nodes_and_clear_next_frame() {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        })
        .app(Box::new(CommandApp::new()))
        .build();

    // Frame 1: two live commands published in order.
    assert!(rt.tick(0.0).unwrap());
    let expected_key = CmdTable::DESC.key;
    {
        let guard = rt.acquire_scene().unwrap();
        let cmds = read_commands(guard.view());
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0].0, expected_key);
        assert_eq!(cmds[0].2, 1);
        assert_eq!(cmds[0].3, b"https://a.example");
        assert_eq!(cmds[1].0, expected_key);
        assert_eq!(cmds[1].2, 2);
        assert!(cmds[1].3.is_empty());
        assert_ne!(cmds[0].1, cmds[1].1);
    }

    // Trigger next tick via empty-safe re-render request: multi-pump removes node_a, so only node_b survives.
    let mut ev = nve_abi::EventBatchBuf::new();
    ev.push_focus(
        nve_abi::SurfaceId::new(1, 0),
        NodeId::ROOT,
        nve_abi::TimestampUs(1),
    );
    assert!(rt.dispatch_events(ev.as_validated()).unwrap());
    assert!(rt.tick(0.0).unwrap());
    {
        let guard = rt.acquire_scene().unwrap();
        let cmds = read_commands(guard.view());
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].0, expected_key);
        assert_eq!(cmds[0].2, 11);
        assert_eq!(cmds[0].3, b"alive");
    }

    // Next tick has no commands -> command_count returns to 0.
    assert!(rt.dispatch_events(ev.as_validated()).unwrap());
    assert!(rt.tick(0.0).unwrap());
    {
        let guard = rt.acquire_scene().unwrap();
        assert_eq!(guard.view().command_count, 0);
        assert_eq!(guard.view().command_bytes_len.raw(), 0);
        assert!(guard.view().commands.is_null());
        assert!(guard.view().command_bytes.is_null());
    }
}

#[test]
fn wire_submitted_commands_publish_with_dynamic_table_key() {
    let mut src = NodeStore::new();
    let mut enc = nve_store::wire::WireEncoder::default();
    let mut changes = ChangeSet::default();
    let mut frame_bytes = Vec::new();

    let mut tx = src.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<CmdTable>(n).active(true);
    tx.command::<CmdTable>(n, 42, b"wire-payload");
    tx.commit_into(&mut changes);
    enc.encode(&src, &changes, &mut frame_bytes);

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        })
        .build();
    rt.submit_nve2(&frame_bytes).unwrap();
    let guard = rt.acquire_scene().unwrap();
    let cmds = read_commands(guard.view());
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].0, CmdTable::DESC.key);
    assert_eq!(cmds[0].1, n.raw());
    assert_eq!(cmds[0].2, 42);
    assert_eq!(cmds[0].3, b"wire-payload");
}

struct SteadyCommandApp {
    store: NodeStore,
    changes: ChangeSet,
    target: NodeId,
    step: u32,
}

impl SteadyCommandApp {
    fn new() -> Self {
        Self {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            target: NodeId::NULL,
            step: 0,
        }
    }
}

impl RuntimeApp for SteadyCommandApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        self.step = self.step.wrapping_add(1);
        let mut tx = self.store.tx();
        if self.target == NodeId::NULL {
            self.target = tx.create();
            tx.set_children(NodeId::ROOT, &[self.target]);
            tx.edit::<CmdTable>(self.target).active(true);
        }
        tx.command::<CmdTable>(self.target, 1, b"https://steady.example/video");
        tx.command::<CmdTable>(self.target, 3, &self.step.to_le_bytes());
        tx.commit_into(&mut self.changes);
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        true
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

#[test]
fn steady_state_command_frames_perform_zero_heap_allocations() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control probe: prove CountingAlloc observes real heap allocations on this thread.
    let (_, probe_allocs) = count_allocs(|| black_box(Vec::<u8>::with_capacity(64)));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive probe must observe >= 1 heap allocation"
    );

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        })
        .app(Box::new(SteadyCommandApp::new()))
        .build();

    let mut ev = nve_abi::EventBatchBuf::new();
    ev.push_focus(
        nve_abi::SurfaceId::new(1, 0),
        NodeId::ROOT,
        nve_abi::TimestampUs(1),
    );

    // Warm up internal command slab capacities across several ticks.
    assert!(rt.tick(0.0).unwrap());
    for _ in 0..4 {
        assert!(rt.dispatch_events(ev.as_validated()).unwrap());
        assert!(rt.tick(0.0).unwrap());
    }

    let expected_key = CmdTable::DESC.key;
    const STEADY_ITERS: usize = 20;
    let ((total_cmds, total_bytes), allocs) = count_allocs(|| {
        let mut delivered_cmds = 0usize;
        let mut delivered_bytes = 0usize;
        for _ in 0..STEADY_ITERS {
            assert!(rt.dispatch_events(ev.as_validated()).unwrap());
            assert!(rt.tick(0.0).unwrap());
            let guard = rt.acquire_scene().unwrap();
            let view = guard.view();
            assert_eq!(view.command_count, 2);
            // SAFETY: `view` borrows the live `SceneReadGuard` command & payload slabs.
            let cmds = unsafe {
                core::slice::from_raw_parts(view.commands, view.command_count as usize)
            };
            // SAFETY: `view.command_bytes` holds `command_bytes_len` valid bytes.
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    view.command_bytes,
                    view.command_bytes_len.as_usize(),
                )
            };
            for cmd in cmds {
                let key = Key64((cmd.table_key_lo as u64) | ((cmd.table_key_hi as u64) << 32));
                assert_eq!(key, expected_key);
                let off = cmd.payload_off.as_usize();
                let len = cmd.payload_len.as_usize();
                let payload = black_box(&bytes[off..off + len]);
                delivered_bytes += payload.len();
                delivered_cmds += 1;
            }
        }
        (delivered_cmds, delivered_bytes)
    });

    assert_eq!(
        allocs, 0,
        "steady-state command publication must perform 0 heap allocations, saw {allocs}"
    );
    assert_eq!(black_box(total_cmds), STEADY_ITERS * 2);
    assert_eq!(
        black_box(total_bytes),
        STEADY_ITERS * (b"https://steady.example/video".len() + core::mem::size_of::<u32>())
    );
}
