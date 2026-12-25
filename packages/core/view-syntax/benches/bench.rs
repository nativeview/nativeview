use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_view_syntax::parse_view_body;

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
    c.bench_function("view_syntax_parse", |b| {
        b.iter(|| {
            black_box(parse_view_body(black_box(SAMPLE_VIEW))).ok();
        });
    });
}

criterion_group!(benches, bench_view_syntax);
criterion_main!(benches);
