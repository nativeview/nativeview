//! Zero-allocation guards (`CountingAlloc == 0`) and comprehensive edge-case tests for
//! `nativeview-lottie` JSON parsing, flat validation, per-frame evaluation, path morphing,
//! trim paths, parent-child transforms, precomps, and playback state machine.

use nativeview_lottie::{
    validate_lottie_words, BezierPath, BezierVertex, DrawPaint, Easing, LottieAsset, LottieBuilder,
    LottieConfig, LottieEvalScratch, LottieFillRule, LottieFit, LottieLoopMode,
    LottiePlaybackState, LottieStrokeCap, LottieStrokeJoin, LottieTrimMode, PathCmd, TickDemand,
    TransformTracks, LOTTIE_REDUCED_MOTION_BIT,
};
use nativeview_store::Rgba;
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

const SAMPLE_MULTI_LAYER_JSON: &str = r##"{
  "v": "5.9.0",
  "fr": 60,
  "ip": 0,
  "op": 60,
  "w": 120,
  "h": 120,
  "assets": [
    {
      "id": "comp_0",
      "layers": [
        {
          "ty": 4,
          "ind": 1,
          "ip": 0,
          "op": 60,
          "st": 0,
          "ks": {
            "a": {"a": 0, "k": [0, 0]},
            "p": {"a": 0, "k": [60, 60]},
            "s": {"a": 1, "k": [
              {"t": 0, "s": [60, 60], "o": {"x": [0.42], "y": [0]}, "i": {"x": [0.58], "y": [1]}},
              {"t": 30, "s": [110, 110], "o": {"x": [0.42], "y": [0]}, "i": {"x": [0.58], "y": [1]}},
              {"t": 60, "s": [60, 60]}
            ]},
            "r": {"a": 1, "k": [{"t": 0, "s": [0]}, {"t": 60, "s": [360]}]},
            "o": {"a": 0, "k": 100}
          },
          "shapes": [
            {
              "ty": "gr",
              "it": [
                {
                  "ty": "sr",
                  "sy": 1,
                  "pt": {"a": 0, "k": 5},
                  "p": {"a": 0, "k": [0, 0]},
                  "r": {"a": 0, "k": 0},
                  "ir": {"a": 0, "k": 16},
                  "or": {"a": 0, "k": 36},
                  "is": {"a": 0, "k": 0},
                  "os": {"a": 0, "k": 0}
                },
                {
                  "ty": "fl",
                  "c": {"a": 0, "k": [0.98, 0.78, 0.14, 1]},
                  "o": {"a": 0, "k": 100},
                  "r": 1
                },
                {
                  "ty": "tr",
                  "a": {"a": 0, "k": [0, 0]},
                  "p": {"a": 0, "k": [0, 0]},
                  "s": {"a": 0, "k": [100, 100]},
                  "r": {"a": 0, "k": 0},
                  "o": {"a": 0, "k": 100}
                }
              ]
            }
          ]
        }
      ]
    }
  ],
  "layers": [
    {
      "ty": 4,
      "ind": 3,
      "parent": 2,
      "ip": 0,
      "op": 60,
      "st": 0,
      "ks": {
        "a": {"a": 0, "k": [0, 0]},
        "p": {"a": 0, "k": [0, 0]},
        "s": {"a": 0, "k": [100, 100]},
        "r": {"a": 0, "k": 0},
        "o": {"a": 0, "k": 100}
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            {
              "ty": "sh",
              "ks": {
                "a": 1,
                "k": [
                  {
                    "t": 0,
                    "s": [{"v": [[-22, 2], [-6, 18], [24, -14]], "i": [[0,0],[0,0],[0,0]], "o": [[0,0],[0,0],[0,0]], "c": false}],
                    "o": {"x": 0.2, "y": 0},
                    "i": {"x": 0.2, "y": 1}
                  },
                  {
                    "t": 60,
                    "s": [{"v": [[-24, 0], [-4, 22], [28, -18]], "i": [[0,0],[0,0],[0,0]], "o": [[0,0],[0,0],[0,0]], "c": false}]
                  }
                ]
              }
            },
            {
              "ty": "st",
              "c": {"a": 0, "k": [0.1, 0.78, 0.45, 1]},
              "o": {"a": 0, "k": 100},
              "w": {"a": 0, "k": 8},
              "lc": 2,
              "lj": 2,
              "ml": 4
            },
            {
              "ty": "tm",
              "s": {"a": 0, "k": 0},
              "e": {"a": 1, "k": [{"t": 0, "s": [0]}, {"t": 45, "s": [100]}]},
              "o": {"a": 0, "k": 0},
              "m": 1
            },
            {
              "ty": "tr",
              "a": {"a": 0, "k": [0, 0]},
              "p": {"a": 0, "k": [0, 0]},
              "s": {"a": 0, "k": [100, 100]},
              "r": {"a": 0, "k": 0},
              "o": {"a": 0, "k": 100}
            }
          ]
        }
      ]
    },
    {
      "ty": 3,
      "ind": 2,
      "ip": 0,
      "op": 60,
      "st": 0,
      "ks": {
        "a": {"a": 0, "k": [0, 0]},
        "p": {"s": true, "x": {"a": 0, "k": 60}, "y": {"a": 1, "k": [{"t": 0, "s": [66]}, {"t": 30, "s": [56]}, {"t": 60, "s": [66]}]}},
        "s": {"a": 0, "k": [100, 100]},
        "r": {"a": 0, "k": 0},
        "o": {"a": 0, "k": 100}
      }
    },
    {
      "ty": 0,
      "ind": 1,
      "refId": "comp_0",
      "ip": 0,
      "op": 60,
      "st": 0,
      "ks": {
        "a": {"a": 0, "k": [0, 0]},
        "p": {"a": 0, "k": [0, 0]},
        "s": {"a": 0, "k": [100, 100]},
        "r": {"a": 0, "k": 0},
        "o": {"a": 0, "k": 85}
      }
    },
    {
      "ty": 1,
      "ind": 0,
      "sc": "#1e293b",
      "sw": 120,
      "sh": 120,
      "ip": 0,
      "op": 60,
      "st": 0,
      "ks": {
        "a": {"a": 0, "k": [0, 0]},
        "p": {"a": 0, "k": [0, 0]},
        "s": {"a": 0, "k": [100, 100]},
        "r": {"a": 0, "k": 0},
        "o": {"a": 0, "k": 100}
      }
    }
  ]
}"##;

