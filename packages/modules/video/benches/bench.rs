//! Criterion micro-benchmarks for `nativeview-video`: Direct-FFI POD controls & `VideoPlayer` table.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::ffi::c_void;
    use std::hint::black_box;
    use std::mem::size_of;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{
        DirectHostRegistry, InterfaceId, LocalAsyncTable, NvDirectHostEnv, NvModStatus,
        SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_video::{
        box_video_host_ops, DirectVideoClient, MemoryVideo, VideoPlayer, VideoPlayerConfig,
        VideoResizeMode,
    };

    unsafe extern "C" fn bench_get_ops(
        env_ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        // SAFETY: `env_ctx` points to the live stack-allocated `DirectHostRegistry` for this bench.
        let reg = unsafe { &*(env_ctx as *const DirectHostRegistry) };
        reg.get_raw(interface_id, schema_hash, expected_size)
    }

    fn bench_video_direct_and_table(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32u32 {
            let n = tx.create();
            tx.edit::<VideoPlayer>(n)
                .session_id(nativeview_video::VideoSessionId(i + 1))
                .fit(VideoResizeMode::Contain)
                .controls(true);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let backend = Arc::new(MemoryVideo::new());
        let owned = box_video_host_ops(Arc::clone(&backend));
        let registry = DirectHostRegistry::new();
        assert_eq!(registry.register_owned(&owned), NvModStatus::Ok);
        let env = NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<NvDirectHostEnv>() as u32,
            surface: SurfaceToken::new(SurfaceId::ROOT, 1),
            env_ctx: (&registry as *const DirectHostRegistry)
                .cast_mut()
                .cast::<c_void>(),
            get_host_ops: Some(bench_get_ops),
            alloc_async_slot: None,
            cancel_async_slot: None,
            async_done: None,
            wake: None,
        };
        // SAFETY: `env` and the registered `NvModVideoHostOps` outlive `client`.
        let client = unsafe { DirectVideoClient::from_env(env, Arc::new(LocalAsyncTable::new())) }
            .expect("video client");
        let sid = client
            .create_session(VideoPlayerConfig {
                source_uri: "https://cdn.nv.dev/demo.mp4".to_owned(),
                autoplay: false,
                muted: false,
                looping: false,
                allow_background_audio: false,
                volume: 1.0,
                playback_rate: 1.0,
                progress_interval_ms: 0,
            })
            .expect("session");

        c.bench_function("video_direct_seek_and_snapshot", |b| {
            let mut pos = 0u64;
            b.iter(|| {
                pos = (pos + 250) % 60_000;
                client.seek_ms(black_box(sid), black_box(pos)).expect("seek");
                let snap = client.playback_state(black_box(sid)).expect("snapshot");
                black_box(snap.position_ms)
            });
        });

        c.bench_function("video_player_table_row_read_32", |b| {
            b.iter(|| {
                let mut sum = 0u64;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<VideoPlayer>(n) {
                        sum += row.session_id().0 as u64 + row.fit() as u64;
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_video_direct_and_table);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
