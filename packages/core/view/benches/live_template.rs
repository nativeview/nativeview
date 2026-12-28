//! 10,000-node surface O(affected subtree) live template restructure benchmark.
//!
//! `cargo bench -p nativeview-view --features origins --bench live_template`

use std::hint::black_box;
use std::task::Waker;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_codec::NvEncode;
use nativeview_style_live::{Code, Edit, Expr, LiveTemplate, TemplateOp, class_program};
use nativeview_view::origins::template::built_site_at;
use nativeview_view::prelude::*;

const BACKGROUND_PAIRS: u32 = 5_000;

fn ten_k_surface() -> impl View {
    Node::new()
        .child(For::new(
            || (0..BACKGROUND_PAIRS).collect::<Vec<_>>(),
            |i| *i,
            |_| Node::new().child(LeafNode::new()),
        ))
        .child(view! {
            Text("Alpha"); // @target
            {LeafNode::new().test_id("middle")}
            Text("Beta")
        })
}

fn target_pos() -> (u32, u32) {
    let (idx, line) = include_str!("live_template.rs")
        .lines()
        .enumerate()
        .find(|(_, l)| l.trim_end().ends_with("// @target"))
        .expect("target marker exists");
    let col = line.find("Text(\"Alpha\")").expect("anchor text") as u32 + 1;
    (idx as u32 + 1, col)
}

fn encode_tpl(line: u32, col: u32, tpl: LiveTemplate) -> Vec<u8> {
    vec![Edit {
        file: file!().into(),
        line,
        column: col,
        code: Code::Template(tpl),
    }]
    .encode_to_vec()
    .expect("encode live template")
}

fn bench_live_template_10k(c: &mut Criterion) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ten_k_surface);
    surface.reconcile(FrameId(1));
    assert!(surface.store().live_nodes().count() >= 10_000);

    let (line, col) = target_pos();
    let (hash, _, _) = built_site_at(file!(), line, col).expect("mounted target template");

    let swap_steps = [
        encode_tpl(
            line,
            col,
            LiveTemplate {
                built_hash: hash,
                ops: vec![
                    TemplateOp::Keep(1),
                    TemplateOp::Slot(0),
                    TemplateOp::Keep(0),
                ],
                texts: vec![],
                styles: vec![],
                props: vec![],
            },
        ),
        encode_tpl(
            line,
            col,
            LiveTemplate {
                built_hash: hash,
                ops: vec![
                    TemplateOp::Keep(0),
                    TemplateOp::Slot(0),
                    TemplateOp::Keep(1),
                ],
                texts: vec![],
                styles: vec![],
                props: vec![],
            },
        ),
    ];

    let wrap_steps = [
        encode_tpl(
            line,
            col,
            LiveTemplate {
                built_hash: hash,
                ops: vec![
                    TemplateOp::OpenNode {
                        style: Some(0),
                        props_start: 0,
                        props_len: 1,
                        line,
                        col,
                    },
                    TemplateOp::Keep(0),
                    TemplateOp::Slot(0),
                    TemplateOp::CloseNode,
                    TemplateOp::Keep(1),
                ],
                texts: vec![],
                styles: vec![class_program("p-4").expect("p-4")],
                props: vec![("test_id".into(), Expr::Str("wrap".into()))],
            },
        ),
        encode_tpl(
            line,
            col,
            LiveTemplate {
                built_hash: hash,
                ops: vec![
                    TemplateOp::Keep(0),
                    TemplateOp::Slot(0),
                    TemplateOp::Keep(1),
                ],
                texts: vec![],
                styles: vec![],
                props: vec![],
            },
        ),
    ];

    let mut group = c.benchmark_group("live_template/10000_nodes");
    let mut frame = 1u64;
    for (name, steps) in [("swap", &swap_steps), ("wrap_unwrap", &wrap_steps)] {
        group.bench_function(name, |b| {
            b.iter(|| {
                frame += 1;
                surface
                    .set_source_edits(black_box(&steps[frame as usize % 2]))
                    .expect("valid template");
                assert!(black_box(surface.poll_work(Waker::noop())));
                black_box(surface.reconcile(FrameId(frame)));
            });
        });
    }
    group.finish();

    let _ = surface.set_source_edits(&Vec::<Edit>::new().encode_to_vec().expect("clear edits"));
}

criterion_group!(benches, bench_live_template_10k);
criterion_main!(benches);
