//! Zero-allocation guards (`CountingAlloc`) for `nativeview-lottie-skia` evaluation paths
//! (including `NVLT` v2 slots, gradients, dashes, track mattes, and RTL mirroring).

use nativeview_abi::ColorRgba;
use nativeview_lottie::{
    LottieAsset, LottieEvalOptions, LottieEvalScratch, LottiePlaybackState, LottieSlotOverrides,
    LottieSpec,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

const RING_JSON: &str = r#"{
  "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":60,"s":[360]}]},"o":{"a":0,"k":100}},
    "shapes": [{
      "ty": "gr",
      "it": [
        {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[60,60]}},
        {"ty":"st","c":{"a":0,"k":[0.2,0.5,0.98,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":8},"lc":2,"lj":2},
        {"ty":"tm","s":{"a":0,"k":0},"e":{"a":1,"k":[{"t":0,"s":[15]},{"t":60,"s":[85]}]},"o":{"a":0,"k":0},"m":1},
        {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
      ]
    }]
  }]
}"#;

const V2_COMPLEX_JSON: &str = r#"{
  "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
  "slots": {
    "color.primary": { "p": { "a": 0, "k": [0.2, 0.4, 0.9, 1] } },
    "style.outline.width": { "p": { "a": 0, "k": 6 } }
  },
  "layers": [
    {
      "ty": 4, "ind": 1, "td": 1, "ip": 0, "op": 60,
      "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
      "shapes": [{"ty":"gr","it":[
        {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[60,60]}},
        {"ty":"fl","c":{"a":0,"k":[1,1,1,1]},"o":{"a":0,"k":100},"r":1},
        {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
      ]}]
    },
    {
      "ty": 4, "ind": 2, "tt": 1, "ip": 0, "op": 60,
      "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
      "shapes": [{"ty":"gr","it":[
        {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[80,80]},"r":{"a":0,"k":10}},
        {"ty":"gf","t":1,"s":{"a":0,"k":[-40,0]},"e":{"a":0,"k":[40,0]},"o":{"a":0,"k":100},"r":1,"g":{"p":2,"k":{"a":0,"k":[0,1,0,0,1,0,0,1]}}},
        {"ty":"st","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"sid":"style.outline.width","a":0,"k":4},"lc":2,"lj":2,"d":[{"n":"d","v":{"a":0,"k":10}},{"n":"g","v":{"a":0,"k":5}}]},
        {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
      ]}]
    }
  ]
}"#;

#[test]
fn skia_eval_loop_zero_alloc() {
    let asset = LottieAsset::from_json(RING_JSON).expect("parse ring");
    let view = asset.view();
    let hdr = view.header();
    let cfg = nativeview_lottie::LottieConfig::sanitize(
        true,
        nativeview_lottie::LottieLoopMode::Loop,
        nativeview_lottie::LottieFit::Contain,
        0,
        1.0,
        -1.0,
        -1.0,
        -1.0,
        -1.0,
        0,
        None,
    );
    let _spec = LottieSpec::new(asset.clone());
    let mut pb = LottiePlaybackState::new();
    let mut scratch = LottieEvalScratch::with_capacity(32, 256);

    scratch.evaluate_frame(view, 30.0);

    let (drawn, stats) = measure_allocs(|| {
        let mut count = 0usize;
        for _ in 0..60 {
            let step = pb.step(
                &cfg,
                hdr.fps,
                hdr.in_frame,
                hdr.out_frame,
                hdr.content_hash,
                1.0 / 60.0,
            );
            scratch.evaluate_frame(view, step.frame);
            count += scratch.commands().len();
        }
        count
    });

    assert_eq!(drawn, 60);
    assert_eq!(
        stats.allocs, 0,
        "60-frame Skia Lottie eval loop must allocate 0 bytes"
    );
}

#[test]
fn skia_v2_features_eval_loop_zero_alloc() {
    let asset = LottieAsset::from_json(V2_COMPLEX_JSON).expect("parse v2 complex");
    let slots = LottieSlotOverrides::new()
        .with_color("color.primary", ColorRgba::rgb(250, 80, 40))
        .with_scalar("style.outline.width", 8.0)
        .build();
    let view = asset.view();
    let opts = LottieEvalOptions {
        slots: Some(slots.view()),
        primary_color: None,
        mirror_x: true,
    };
    let mut scratch = LottieEvalScratch::with_capacity(64, 512);
    scratch.evaluate_frame_with_options(view, 15.0, opts);

    let (drawn, stats) = measure_allocs(|| {
        let mut count = 0usize;
        for f in 0..60 {
            scratch.evaluate_frame_with_options(view, f as f32, opts);
            count += scratch.commands().len();
        }
        count
    });

    assert!(drawn >= 300);
    assert_eq!(
        stats.allocs, 0,
        "60-frame NVLT v2 Skia eval loop must allocate 0 bytes, got {stats:?}"
    );
}