#[test]
fn per_frame_evaluation_is_strictly_zero_alloc() {
    let asset = LottieAsset::from_json(SAMPLE_MULTI_LAYER_JSON).expect("parse sample Lottie JSON");
    let view = asset.view();
    let mut scratch = LottieEvalScratch::with_capacity(64, 512);

    // Warm up scratch capacities on peak frame (midway through trim + morph + precomp).
    scratch.evaluate_frame(view, 30.0);
    assert!(
        scratch.commands().len() >= 3,
        "expected solid + precomp star + trimmed stroke commands, got {}",
        scratch.commands().len()
    );

    let (total_cmds, stats) = measure_allocs(|| {
        let mut sum = 0usize;
        for f in 0..120 {
            let frame = (f as f32) * 0.5;
            scratch.evaluate_frame(view, frame);
            sum += scratch.commands().len();
        }
        sum
    });

    assert!(total_cmds > 200);
    assert_eq!(
        stats.allocs, 0,
        "evaluating 120 Lottie frames must allocate 0 bytes on heap, got {stats:?}"
    );
}

#[test]
fn playback_state_modes_reverse_reduced_motion_and_zero_hz_idle() {
    let mut pb = LottiePlaybackState::new();
    let cfg_once = LottieConfig::sanitize(
        true,
        LottieLoopMode::Once,
        LottieFit::Contain,
        0,
        1.0,
        -1.0,
        -1.0,
        -1.0,
        -1.0,
        0,
        None,
    );

    let (step_end, stats) = measure_allocs(|| {
        let mut last = pb.step(&cfg_once, 60.0, 0.0, 60.0, 42, 0.0);
        assert_eq!(last.demand, TickDemand::NextFrame);
        assert!(!last.completed);

        for _ in 0..70 {
            last = pb.step(&cfg_once, 60.0, 0.0, 60.0, 42, 1.0 / 60.0);
            if last.completed {
                break;
            }
        }
        assert!(last.completed, "Once mode must emit completed = true at segment end");
        assert_eq!(last.demand, TickDemand::Idle);
        assert!((last.frame - 60.0).abs() < 1e-3);

        // Subsequent step stays Idle without re-firing completed.
        let after = pb.step(&cfg_once, 60.0, 0.0, 60.0, 42, 1.0 / 60.0);
        assert!(!after.completed);
        assert_eq!(after.demand, TickDemand::Idle);

        // Reduced motion snaps to poster frame with 0 Hz Idle.
        let cfg_rm = LottieConfig::sanitize(
            true,
            LottieLoopMode::Loop,
            LottieFit::Contain,
            LOTTIE_REDUCED_MOTION_BIT,
            1.0,
            -1.0,
            0.0,
            60.0,
            24.0,
            0,
            None,
        );
        let rm_step = pb.step(&cfg_rm, 60.0, 0.0, 60.0, 42, 1.0 / 60.0);
        assert_eq!(rm_step.demand, TickDemand::Idle);
        assert!((rm_step.frame - 24.0).abs() < 1e-4);

        // Scrubbed progress yields 0 Hz Idle.
        let cfg_scrub = LottieConfig::sanitize(
            true,
            LottieLoopMode::Loop,
            LottieFit::Contain,
            0,
            1.0,
            0.5,
            0.0,
            60.0,
            -1.0,
            0,
            None,
        );
        let scrub_step = pb.step(&cfg_scrub, 60.0, 0.0, 60.0, 42, 1.0 / 60.0);
        assert_eq!(scrub_step.demand, TickDemand::Idle);
        assert!((scrub_step.frame - 30.0).abs() < 1e-4);

        // Negative speed in Once mode starts at end and completes at start.
        let cfg_rev = LottieConfig::sanitize(
            true,
            LottieLoopMode::Once,
            LottieFit::Contain,
            0,
            -2.0,
            -1.0,
            0.0,
            60.0,
            -1.0,
            1, // bump play_seq to restart
            None,
        );
        let mut rev = pb.step(&cfg_rev, 60.0, 0.0, 60.0, 42, 0.0);
        assert!((rev.frame - 60.0).abs() < 1e-3);
        for _ in 0..40 {
            rev = pb.step(&cfg_rev, 60.0, 0.0, 60.0, 42, 1.0 / 60.0);
            if rev.completed {
                break;
            }
        }
        assert!(rev.completed);
        assert_eq!(rev.demand, TickDemand::Idle);
        assert!((rev.frame - 0.0).abs() < 1e-3);

        // PingPong reverses direction smoothly without stalling.
        let cfg_pp = LottieConfig::sanitize(
            true,
            LottieLoopMode::PingPong,
            LottieFit::Contain,
            0,
            1.0,
            -1.0,
            0.0,
            20.0,
            -1.0,
            2,
            None,
        );
        let mut saw_peak = false;
        let mut saw_return = false;
        for _ in 0..35 {
            let s = pb.step(&cfg_pp, 60.0, 0.0, 20.0, 42, 1.0 / 60.0);
            assert_eq!(s.demand, TickDemand::NextFrame);
            if s.frame > 18.0 {
                saw_peak = true;
            }
            if saw_peak && s.frame < 10.0 {
                saw_return = true;
            }
        }
        assert!(saw_peak && saw_return, "PingPong must bounce back after peak");
        rev
    });

    assert_eq!(step_end.demand, TickDemand::Idle);
    assert_eq!(stats.allocs, 0, "playback stepping must allocate 0 bytes");
}

