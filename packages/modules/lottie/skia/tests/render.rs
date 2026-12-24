use std::time::Duration;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend, SkiaTableSystem};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_lottie::{LottieAsset, LottieLoopMode, LottieSpec};
use nativeview_lottie_skia::LottieSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};

const CHECKMARK_JSON: &str = r#"{
  "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 120,
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[60,60]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": [{
      "ty": "gr",
      "it": [
        {"ty":"sh","ks":{"a":0,"k":{"v":[[-32,4],[-8,28],[36,-24]],"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]],"c":false}}},
        {"ty":"st","c":{"a":0,"k":[0.13,0.77,0.37,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":12},"lc":2,"lj":2,"ml":4},
        {"ty":"tm","s":{"a":0,"k":0},"e":{"a":1,"k":[{"t":0,"s":[0]},{"t":60,"s":[100]}]},"o":{"a":0,"k":0},"m":1},
        {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
      ]
    }]
  }]
}"#;

fn count_bright_pixels(buf: &PixelBuffer, w: u32, h: u32) -> usize {
    let mut n = 0usize;
    for y in 0..h {
        for x in 0..w {
            if let Some((r, g, b)) = buf.get_rgb(x, y)
                && (r > 15 || g > 15 || b > 15)
            {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn skia_scrub_renders_distinct_frames_and_idles_at_rest() {
    register_core_tables();
    let asset = LottieAsset::from_json(CHECKMARK_JSON).expect("parse checkmark");
    let sys = LottieSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    let node = tx.create();
    tx.edit::<Layout>(node)
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    LottieSpec::new(asset.clone())
        .progress(Some(0.0))
        .apply_to(&mut tx, node);
    tx.set_children(NodeId::ROOT, &[node]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("commit 0%");

    let mut surface = CpuSkiaSurface::new_with_scale(160, 160, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 160);

    let render = |backend: &SkiaBackend, store: &NodeStore, surface: &mut CpuSkiaSurface, buf: &mut PixelBuffer| -> usize {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
            .expect("render");
        surface.copy_to_pixel_buffer(buf).expect("readback");
        count_bright_pixels(buf, 160, 160)
    };

    let px0 = render(&backend, &store, &mut surface, &mut buf);
    assert!(!sys.is_time_varying(&store, node), "scrubbed node must be 0 Hz idle");

    {
        let mut tx = store.tx();
        LottieSpec::new(asset.clone())
            .progress(Some(0.5))
            .apply_to(&mut tx, node);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit 50%");
    }
    let px50 = render(&backend, &store, &mut surface, &mut buf);

    {
        let mut tx = store.tx();
        LottieSpec::new(asset.clone())
            .progress(Some(1.0))
            .apply_to(&mut tx, node);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit 100%");
    }
    let px100 = render(&backend, &store, &mut surface, &mut buf);

    assert!(px50 > px0 + 150, "50% trim ({px50}) must paint much more than 0% ({px0})");
    assert!(px100 > px50 + 150, "100% trim ({px100}) must paint much more than 50% ({px50})");

    {
        let mut tx = store.tx();
        LottieSpec::new(asset)
            .playing(true)
            .loop_mode(LottieLoopMode::Once)
            .progress(None)
            .play_seq(1)
            .apply_to(&mut tx, node);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit once");
    }
    assert!(sys.is_time_varying(&store, node));
    for _ in 0..30 {
        sys.advance_test_clock(Duration::from_millis(50));
        let _ = render(&backend, &store, &mut surface, &mut buf);
    }
    assert!(!sys.is_time_varying(&store, node), "Once playback must return to 0 Hz idle");
}
