use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Arc;

use nve_abi::{
    DirectHostRegistry, InterfaceId, LocalAsyncTable, NveDirectHostEnv, NveModStatus, SurfaceId,
    SurfaceToken, NVE_DIRECT_ABI_VERSION,
};
use nve_test_support::{assert_counts_only_this_thread, count_allocs};
use nve_video::{
    box_video_backend_host_ops, DirectVideoClient, MemoryVideo, VideoPlayerConfig,
};

nve_test_support::install_counting_allocator!();

unsafe extern "C" fn test_get_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    // SAFETY: `env_ctx` points to the live stack-allocated `DirectHostRegistry` for this test.
    let reg = unsafe { &*(env_ctx as *const DirectHostRegistry) };
    reg.get_raw(interface_id, schema_hash, expected_size)
}

#[test]
fn direct_video_pod_hot_paths_are_zero_alloc_with_positive_control() {
    assert_counts_only_this_thread();
    let (len, ctrl_allocs) = count_allocs(|| std::hint::black_box(vec![7u8; 32]).len());
    assert_eq!(len, 32);
    assert!(ctrl_allocs > 0, "positive control must record heap allocation");

    let backend = Arc::new(MemoryVideo::new());
    let owned = box_video_backend_host_ops(Arc::clone(&backend));
    let registry = DirectHostRegistry::new();
    assert_eq!(registry.register_owned(&owned), NveModStatus::Ok);

    let surface = SurfaceToken::new(SurfaceId::ROOT, 1);
    let env = NveDirectHostEnv {
        abi_version: NVE_DIRECT_ABI_VERSION,
        struct_size: size_of::<NveDirectHostEnv>() as u32,
        surface,
        env_ctx: (&registry as *const DirectHostRegistry)
            .cast_mut()
            .cast::<c_void>(),
        get_host_ops: Some(test_get_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };
    // SAFETY: `env` and the registered `NveModVideoHostOps` outlive `client`.
    let client = unsafe { DirectVideoClient::from_env(env, Arc::new(LocalAsyncTable::new())) }
        .expect("video client");

    let sid = client
        .create_session(VideoPlayerConfig {
            source_uri: "https://cdn.nve.dev/demo.mp4".to_owned(),
            autoplay: false,
            muted: false,
            looping: false,
            allow_background_audio: false,
            volume: 1.0,
            playback_rate: 1.0,
            progress_interval_ms: 0,
        })
        .expect("create_session");

    let (caps, caps_allocs) = count_allocs(|| client.capabilities().expect("caps"));
    assert!(caps.supported);
    assert_eq!(caps_allocs, 0, "capabilities must be 0-alloc");

    let (_, seek_allocs) = count_allocs(|| {
        for ms in 0..32u64 {
            client.seek_ms(sid, ms * 500).expect("seek");
        }
    });
    assert_eq!(seek_allocs, 0, "seek_ms scrubber drag must be 0-alloc");

    let (_, controls_allocs) = count_allocs(|| {
        client.set_volume(sid, 0.5).expect("volume");
        client.set_muted(sid, true).expect("muted");
        client.set_looping(sid, true).expect("looping");
        client.set_playback_rate(sid, 1.5).expect("rate");
        client.set_allow_background_audio(sid, true).expect("bg");
        client.set_progress_interval_ms(sid, 250).expect("interval");
    });
    assert_eq!(controls_allocs, 0, "POD control setters must be 0-alloc");

    let (snap, snap_allocs) = count_allocs(|| client.playback_state(sid).expect("state"));
    assert_eq!(snap.position_ms, 31 * 500);
    assert_eq!(snap_allocs, 0, "playback_state POD snapshot must be 0-alloc");
}
