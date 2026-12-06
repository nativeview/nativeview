//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nativeview-interop`.

use std::hint::black_box;

use nativeview_abi::SurfaceId;
use nativeview_interop::{
    EnvironmentOverrides, FrameworkKind, InteropError, InteropRuntime, SurfaceDescriptor,
    SurfaceEnvironment, SurfaceOrchestrator, ThemeContext,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn surface_orchestrator_lookups_and_reparent_zero_alloc_steady_state() {
    let mut runtime = InteropRuntime::new();
    let mut ids = Vec::with_capacity(8);
    let root = runtime
        .register_root(FrameworkKind::Flutter, "Root", SurfaceEnvironment::default())
        .unwrap();
    ids.push(root);
    let mut parent = root;
    for depth in 1..8 {
        let child = runtime
            .register_child(parent, FrameworkKind::Nv, format!("Child{depth}"))
            .unwrap();
        ids.push(child);
        parent = child;
    }
    let leaf = *ids.last().unwrap();

    let mut chain_buf = [SurfaceId::NULL; SurfaceOrchestrator::INLINE_ANCESTOR_CAP];

    // 1. Hot SurfaceOrchestrator reads + stack ancestor walk must perform 0 allocations.
    let (checksum, read_allocs) = count_allocs(|| {
        let mut acc = 0usize;
        for _ in 0..200 {
            for &sid in &ids {
                acc += runtime.surfaces().get(black_box(sid)).unwrap().children.len();
                acc += runtime.surfaces().children(black_box(sid)).unwrap().len();
            }
            acc += runtime.surfaces().roots().len();
            acc += runtime.surfaces().active_count();
            let len = runtime
                .surfaces()
                .ancestor_chain_into(black_box(leaf), &mut chain_buf)
                .unwrap()
                .unwrap();
            acc += len;
        }
        acc
    });
    black_box(checksum);
    assert_eq!(
        read_allocs, 0,
        "SurfaceOrchestrator hot reads must perform 0 heap allocations (saw {read_allocs})"
    );

    // 2. Cycle-rejection path in `reparent` must walk ancestors with 0 heap allocations.
    let (reparent_res, reparent_allocs) = count_allocs(|| {
        runtime.reparent_surface(black_box(root), Some(black_box(leaf)))
    });
    assert_eq!(
        reparent_res,
        Err(InteropError::InvalidParentCycle {
            surface: root,
            proposed_parent: leaf,
        })
    );
    assert_eq!(
        reparent_allocs, 0,
        "reparent cycle detection must perform 0 heap allocations (saw {reparent_allocs})"
    );
}

#[test]
fn inline_ancestor_cap_boundary_zero_alloc_at_32_and_heap_fallback_above_32() {
    let cap = SurfaceOrchestrator::INLINE_ANCESTOR_CAP;
    let mut runtime = InteropRuntime::new();
    let root = runtime
        .register_root(FrameworkKind::Flutter, "D0", SurfaceEnvironment::default())
        .unwrap();
    let mut cur = root;
    let mut at_cap = root;
    for depth in 1..(cap + 3) {
        cur = runtime
            .register_child(cur, FrameworkKind::Nv, format!("D{depth}"))
            .unwrap();
        if depth == cap - 1 {
            at_cap = cur;
        }
    }
    let beyond_cap = cur;

    // At depth == cap (32): ancestor_chain_into fits inline with 0 allocations.
    let mut buf = [SurfaceId::NULL; SurfaceOrchestrator::INLINE_ANCESTOR_CAP];
    let (len, cap_allocs) = count_allocs(|| {
        runtime
            .surfaces()
            .ancestor_chain_into(black_box(at_cap), &mut buf)
            .unwrap()
            .unwrap()
    });
    assert_eq!(len, cap);
    assert_eq!(
        cap_allocs, 0,
        "depth == INLINE_ANCESTOR_CAP ({cap}) must stay zero-alloc (saw {cap_allocs})"
    );

    // At depth > cap (35): ancestor_chain_into signals overflow (`Ok(None)`); the heap
    // `ancestor_chain` still answers.
    assert_eq!(
        runtime
            .surfaces()
            .ancestor_chain_into(beyond_cap, &mut buf)
            .unwrap(),
        None
    );
    assert_eq!(
        runtime.surfaces().ancestor_chain(beyond_cap).unwrap().len(),
        cap + 3
    );
}

#[test]
fn environment_update_pruning_and_override_child_zero_alloc_steady_state() {
    let mut rich_theme = ThemeContext::dark();
    for i in 0..16 {
        rich_theme
            .tokens
            .insert(format!("token.{i}"), format!("#{:06x}", i * 0x1111));
    }

    let mut root_theme = ThemeContext::default();
    for i in 0..8 {
        root_theme
            .tokens
            .insert(format!("root.{i}"), format!("#{:06x}", (i + 1) * 0x1010));
    }

    let mut orch = SurfaceOrchestrator::new();
    let root_env = SurfaceEnvironment {
        theme: root_theme,
        locale: "en-US".into(),
        scale_factor: 1.0,
        ..Default::default()
    };
    let root = orch
        .register_root(FrameworkKind::Nv, "root", root_env.clone())
        .unwrap();
    let ov_child = orch
        .register_surface(
            SurfaceDescriptor::new(FrameworkKind::Nv, "ov_child")
                .with_parent(root)
                .with_overrides(EnvironmentOverrides {
                    theme: Some(rich_theme.clone()),
                    scale_factor: Some(2.0),
                    locale: Some("ja-JP".into()),
                    ..Default::default()
                }),
        )
        .unwrap();
    let _grandchild = orch
        .register_child(ov_child, FrameworkKind::Nv, "gc")
        .unwrap();
    let ov_child_env = orch.get(ov_child).unwrap().environment.clone();

    // Warm event/stack capacity once before measuring steady-state allocations.
    let _ = orch.set_scale_factor(root, 1.5).unwrap();
    let _ = orch.set_scale_factor(root, 1.0).unwrap();
    let _ = orch.drain_events();

    // Positive probe ensures CountingAlloc actively detects heap allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe_allocs >= 1, "CountingAlloc positive probe must detect allocation");

    // 1. Unchanged-root update_environment performs 0 heap allocations.
    let unchanged_root_env = root_env.clone();
    let (root_upd, root_noop_allocs) = count_allocs(|| {
        orch.update_environment(black_box(root), unchanged_root_env)
            .unwrap()
    });
    assert!(root_upd.is_empty());
    assert_eq!(
        root_noop_allocs, 0,
        "unchanged-root update_environment must perform 0 allocations (saw {root_noop_allocs})"
    );

    // 2. Unchanged override-child update_environment & set_theme/set_scale_factor perform 0 heap allocations.
    let (child_upd, child_noop_allocs) =
        count_allocs(|| orch.update_environment(black_box(ov_child), ov_child_env).unwrap());
    assert!(child_upd.is_empty());
    assert_eq!(
        child_noop_allocs, 0,
        "unchanged override-child update_environment must perform 0 allocations (saw {child_noop_allocs})"
    );
    let same_rich_theme = rich_theme.clone();
    let (theme_upd, theme_noop_allocs) =
        count_allocs(|| orch.set_theme(black_box(ov_child), same_rich_theme).unwrap());
    assert!(theme_upd.is_empty());
    assert_eq!(
        theme_noop_allocs, 0,
        "no-op set_theme on override child must perform 0 allocations (saw {theme_noop_allocs})"
    );
    let (scale_upd, scale_noop_allocs) =
        count_allocs(|| orch.set_scale_factor(black_box(root), 1.0).unwrap());
    assert!(scale_upd.is_empty());
    assert_eq!(
        scale_noop_allocs, 0,
        "no-op set_scale_factor on root with rich tokens must perform 0 allocations (saw {scale_noop_allocs})"
    );

    // 3. Root scale change blocked by override child: compare against a standalone root with no
    //    children so pruned override-child + rich BTreeMap theme + grandchild do 0 extra allocations.
    let mut solo = SurfaceOrchestrator::new();
    let solo_root = solo
        .register_root(FrameworkKind::Nv, "solo", root_env)
        .unwrap();
    let _ = solo.set_scale_factor(solo_root, 1.5).unwrap();
    let _ = solo.set_scale_factor(solo_root, 1.0).unwrap();
    let _ = solo.drain_events();

    let (solo_upd, solo_allocs) =
        count_allocs(|| solo.set_scale_factor(black_box(solo_root), 2.5).unwrap());
    let (pruned_upd, pruned_allocs) =
        count_allocs(|| orch.set_scale_factor(black_box(root), 2.5).unwrap());
    assert_eq!(solo_upd, vec![solo_root]);
    assert_eq!(pruned_upd, vec![root]);
    assert_eq!(
        pruned_allocs, solo_allocs,
        "pruned override child + rich BTreeMap theme + grandchild must perform 0 extra allocations (pruned={pruned_allocs}, solo={solo_allocs})"
    );
}

#[cfg(feature = "crdt")]
#[test]
fn rga_list_warm_reads_zero_alloc() {
    use nativeview_interop::crdt::{OpId, PeerId, RgaList};

    let mut list = RgaList::<u32>::new();
    for seq in 1..=256u64 {
        list.push_back(OpId::new(PeerId(1), seq), seq as u32);
    }
    // Interleave concurrent same-anchor inserts and deletes to exercise rebuild & fast paths.
    let anchor = list.visible_ids()[10];
    list.insert_after(Some(anchor), OpId::new(PeerId(2), 500), 999);
    list.insert_after(Some(anchor), OpId::new(PeerId(3), 500), 1000);
    list.delete(list.visible_ids()[0]);
    list.delete(list.visible_ids()[64]);

    // Positive control probe ensures CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(vec![0u8; 32]));
    assert!(probe_allocs >= 1, "CountingAlloc positive probe must detect allocation");

    let (sum, read_allocs) = count_allocs(|| {
        let mut acc = 0u64;
        for _ in 0..200 {
            let ids = black_box(list.visible_ids());
            acc += ids.len() as u64;
            acc += black_box(list.all_ids()).len() as u64;
            acc += black_box(list.visible_len()) as u64;
            for node in list.iter_visible() {
                acc = acc.wrapping_add(u64::from(node.value));
            }
        }
        acc
    });
    black_box(sum);
    assert_eq!(
        read_allocs, 0,
        "warm RgaList reads (visible_ids, all_ids, visible_len, iter_visible) must perform 0 heap allocations (saw {read_allocs})"
    );
}
