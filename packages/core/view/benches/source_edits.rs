//! What an edit of the source costs a running app, when 1,000 nodes show the place.
//!
//! `cargo bench -p nativeview-view --features origins --bench source_edits`

use std::hint::black_box;
use std::task::Waker;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_codec::NvEncode;
use nativeview_style_live::{class_program, value_program, Code, Edit};
use nativeview_view::prelude::*;

const ROWS: u32 = 1_000;

fn rows() -> impl View {
    For::new(
        || (0..ROWS).collect::<Vec<_>>(),
        |i| *i,
        |_| view! { Text("row", class: "p-2", opacity: 0.5) }, // @row
    )
}

/// `code` where `built` stands in the row.
fn edit(built: &str, code: Code) -> Vec<u8> {
    let mut lines = include_str!("source_edits.rs").lines().zip(1..);
    let (text, line) = lines.find(|(text, _)| text.ends_with("// @row")).expect("the row is marked");
    let column = text.find(built).expect("the row has it") as u32 + 1;
    vec![Edit { file: file!().into(), line, column, code }].encode_to_vec().expect("edits can be sent")
}

fn bench_source_edits(c: &mut Criterion) {
    let class = |class| edit("\"p-2\"", Code::Style(class_program(class).expect("a class")));
    let value = |built, value| edit(built, Code::Value(value_program(value).expect("a value")));
    let mut group = c.benchmark_group("source_edits/1000_nodes");
    for (name, steps) in [
        ("class", [class("p-3"), class("p-4")]),
        ("text", [value("Text(", "\"one\""), value("Text(", "\"two\"")]),
        ("value", [value("opacity:", "0.25"), value("opacity:", "0.75")]),
    ] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, rows);
        surface.reconcile(FrameId(1));
        let mut frame = 1;
        group.bench_function(name, |b| {
            b.iter(|| {
                frame += 1;
                surface.set_source_edits(black_box(&steps[frame as usize % 2])).expect("the app knows it");
                assert!(black_box(surface.poll_work(Waker::noop())));
                black_box(surface.reconcile(FrameId(frame)));
            });
        });
        surface.set_source_edits(&Vec::<Edit>::new().encode_to_vec().expect("no edits")).expect("no edits");
    }
    group.finish();
}

criterion_group!(benches, bench_source_edits);
criterion_main!(benches);
