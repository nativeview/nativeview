use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_lottie::{
    BezierPath, BezierVertex, Easing, LottieAsset, LottieBuilder, LottieEvalScratch,
    LottieFillRule, LottieStrokeCap, LottieStrokeJoin, LottieTrimMode, TransformTracks,
};
use nativeview_store::Rgba;

fn build_multi_layer_asset() -> LottieAsset {
    let mut b = LottieBuilder::new(240.0, 240.0, 60.0, 0.0, 120.0);

    // Layer 0: spinning parent null
    let root_pos = b.vec2(120.0, 120.0);
    let root_anchor = b.vec2(0.0, 0.0);
    let root_scale = b.anim_vec2(&[
        (0.0, [90.0, 90.0], Easing::EASE_IN_OUT),
        (60.0, [112.0, 112.0], Easing::EASE_IN_OUT),
        (120.0, [90.0, 90.0], Easing::LINEAR),
    ]);
    let root_rot = b.anim_scalar(&[(0.0, 0.0, Easing::LINEAR), (120.0, 360.0, Easing::LINEAR)]);
    let root_op = b.scalar(100.0);
    let null_idx = b.add_null_layer(
        None,
        TransformTracks {
            anchor: root_anchor,
            position: root_pos,
            scale: root_scale,
            rotation: root_rot,
            opacity: root_op,
        },
    );

    // 4 animated child shape layers (polystar, rounded rect, ellipse, trimmed morphing bezier)
    for i in 0..4 {
        let angle = (i as f32) * 90.0;
        let child_xf = TransformTracks {
            anchor: b.vec2(0.0, 0.0),
            position: b.vec2(angle.to_radians().cos() * 48.0, angle.to_radians().sin() * 48.0),
            scale: b.vec2(100.0, 100.0),
            rotation: b.anim_scalar(&[
                (0.0, angle, Easing::EASE_IN_OUT),
                (120.0, angle - 360.0, Easing::LINEAR),
            ]),
            opacity: b.scalar(95.0),
        };
        let fill_c = b.color(Rgba::rgb(250 - (i * 40) as u8, 120 + (i * 30) as u8, 220));
        let stroke_c = b.color(Rgba::rgb(255, 255, 255));
        let op100 = b.scalar(100.0);
        let sw = b.scalar(4.0);
        let zero2 = b.vec2(0.0, 0.0);
        let sz = b.vec2(36.0, 36.0);
        let rad = b.anim_scalar(&[
            (0.0, 4.0, Easing::EASE_IN_OUT),
            (60.0, 18.0, Easing::EASE_IN_OUT),
            (120.0, 4.0, Easing::LINEAR),
        ]);
        let pts = b.scalar(5.0);
        let rot0 = b.scalar(0.0);
        let ir = b.scalar(12.0);
        let or = b.scalar(26.0);
        let trim_s = b.anim_scalar(&[(0.0, 0.0, Easing::EASE_OUT), (120.0, 65.0, Easing::LINEAR)]);
        let trim_e = b.anim_scalar(&[(0.0, 25.0, Easing::EASE_OUT), (120.0, 100.0, Easing::LINEAR)]);
        let trim_o = b.anim_scalar(&[(0.0, 0.0, Easing::LINEAR), (120.0, 180.0, Easing::LINEAR)]);

        let pa = BezierPath {
            vertices: vec![
                BezierVertex::smooth([-20.0, 0.0], [0.0, -12.0], [0.0, 12.0]),
                BezierVertex::smooth([0.0, 20.0], [-12.0, 0.0], [12.0, 0.0]),
                BezierVertex::smooth([20.0, 0.0], [0.0, 12.0], [0.0, -12.0]),
            ],
            closed: true,
        };
        let pb = BezierPath {
            vertices: vec![
                BezierVertex::smooth([-26.0, -6.0], [0.0, -16.0], [0.0, 16.0]),
                BezierVertex::smooth([0.0, 26.0], [-16.0, 0.0], [16.0, 0.0]),
                BezierVertex::smooth([26.0, -6.0], [0.0, 16.0], [0.0, -16.0]),
            ],
            closed: true,
        };

        b.add_shape_layer(Some(null_idx), child_xf, |sl| {
            let grp_xf = TransformTracks::identity(sl.writer());
            sl.group(grp_xf, |g| {
                match i % 4 {
                    0 => g.polystar(true, zero2, pts, rot0, ir, or, rot0, rot0),
                    1 => g.rect(zero2, sz, rad),
                    2 => g.ellipse(zero2, sz),
                    _ => g.path(&[
                        (0.0, &pa, Easing::EASE_IN_OUT),
                        (60.0, &pb, Easing::EASE_IN_OUT),
                        (120.0, &pa, Easing::LINEAR),
                    ]),
                }
                g.fill(fill_c, op100, LottieFillRule::NonZero);
                g.stroke(
                    stroke_c,
                    op100,
                    sw,
                    LottieStrokeCap::Round,
                    LottieStrokeJoin::Round,
                    4.0,
                );
                g.trim(trim_s, trim_e, trim_o, LottieTrimMode::Simultaneous);
            });
        });
    }

    b.build()
}

fn bench_lottie_eval(c: &mut Criterion) {
    let asset = build_multi_layer_asset();
    let view = asset.view();
    let mut scratch = LottieEvalScratch::with_capacity(64, 1024);
    scratch.evaluate_frame(view, 42.0);

    let mut frame = 0.0f32;
    c.bench_function("lottie_eval_multi_layer_frame", |b| {
        b.iter(|| {
            frame = (frame + 1.0) % 120.0;
            scratch.evaluate_frame(black_box(view), black_box(frame));
            black_box(scratch.commands().len())
        });
    });
}

criterion_group!(benches, bench_lottie_eval);
criterion_main!(benches);
