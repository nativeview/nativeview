//! `svg_picture!` expands to a compile-time validated, zero-decode, zero-rehash static
//! `SvgPicture` equal to `SvgPicture::from_markup` and zero-allocation on construct, clone,
//! equality, and warm `ResourceStore` / `NodeStore` interning.

#![forbid(unsafe_code)]

use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ResourceStore};
use nativeview_svg::{Paint, Svg, SvgPicture};
use nativeview_svg_macros::svg_picture;
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

/// Compile-time `const` evaluation proves zero runtime decode / validation / hashing.
const BAKED_MIXED: SvgPicture = svg_picture!("tests/mixed.svg");

#[test]
fn dense_static_picture_matches_checked_words_and_resource_hash() {
    // A compact grid of 1,024 paths expands to 65,536 commands. Revalidating and hashing
    // the whole stream in the expansion used to fail rustc's long_running_const_eval lint.
    const GRID: SvgPicture = svg_picture!("tests/fixtures/grid.svg");
    let grid = GRID;
    let words = grid.as_static_words().expect("static words");
    let checked = SvgPicture::from_static_words(words).expect("canonical words");
    assert_eq!(grid.shape_count(), 1024);
    assert_eq!(grid.shapes().iter().map(|s| s.path.len()).sum::<usize>(), 65_536);
    assert_eq!(grid.view_box, (10.0, -12.0, 1024.0, 1024.0));
    assert!(grid.has_current_color());
    assert!(!grid.has_defs());
    assert_eq!(grid, checked);
    assert_eq!(
        grid.validated_words_with_hash().expect("baked proof").hash(),
        checked.validated_words_with_hash().expect("checked proof").hash()
    );
    let mut store = ResourceStore::default();
    let first = store.intern(&grid);
    assert!(!first.is_none());
    assert_eq!(first, store.intern(&checked));
}

#[test]
fn baked_picture_equals_the_runtime_parse() {
    let baked: SvgPicture = svg_picture!("tests/mixed.svg");
    let parsed = SvgPicture::from_markup(include_str!("mixed.svg")).expect("valid markup");
    assert!(baked.as_static_words().is_some(), "baked picture must borrow static words");
    assert!(baked.has_current_color());
    assert_eq!(baked, BAKED_MIXED);
    assert_eq!(baked, parsed);
    assert_eq!(parsed, baked);
    assert_eq!(baked.content_hash, parsed.content_hash);
    let shapes = baked.shapes();
    let paints: Vec<_> = shapes.iter().map(|s| (s.fill, s.stroke)).collect();
    assert!(paints.iter().any(|(f, _)| *f == Some(Paint::CurrentColor { alpha: 64 })), "{paints:?}");
    assert!(paints.iter().any(|(f, _)| matches!(f, Some(Paint::Color(_)))), "{paints:?}");
}

#[test]
fn baked_picture_construct_clone_eq_and_warm_intern_are_zero_alloc() {
    // Positive probe proving CountingAlloc is active on this thread.
    let (_, probe) = measure_allocs(|| std::hint::black_box(vec![1u8; 32]));
    assert!(probe.allocs >= 1, "CountingAlloc must observe heap allocations");

    // Warm ResourceStore dedup slot + release work_stack once so steady-state intern/release
    // exercises the pre-validated fast path with 0 allocations.
    let mut resources = ResourceStore::default();
    let first_id = resources.intern(&BAKED_MIXED);
    assert!(!first_id.is_none());
    let warm_dup = resources.intern(&BAKED_MIXED);
    assert_eq!(warm_dup, first_id);
    resources.release(warm_dup);

    // Warm NodeStore + ChangeSet with one initial mount AND one steady-state edit so internal
    // transaction scratch buffers are pre-sized before measuring.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n).picture(Some(&BAKED_MIXED));
        tx.commit_into(&mut changes);
        n
    };
    {
        let mut tx = store.tx();
        tx.edit::<Svg>(node).picture(Some(&BAKED_MIXED));
        tx.commit_into(&mut changes);
    }

    let (_, pic_stats) = measure_allocs(|| {
        let p1 = svg_picture!("tests/mixed.svg");
        let p2 = p1.clone();
        assert_eq!(p1, p2);
        assert!(p1.as_static_words().is_some());
        let id = resources.intern(&p1);
        assert_eq!(id, first_id);
        resources.release(id);
    });
    assert_eq!(
        (pic_stats.allocs, pic_stats.bytes),
        (0, 0),
        "baked svg_picture! construct/clone/eq/warm ResourceStore::intern must perform 0 heap allocations"
    );

    let (_, commit_stats) = measure_allocs(|| {
        let p = svg_picture!("tests/mixed.svg");
        let mut tx = store.tx();
        tx.edit::<Svg>(node).picture(Some(&p));
        tx.commit_into(&mut changes);
    });
    assert_eq!(
        (commit_stats.allocs, commit_stats.bytes),
        (0, 0),
        "steady-state NodeStore commit with baked svg_picture! must perform 0 heap allocations"
    );
}
