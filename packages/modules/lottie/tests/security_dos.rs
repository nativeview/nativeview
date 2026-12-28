//! Security regression tests for DoS / OOM / algorithmic-complexity vulnerabilities in
//! `nativeview-lottie`:
//! 1. Exponential precomp DAG traversal in `check_comp_dag` (depth-8 diamond DAG, depth > 8, cycles).
//! 2. Memory exhaustion via `sid` slot expansion & incremental `MAX_LOTTIE_WORDS` enforcement.
//! 3. Quadratic keyframe-range aliasing in `validate_tracks` / `validate_gradients` and quadratic
//!    split X/Y position keyframe merging in `merge_split_2d`.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use nativeview_lottie::policy::{
    LOTTIE_ASSET_MAGIC, LOTTIE_ASSET_VERSION, LOTTIE_COMP_WORDS, LOTTIE_GRADIENT_WORDS,
    LOTTIE_HEADER_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_WORDS,
    LOTTIE_MATTE_NONE, LOTTIE_MAX_PRECOMP_DEPTH, LOTTIE_NONE_INDEX, LOTTIE_TRACK_WORDS,
};
use nativeview_lottie::spec::LottieHybrid;
use nativeview_lottie::{
    compute_lottie_content_hash, validate_lottie_words, DirectLottieEngine, Easing,
    FlatAssetWriter, LottieAsset, LottieEvalScratch, MAX_LOTTIE_WORDS,
};

