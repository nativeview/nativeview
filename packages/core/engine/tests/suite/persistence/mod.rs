//! Comprehensive tests and thread-local `CountingAlloc` O(1)-allocation guards for
//! `Frame0File` (`frame0.nv02`) and atomic `StateFile` (`state.nv`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use std::path::Path;

use nativeview_tables::tables::{
    EventSet, Interaction, InteractionEvent, Layout, TextContent, Typography, Visual, core_realization_order,
    core_tables_schema_hash,
};
use nativeview_engine::{
    BackendApplyStats, BackendError, FRAME0_FOOTER_SIZE, Frame0File, Frame0Meta, Frame0Miss,
    PersistenceError, STATE_FILE_HEADER_SIZE, StateFile, StoreBackend, StoreWireReplica, Viewport,
    create_file_atomic_if_absent, write_file_atomic,
};
use nativeview_store::wire::{MAGIC as NV02_MAGIC, VERSION as NV02_VERSION, WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RealizationOrder, Rgba};

use nativeview_test_support::count_allocs;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_file(name: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "nv_engine_persist_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

struct CountingBackend {
    commits: usize,
    last_live: usize,
}

impl StoreBackend for CountingBackend {
    fn name(&self) -> &'static str {
        "counting-test"
    }

    fn set_viewport(&mut self, _surface_id: nativeview_abi::SurfaceId, _viewport: Viewport) {}

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        self.commits += 1;
        self.last_live = store.stats().live_nodes;
        Ok(BackendApplyStats {
            op_count: changes.created.len() as u32 + changes.removed.len() as u32,
            mutation_count: changes.created.len() as u32 + changes.removed.len() as u32,
            decode_us: nativeview_abi::DurationUs::ZERO,
            layout_us: nativeview_abi::DurationUs::ZERO,
            diff_us: nativeview_abi::DurationUs::ZERO,
            mount_us: nativeview_abi::DurationUs::ZERO,
        })
    }

    fn reset(&mut self) {
        self.last_live = 0;
    }
}

fn build_store(node_count: usize) -> NodeStore {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let mut kids = Vec::with_capacity(node_count);
    for i in 0..node_count {
        let mut nm = tx.spawn();
        nm.edit::<Layout>()
            .width(Length::points(200.0))
            .height(Length::points(32.0));
        nm.edit::<Visual>()
            .background(Rgba::rgb((i & 0xFF) as u8, 40, 60))
            .border_radius(8.0)
            .opacity(1.0);
        if i % 2 == 0 {
            nm.edit::<Typography>()
                .font_size(14.0)
                .color(Rgba::rgb(240, 244, 248));
            nm.edit::<TextContent>().text("Frame0 Label");
        }
        if i % 4 == 0 {
            nm.edit::<Interaction>().listeners(EventSet::one(InteractionEvent::Press));
        }
        kids.push(nm.id());
    }
    tx.set_children(NodeId::ROOT, &kids);
    tx.commit_into(&mut ChangeSet::default());
    store
}


fn sign_frame0_payload(payload: &[u8], node_count: u32, meta: Frame0Meta) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + FRAME0_FOOTER_SIZE);
    out.extend_from_slice(payload);
    let start = out.len();
    out.extend_from_slice(&node_count.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&meta.table_schema_hash.to_le_bytes());
    out.extend_from_slice(&meta.app_build_id.0.to_le_bytes());
    out.extend_from_slice(&meta.env_hash.to_le_bytes());
    let hash = nativeview_abi::xxh64(&out[..start + 32], 0x4E56_4546_524D_3032);
    out.extend_from_slice(&hash.to_le_bytes());
    out
}

fn minimal_nv02_header(frame: u64, op_count: u32, total_words: u32) -> Vec<u8> {
    let mut hdr = Vec::with_capacity(24);
    hdr.extend_from_slice(&NV02_MAGIC.to_le_bytes());
    hdr.extend_from_slice(&NV02_VERSION.to_le_bytes());
    hdr.extend_from_slice(&0u16.to_le_bytes());
    hdr.extend_from_slice(&frame.to_le_bytes());
    hdr.extend_from_slice(&op_count.to_le_bytes());
    hdr.extend_from_slice(&total_words.to_le_bytes());
    hdr
}


mod hostile_and_atomic;
mod roundtrip;
