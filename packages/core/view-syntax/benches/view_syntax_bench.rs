use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_view_syntax::{compute_anchor_key, parse_view_with_anchors};

const SAMPLE_VIEW: &str = r#"
    Column(style: root_style) {
        Text("Count: {count}")
        if ready {
            Row(style: row_s) {
                Button(label: "Save", on_press: move |_| save())
            }
        } else {
            "Loading..."
        }
        for item in items.get() key |x| x.id {
            Row(style: item_s) {
                Text("{item.title}")
            }
        }
    }
"#;

fn bench_view_syntax(c: &mut Criterion) {
    c.bench_function("view_syntax_parse_and_anchor", |b| {
        b.iter(|| {
            let parsed = parse_view_with_anchors(black_box(SAMPLE_VIEW), "src/app.rs", 0);
            black_box(parsed).ok();
        });
    });
    c.bench_function("view_syntax_anchor_key_hash", |b| {
        b.iter(|| {
            black_box(compute_anchor_key(
                black_box("examples/embed-card/src/lib.rs"),
                black_box(3),
                black_box(&[0, 2, 1, 4]),
            ))
        });
    });
}

criterion_group!(benches, bench_view_syntax);
criterion_main!(benches);