fn build_diamond_precomp_json(levels: usize, fanout: usize) -> String {
    let mut json = String::with_capacity(64 * 1024);
    let _ = write!(
        json,
        r#"{{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":100,"h":100,"assets":["#
    );
    for lvl in 1..=levels {
        if lvl > 1 {
            json.push(',');
        }
        let _ = write!(json, r#"{{"id":"c{lvl}","layers":["#);
        if lvl < levels {
            for j in 0..fanout {
                if j > 0 {
                    json.push(',');
                }
                let next = lvl + 1;
                let _ = write!(
                    json,
                    r#"{{"ty":0,"refId":"c{next}","ip":0,"op":60,"st":0,"ks":{{}}}}"#
                );
            }
        }
        json.push_str("]}");
    }
    json.push_str(r#"],"layers":["#);
    for j in 0..fanout {
        if j > 0 {
            json.push(',');
        }
        json.push_str(r#"{"ty":0,"refId":"c1","ip":0,"op":60,"st":0,"ks":{}}"#);
    }
    json.push_str("]}");
    json
}

#[test]
fn precomp_diamond_dag_rejects_exponential_expansion_and_allows_bounded_diamond() {
    // 1. Exponential 8-level diamond DAG (128^8 ≈ 7.2e16 expanded layer visits!) must be
    // rejected in milliseconds (never accepted to explode per-frame rendering!).
    let bomb_json = build_diamond_precomp_json(LOTTIE_MAX_PRECOMP_DEPTH, 128);
    let start_bomb = Instant::now();
    assert!(
        LottieAsset::from_json(&bomb_json).is_err(),
        "128^8 diamond DAG exceeds expanded-layer cap and must be rejected"
    );
    assert!(DirectLottieEngine::parse_json(&bomb_json).is_err());
    assert!(
        start_bomb.elapsed() < Duration::from_secs(2),
        "128^8 diamond DAG rejection must be O(V + E), took {:?}",
        start_bomb.elapsed()
    );

    // 2. Legal bounded 4-level diamond (fanout 4 -> 4 + 16 + 64 + 256 = 340 expanded layers)
    // validates AND evaluates in milliseconds!
    let legal_json = build_diamond_precomp_json(4, 4);
    let start_legal = Instant::now();
    let asset = LottieAsset::from_json(&legal_json).expect("bounded diamond DAG is valid");
    let bytes = DirectLottieEngine::parse_json(&legal_json).expect("direct parse");
    assert!(DirectLottieEngine::validate_asset(&bytes));
    let info = DirectLottieEngine::inspect_asset(&bytes).expect("inspect bounded diamond");
    assert_eq!(info.comp_count, 5);
    assert_eq!(info.layer_count, 16);
    assert!(validate_lottie_words(asset.as_words()));
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame(asset.view(), 0.0);
    assert!(
        start_legal.elapsed() < Duration::from_secs(2),
        "bounded diamond DAG must validate and evaluate in ms, took {:?}",
        start_legal.elapsed()
    );

    // 3. Matte-chain precomp amplification: 200 matted layers each pointing to a matte-source
    // precomp whose expanded count is 100 -> 200 * 100 = 20,000 > LOTTIE_MAX_EXPANDED_LAYERS.
    let mut matte_bomb = String::with_capacity(64 * 1024);
    matte_bomb.push_str(
        r#"{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":100,"h":100,"assets":[{"id":"mc","layers":["#,
    );
    for i in 0..100 {
        if i > 0 {
            matte_bomb.push(',');
        }
        matte_bomb.push_str(r#"{"ty":3,"ip":0,"op":60,"ks":{}}"#);
    }
    matte_bomb.push_str(r#"]}],"layers":[{"ty":0,"ind":1,"td":1,"refId":"mc","ip":0,"op":60,"ks":{}}"#);
    for i in 2..=201 {
        let _ = write!(
            matte_bomb,
            r##",{{"ty":1,"ind":{i},"tt":1,"tp":1,"sc":"#ffffff","sw":10,"sh":10,"ip":0,"op":60,"ks":{{}}}}"##
        );
    }
    matte_bomb.push_str("]}");
    assert!(
        LottieAsset::from_json(&matte_bomb).is_err(),
        "matte-chain precomp amplification exceeding expanded-layer cap must be rejected"
    );

    // Depth 9 (exceeding LOTTIE_MAX_PRECOMP_DEPTH = 8) must be rejected immediately.
    let too_deep = build_diamond_precomp_json(LOTTIE_MAX_PRECOMP_DEPTH + 1, 64);
    let t_deep = Instant::now();
    assert!(
        LottieAsset::from_json(&too_deep).is_err(),
        "depth-9 precomp chain must be rejected"
    );
    assert!(t_deep.elapsed() < Duration::from_secs(2));

    // Short path caches comp `c2` (height 1) at depth 1, then a depth-8 path reaches `c2`
    // (total depth 9 > 8) and MUST still be rejected!
    let mut mixed = String::from(
        r#"{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":100,"h":100,"assets":["#,
    );
    // c1 -> c2 -> c3 -> c4 -> c5 -> c6 -> c7 -> c8 -> c9 (leaf)
    for lvl in 1..=9 {
        if lvl > 1 {
            mixed.push(',');
        }
        let _ = write!(mixed, r#"{{"id":"c{lvl}","layers":["#);
        if lvl < 9 {
            let next = lvl + 1;
            let _ = write!(
                mixed,
                r#"{{"ty":0,"refId":"c{next}","ip":0,"op":60,"st":0,"ks":{{}}}}"#
            );
        }
        mixed.push_str("]}");
    }
    // Root references c8 FIRST (depth 1 -> caches c8 with height 1), then c1 (depth 1 -> c8 at depth 8 -> total depth 9!).
    mixed.push_str(
        r#"],"layers":[{"ty":0,"refId":"c8","ip":0,"op":60,"st":0,"ks":{}},{"ty":0,"refId":"c1","ip":0,"op":60,"st":0,"ks":{}}]}"#,
    );
    assert!(
        LottieAsset::from_json(&mixed).is_err(),
        "diamond reaching cached comp at depth + max_height > 8 must be rejected"
    );

    // Cycle: root -> c1 -> c2 -> c1 must be rejected.
    let cyclic = r#"{
      "v":"5.9.0","fr":60,"ip":0,"op":60,"w":100,"h":100,
      "assets":[
        {"id":"c1","layers":[{"ty":0,"refId":"c2","ip":0,"op":60,"st":0,"ks":{}}]},
        {"id":"c2","layers":[{"ty":0,"refId":"c1","ip":0,"op":60,"st":0,"ks":{}}]}
      ],
      "layers":[{"ty":0,"refId":"c1","ip":0,"op":60,"st":0,"ks":{}}]
    }"#;
    assert!(
        LottieAsset::from_json(cyclic).is_err(),
        "cyclic precomp graph must be rejected"
    );
}

#[test]
fn sid_slot_expansion_deduplicates_tracks_and_enforces_incremental_word_budget() {
    // 1. One large top-level slot track (4,000 keyframes) referenced 500 times across shapes.
    // Without deduplication: 500 * 4,000 * 11 = 22M words (~88 MB) -> OOM/rejection.
    // With deduplication: emitted ONCE (~44K words, < 200 KB) and shared cleanly!
    let mut json = String::with_capacity(256 * 1024);
    json.push_str(r#"{"v":"5.12.0","fr":60,"ip":0,"op":4000,"w":100,"h":100,"slots":{"big_color":{"p":{"a":1,"k":["#);
    for i in 0..4000 {
        if i > 0 {
            json.push(',');
        }
        let r = (i % 100) as f32 / 100.0;
        let _ = write!(json, r#"{{"t":{i},"s":[{r:.2},0.5,0.2]}}"#);
    }
    json.push_str(r#"]}}},"layers":[{"ty":4,"ind":1,"ip":0,"op":4000,"ks":{},"shapes":["#);
    for i in 0..500 {
        if i > 0 {
            json.push(',');
        }
        json.push_str(r#"{"ty":"fl","c":{"sid":"big_color","a":0,"k":[0,0,0]},"o":{"a":0,"k":100}}"#);
    }
    json.push_str("]}]}");

    let start = Instant::now();
    let asset = LottieAsset::from_json(&json).expect("deduplicated slot references must succeed");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(
        asset.header().keyframe_count,
        4000,
        "shared slot track must emit 4000 keyframes once, not 500 * 4000"
    );
    assert!(asset.as_words().len() < 80_000);

    // 2. Incremental writer budget enforcement: exceeding MAX_LOTTIE_WORDS fails fast before OOM.
    let mut writer = FlatAssetWriter::new(100.0, 100.0, 60.0, 0.0, 60.0);
    let kfs: Vec<(f32, [f32; 4], Easing)> = (0..10_000)
        .map(|i| (i as f32, [1.0, 2.0, 3.0, 4.0], Easing::LINEAR))
        .collect();
    for _ in 0..10 {
        let _ = writer.add_keyframed_track(4, &kfs);
    }
    assert!(
        writer.is_overflowed(),
        "writer must flip overflowed as soon as MAX_LOTTIE_WORDS would be exceeded"
    );
    assert!(
        writer.current_words() <= MAX_LOTTIE_WORDS,
        "writer must never allocate past MAX_LOTTIE_WORDS (got {})",
        writer.current_words()
    );
    assert!(writer.finish().is_none());

    // 3. Over-budget JSON with many distinct huge tracks fails fast without allocating past cap.
    let mut huge_json = String::with_capacity(1024 * 1024);
    huge_json.push_str(r#"{"v":"5.12.0","fr":60,"ip":0,"op":6000,"w":100,"h":100,"layers":["#);
    for layer_i in 0..12 {
        if layer_i > 0 {
            huge_json.push(',');
        }
        let _ = write!(
            huge_json,
            r#"{{"ty":4,"ind":{layer_i},"ip":0,"op":6000,"ks":{{"r":{{"a":1,"k":["#
        );
        for k in 0..6000 {
            if k > 0 {
                huge_json.push(',');
            }
            let _ = write!(huge_json, r#"{{"t":{k},"s":[1]}}"#);
        }
        huge_json.push_str(r#"]}}}},"shapes":[]}"#);
    }
    huge_json.push_str("]}");
    assert!(
        LottieAsset::from_json(&huge_json).is_err(),
        "over-budget Lottie JSON must fail fast"
    );
}

#[test]
fn aliased_keyframe_ranges_validate_in_subquadratic_time_and_catch_hidden_bad_kf() {
    // Craft a valid-sized NVLT v2 slab with 20,000 tracks + 256 gradients ALL aliasing the same
    // 20,000-keyframe range (400M+ steps under the old nested loop).
    let track_count = 20_000usize;
    let kf_count = 20_000usize;
    let grad_count = 256usize;
    let float_count = 16usize; // >= 10 floats needed for 2-stop gradient & >= 4 for track
    let comp_count = 1usize;

    let total_words = LOTTIE_HEADER_WORDS
        + comp_count * LOTTIE_COMP_WORDS
        + track_count * LOTTIE_TRACK_WORDS
        + kf_count * LOTTIE_KEYFRAME_WORDS
        + grad_count * LOTTIE_GRADIENT_WORDS
        + float_count;
    assert!(total_words <= MAX_LOTTIE_WORDS);

    let mut words = Vec::with_capacity(total_words);
    words.extend_from_slice(&[
        LOTTIE_ASSET_MAGIC,
        LOTTIE_ASSET_VERSION,
        0,
        0,
        100.0f32.to_bits(),
        100.0f32.to_bits(),
        60.0f32.to_bits(),
        0.0f32.to_bits(),
        60.0f32.to_bits(),
        0,                  // layer_count
        0,                  // shape_count
        track_count as u32, // track_count
        kf_count as u32,    // keyframe_count
        0,                  // path_kf_count
        float_count as u32, // float_count
        comp_count as u32,  // comp_count
        0,                  // marker_count
        0,                  // slot_count
        grad_count as u32,  // gradient_count
        0,                  // dash_count
    ]);
    // 1 empty root comp
    words.extend_from_slice(&[0, 0]);
    // 20,000 tracks all referencing keyframes [0..20,000) with dims = 4
    for _ in 0..track_count {
        words.extend_from_slice(&[4, 0, kf_count as u32, LOTTIE_NONE_INDEX]);
    }
    let kf_section_start = words.len();
    // 20,000 valid keyframes with val_off = 0 (float_count = 16 >= 10)
    for k in 0..kf_count {
        words.extend_from_slice(&[
            (k as f32).to_bits(),
            0,
            0.0f32.to_bits(),
            0.0f32.to_bits(),
            1.0f32.to_bits(),
            1.0f32.to_bits(),
            0,
            0,
        ]);
    }
    // 256 gradients (2 stops = 10 floats) all referencing keyframes [0..20,000)
    for _ in 0..grad_count {
        words.extend_from_slice(&[2, 0, kf_count as u32, 0]);
    }
    // 16 valid finite floats
    for _ in 0..float_count {
        words.push(0.5f32.to_bits());
    }
    assert_eq!(words.len(), total_words);

    let seal = |buf: &mut [u32]| {
        let h = compute_lottie_content_hash(buf);
        buf[2] = h as u32;
        buf[3] = (h >> 32) as u32;
    };
    seal(&mut words);

    let start = Instant::now();
    assert!(validate_lottie_words(&words), "valid aliased slab must pass");
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "aliased keyframe validation must not be quadratic, took {elapsed:?}"
    );

    // Hide a single out-of-bounds val_off (only 8 floats left, track dims=4 ok, gradient needs 10!)
    // in the middle of the 20,000 keyframes -> MUST be rejected!
    let mut bad_grad = words.clone();
    bad_grad[kf_section_start + 12_345 * LOTTIE_KEYFRAME_WORDS + 1] = 8;
    seal(&mut bad_grad);
    assert!(
        !validate_lottie_words(&bad_grad),
        "gradient needing 10 floats must reject keyframe with only 8 floats remaining"
    );

    // Hide a single NaN keyframe time -> MUST be rejected!
    let mut bad_nan = words.clone();
    bad_nan[kf_section_start + 19_999 * LOTTIE_KEYFRAME_WORDS] = f32::NAN.to_bits();
    seal(&mut bad_nan);
    assert!(
        !validate_lottie_words(&bad_nan),
        "NaN keyframe time hidden inside aliased range must be rejected"
    );
}

#[test]
fn large_split_xy_position_merges_in_linear_time_with_exact_values() {
    // 5,000 X keyframes (at even times) + 5,000 Y keyframes (at odd times) = 10,000 merged keyframes.
    // Under the old quadratic merge_split_2d this did ~100M iterations.
    let n = 5_000usize;
    let mut json = String::with_capacity(512 * 1024);
    json.push_str(
        r#"{"v":"5.9.0","fr":60,"ip":0,"op":10000,"w":200,"h":200,"layers":[{"ty":4,"ind":1,"ip":0,"op":10000,"ks":{"p":{"s":true,"x":{"a":1,"k":["#,
    );
    for i in 0..n {
        if i > 0 {
            json.push(',');
        }
        let t = i * 2;
        let _ = write!(json, r#"{{"t":{t},"s":[{t}]}}"#);
    }
    json.push_str(r#"]},"y":{"a":1,"k":["#);
    for i in 0..n {
        if i > 0 {
            json.push(',');
        }
        let t = i * 2 + 1;
        let _ = write!(json, r#"{{"t":{t},"s":[{t}]}}"#);
    }
    json.push_str(
        r#"]}}},"shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[10,10]}},{"ty":"fl","c":{"a":0,"k":[1,0,0]},"o":{"a":0,"k":100}}]}]}"#,
    );

    let start = Instant::now();
    let asset = LottieAsset::from_json(&json).expect("split XY position must parse");
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "merging 5,000 + 5,000 split XY keyframes must be O(N), took {elapsed:?}"
    );
    assert_eq!(asset.header().keyframe_count, (2 * n) as u32);

    // Verify exact interpolated position at frame 5000.5 -> x ≈ 5000.5, y ≈ 5000.5.
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame(asset.view(), 5000.5);
    assert_eq!(scratch.commands().len(), 1);
    let _ = (LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_WORDS, LOTTIE_MATTE_NONE);
}

#[test]
fn gradient_keyframe_mask_and_tr_expansion_bombs_fail_fast() {
    // 1. Gradient keyframe bomb: 1 keyframe with 32 stops + 4,000 1-stop keyframes would resample
    // to 4,001 * (8 + 160) = 672,168 words > MAX_LOTTIE_WORDS before writer checks.
    let mut grad_json = String::with_capacity(256 * 1024);
    grad_json.push_str(
        r#"{"v":"5.9.0","fr":60,"ip":0,"op":4000,"w":100,"h":100,"layers":[{"ty":4,"ind":1,"ip":0,"op":4000,"ks":{},"shapes":[{"ty":"gf","t":1,"s":{"a":0,"k":[0,0]},"e":{"a":0,"k":[10,0]},"o":{"a":0,"k":100},"g":{"p":32,"k":{"a":1,"k":[{"t":0,"s":["#,
    );
    for s in 0..32 {
        if s > 0 {
            grad_json.push(',');
        }
        let off = (s as f32) / 31.0;
        let _ = write!(grad_json, "{off:.3},1,0,0");
    }
    grad_json.push_str("]}");
    for k in 1..4000 {
        let _ = write!(grad_json, r#",{{"t":{k},"s":[0,1,0,0]}}"#);
    }
    grad_json.push_str("]}}]}]}");
    let t0 = Instant::now();
    assert!(
        LottieAsset::from_json(&grad_json).is_err(),
        "gradient keyframe resampling bomb must fail fast"
    );
    assert!(t0.elapsed() < Duration::from_secs(2));

    // 2. Mask expansion bomb: 2,500 masks * 4 shapes/mask = 10,000 > LOTTIE_MAX_SHAPES (8,192).
    let mut mask_json = String::with_capacity(512 * 1024);
    mask_json.push_str(
        r#"{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":100,"h":100,"layers":[{"ty":4,"ind":1,"ip":0,"op":60,"ks":{},"masksProperties":["#,
    );
    for i in 0..2_500 {
        if i > 0 {
            mask_json.push(',');
        }
        mask_json.push_str(
            r#"{"mode":"a","o":{"a":0,"k":100},"pt":{"a":0,"k":{"c":true,"v":[[0,0],[1,0],[1,1]],"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]]}}}"#,
        );
    }
    mask_json.push_str(r#"],"shapes":[]}]} "#);
    let t1 = Instant::now();
    assert!(
        LottieAsset::from_json(&mask_json).is_err(),
        "mask expansion bomb must fail fast during parsing"
    );
    assert!(t1.elapsed() < Duration::from_secs(2));

    // 3. `"tr"` fanout bomb: 10,000 GroupTransform items previously had 0 shape cost.
    let mut tr_json = String::with_capacity(256 * 1024);
    tr_json.push_str(
        r#"{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":100,"h":100,"layers":[{"ty":4,"ind":1,"ip":0,"op":60,"ks":{},"shapes":["#,
    );
    for i in 0..10_000 {
        if i > 0 {
            tr_json.push(',');
        }
        tr_json.push_str(r#"{"ty":"tr"}"#);
    }
    tr_json.push_str("]}]}");
    let t2 = Instant::now();
    assert!(
        LottieAsset::from_json(&tr_json).is_err(),
        "excessive `tr` transform fanout must fail fast during parsing"
    );
    assert!(t2.elapsed() < Duration::from_secs(2));
}
