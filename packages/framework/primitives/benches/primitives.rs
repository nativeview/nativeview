//! Criterion benchmarks for zero-allocation headless primitive hot paths.

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_interop::traits::{HostToolkit, PlatformOs, SizeClass, TraitEnvironment};
use nativeview_primitives::{
    CorridorConfig, FocusTrap, FocusableEntry, HoverCorridor, Orientation, PointerSample,
    PresentationPolicy, Rect, RovingFocus, TypeaheadBuffer,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, Interaction};

fn bench_primitives(c: &mut Criterion) {
    let env = TraitEnvironment::default()
        .with::<PlatformOs>(PlatformOs::Ios)
        .with::<HostToolkit>(HostToolkit::UiKit)
        .with::<SizeClass>(SizeClass::Compact);
    let policy = PresentationPolicy::ADAPTIVE;

    c.bench_function("presentation_policy_resolve", |b| {
        b.iter(|| std::hint::black_box(policy.resolve_in(&env)));
    });

    let mut roving = RovingFocus::with_items(
        Orientation::Horizontal,
        ["a", "b", "c", "d", "e"]
            .into_iter()
            .map(FocusableEntry::new),
    );
    c.bench_function("roving_focus_arrow_next", |b| {
        b.iter(|| std::hint::black_box(roving.handle_key("ArrowRight")));
    });

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let root = {
        let mut tx = store.tx();
        let r = tx.create();
        let a = tx.create();
        let b = tx.create();
        let c_node = tx.create();
        for (n, lbl) in [(a, "first"), (b, "middle"), (c_node, "last")] {
            tx.edit::<DebugId>(n).id(lbl);
            tx.edit::<Interaction>(n).focusable(true);
        }
        tx.set_children(r, &[a, b, c_node]);
        tx.set_children(NodeId::ROOT, &[r]);
        tx.commit_into(&mut changes);
        r
    };
    let mut trap = FocusTrap::default();
    let _ = trap.activate_in_store(&store, root, None);
    c.bench_function("focus_trap_tab_cycle", |b| {
        b.iter(|| std::hint::black_box(trap.handle_key_in_store(&store, root, None, "Tab", false)));
    });

    let mut ta = TypeaheadBuffer::new();
    let labels = ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"];
    let mut now = 0u64;
    c.bench_function("typeahead_match", |b| {
        b.iter(|| {
            now = now.wrapping_add(1_000);
            ta.push_key("g", now);
            std::hint::black_box(ta.match_option(&labels, Some(0), |s| s, |_| false))
        });
    });

    let trigger = Rect::new(40.0, 100.0, 150.0, 32.0);
    let submenu = Rect::new(200.0, 100.0, 180.0, 200.0);
    let mut corridor = HoverCorridor::new(CorridorConfig::default());
    c.bench_function("hover_corridor_arm_and_move", |b| {
        b.iter(|| {
            corridor.arm(PointerSample::mouse(140.0, 116.0, 0), Some(trigger), Some(submenu));
            std::hint::black_box(corridor.on_pointer_move(
                PointerSample::mouse(175.0, 165.0, 16_000),
                Some(trigger),
                Some(submenu),
                &[],
            ))
        });
    });
}

criterion_group!(benches, bench_primitives);
criterion_main!(benches);