#[test]
fn procedural_builder_trim_wrap_and_validation_rejects_corrupt_words() {
    let mut b = LottieBuilder::new(100.0, 100.0, 60.0, 0.0, 60.0);
    let xform = TransformTracks::identity(b.writer());
    let stroke_c = b.color(Rgba::rgb(34, 197, 94));
    let stroke_o = b.scalar(100.0);
    let stroke_w = b.scalar(6.0);
    let trim_s = b.scalar(0.0);
    let trim_e = b.anim_scalar(&[(0.0, 10.0, Easing::LINEAR), (60.0, 90.0, Easing::EASE_IN_OUT)]);
    let trim_o = b.anim_scalar(&[(0.0, 0.0, Easing::LINEAR), (60.0, 180.0, Easing::LINEAR)]);
    let path_a = BezierPath {
        vertices: vec![
            BezierVertex::corner(10.0, 50.0),
            BezierVertex::corner(40.0, 80.0),
            BezierVertex::corner(90.0, 20.0),
        ],
        closed: false,
    };
    let path_b = BezierPath {
        vertices: vec![
            BezierVertex::corner(10.0, 50.0),
            BezierVertex::corner(50.0, 90.0),
            BezierVertex::corner(90.0, 10.0),
        ],
        closed: false,
    };

    b.add_shape_layer(None, xform, |sl| {
        let grp_xf = TransformTracks::identity(sl.writer());
        sl.group(grp_xf, |g| {
            g.path(&[
                (0.0, &path_a, Easing::EASE_IN_OUT),
                (60.0, &path_b, Easing::LINEAR),
            ]);
            g.stroke(
                stroke_c,
                stroke_o,
                stroke_w,
                LottieStrokeCap::Round,
                LottieStrokeJoin::Round,
                4.0,
            );
            g.trim(trim_s, trim_e, trim_o, LottieTrimMode::Simultaneous);
        });
    });

    let asset = b.build();
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame(asset.view(), 0.0);
    let cmds_0 = scratch.commands().to_vec();
    let pts_0: Vec<PathCmd> = scratch.path_cmds_for(&cmds_0[0]).to_vec();
    scratch.evaluate_frame(asset.view(), 30.0);
    let cmds_30 = scratch.commands().to_vec();
    let pts_30: Vec<PathCmd> = scratch.path_cmds_for(&cmds_30[0]).to_vec();
    assert_ne!(pts_0, pts_30, "trimmed morphing path must evolve between frame 0 and frame 30");
    assert!(matches!(cmds_30[0].paint, DrawPaint::Stroke { .. }));

    // Corrupting any word invalidates hash / validator cleanly.
    let mut bad = asset.as_words().to_vec();
    bad[4] = f32::NAN.to_bits();
    assert!(!validate_lottie_words(&bad));
    assert!(LottieAsset::from_words(&bad).is_none());

    // Malformed / missing-dimension JSON returns Err.
    assert!(LottieAsset::from_json(r#"{"v":"5.0"}"#).is_err());
    assert!(LottieAsset::from_json(r#"{"w":0,"h":100,"fr":60,"ip":0,"op":10}"#).is_err());
    assert!(LottieAsset::from_json(r#"{"w":100,"h":100,"fr":60,"ip":20,"op":10}"#).is_err());
    assert!(LottieAsset::from_json("not json").is_err());
    let _ = LottieFillRule::EvenOdd;
}
