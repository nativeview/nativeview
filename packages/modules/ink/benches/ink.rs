#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use nativeview_ink::{
        InkBinaryEncoding, InkDocument, InkPoint, InkSession, PointerKind, StrokeOutline,
        StrokeStyle, SvgExportOptions,
    };
    use std::hint::black_box;

    const POINTS_10K: usize = 10_000;
    let samples: Vec<InkPoint> = (0..POINTS_10K)
        .map(|i| {
            let f = i as f32;
            InkPoint::new(
                f * 0.6,
                120.0 + (f * 0.04).sin() * 50.0,
                i as u64 * 4_166,
                Some(0.2 + 0.7 * ((i % 256) as f32 / 255.0)),
            )
        })
        .collect();

    let mut group = criterion::Criterion::default().configure_from_args();

    // Incremental O(1)-per-sample stroke extend across 10,000 points into a pre-sized outline.
    let mut outline = StrokeOutline::with_capacity(StrokeStyle::signature(), POINTS_10K);
    group.bench_function("ink/extend_10000_points_outline", |b| {
        b.iter(|| {
            outline.reset(StrokeStyle::signature());
            for &pt in black_box(&samples) {
                black_box(outline.push_point(pt));
            }
            black_box(outline.len());
        })
    });

    // Full InkSession extend across 10,000 points (including point recording + bounds).
    let mut session = InkSession::new(6000.0, 240.0).with_active_capacity(POINTS_10K);
    group.bench_function("ink/extend_10000_points_session", |b| {
        b.iter(|| {
            session.cancel();
            session.begin(1, PointerKind::Pen, samples[0], None);
            for &pt in black_box(&samples[1..]) {
                black_box(session.extend(1, PointerKind::Pen, pt));
            }
            black_box(session.active_outline().map(StrokeOutline::len));
        })
    });

    // SVG path emission + binary encode/decode for 10,000 points.
    session.cancel();
    session.begin(1, PointerKind::Pen, samples[0], None);
    for &pt in &samples[1..] {
        let _ = session.extend(1, PointerKind::Pen, pt);
    }
    session.end(1);
    let doc = session.to_document();
    let mut svg_buf = String::with_capacity(512 * 1024);
    let mut bin_buf = Vec::with_capacity(256 * 1024);
    let opts = SvgExportOptions::default();

    group.bench_function("ink/svg_export_10000_points", |b| {
        b.iter(|| {
            doc.write_svg_into(black_box(&opts), &mut svg_buf);
            black_box(svg_buf.len());
        })
    });
    group.bench_function("ink/binary_encode_compact_10000_points", |b| {
        b.iter(|| {
            doc.encode_into(InkBinaryEncoding::Compact, &mut bin_buf)
                .expect("encode compact");
            black_box(bin_buf.len());
        })
    });
    let compact_bytes = doc
        .encode_with(InkBinaryEncoding::Compact)
        .expect("encode compact");
    group.bench_function("ink/binary_decode_compact_10000_points", |b| {
        b.iter(|| {
            let decoded = InkDocument::decode(black_box(&compact_bytes)).expect("decode compact");
            black_box(decoded.strokes[0].points.len());
        })
    });

    group.final_summary();
}
