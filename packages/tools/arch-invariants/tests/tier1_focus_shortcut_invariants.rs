//! Architectural invariant guards for Tier-1 focus recovery, `:focus-visible` modality,
//! store-backed declarative keyboard shortcuts, and Web `preventDefault()` discipline.

use nve_tables::semantics::StaticSemanticOracle;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_abi::{EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
use nve_arch_invariants::repo_index;
use nve_backend_web::key_events::{should_prevent_default_widget_key, ArrowAxes};
use nve_dioxus::prelude::*;
use nve_dioxus::DioxusSurface;
use nve_engine::{
    resolve_focus_recovery, snapshot_focus_anchor, FocusAnchor, FocusRecoveryResult,
    InteractionTracker,
};
use nve_store::{ChangeSet, NodeStore, NveTable};
use nve_tables::interaction::{resolve_focus_visible, FocusModality, InteractionState};
use nve_tables::tables::{
    register_core_tables, Interaction, Shortcuts, CORE_TABLE_DESCS,
};
use nve_tables::{
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput, ShortcutRegistry, ShortcutSpec,
};
use nve_ui::{use_shortcut, ShortcutProvider};

struct ThreadCountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOC: ThreadCountingAlloc = ThreadCountingAlloc;

// SAFETY: Delegates directly to `System` while counting allocations on the opted-in test thread.
unsafe impl GlobalAlloc for ThreadCountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        TRACK_THREAD.with(|active| {
            if active.get() {
                THREAD_ALLOCS.with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwards `layout` directly to the system allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards pointer and layout back to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        TRACK_THREAD.with(|active| {
            if active.get() {
                THREAD_ALLOCS.with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwards valid `System` allocation arguments to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|active| active.set(true));
    let out = f();
    TRACK_THREAD.with(|active| active.set(false));
    let count = THREAD_ALLOCS.with(|c| c.get());
    (out, count)
}

fn assert_allocator_probe_active() {
    let (_, probe_allocs) = measure_allocs(|| std::hint::black_box(vec![1u8, 2, 3, 4]));
    assert!(
        probe_allocs >= 1,
        "ThreadCountingAlloc positive control probe must record heap allocations"
    );
}

/// Enforces [INV:focus-unmount-recovery].
#[test]
fn focus_unmount_recovery_is_deterministic_zero_alloc_and_post_overlay() {
    assert_allocator_probe_active();
    register_core_tables();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (list, b0, b1, b2) = {
        let mut tx = store.tx();
        let list = tx.create();
        let b0 = tx.create();
        let b1 = tx.create();
        let b2 = tx.create();
        for b in [b0, b1, b2] {
            tx.edit::<Interaction>(b).focusable(true).tab_index(Some(0));
        }
        tx.set_children(list, &[b0, b1, b2]);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
        (list, b0, b1, b2)
    };

    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::with_capacity(32);
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(b1),
        FocusModality::Keyboard,
        &mut scratch,
    );

    // Unmount focused middle sibling b1 -> must recover deterministically to next sibling b2.
    {
        let mut tx = store.tx();
        tx.set_children(list, &[b0, b2]);
        tx.remove(b1);
        tx.commit_into(&mut changes);
    }

    let (res, allocs) = measure_allocs(|| {
        resolve_focus_recovery(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            FocusModality::Keyboard,
            None,
            None,
            &mut scratch,
        )
    });
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(b1),
            next: b2,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );
    assert_eq!(
        allocs, 0,
        "[INV:focus-unmount-recovery] resolve_focus_recovery must incur 0 heap allocs in steady state"
    );

    // Re-snapshot on b2 and verify 0 steady-state allocs during unchanged check.
    let (steady, steady_allocs) = measure_allocs(|| {
        snapshot_focus_anchor(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            Some(b2),
            FocusModality::Keyboard,
            &mut scratch,
        );
        resolve_focus_recovery(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            FocusModality::Keyboard,
            None,
            None,
            &mut scratch,
        )
    });
    assert_eq!(steady, FocusRecoveryResult::Unchanged);
    assert_eq!(
        steady_allocs, 0,
        "[INV:focus-unmount-recovery] steady-state focus anchor & recovery must incur 0 heap allocs"
    );

    // Structural guard: the one commit pipeline (`LaidOutScene::commit_frame_with`) MUST run
    // focus recovery strictly AFTER overlay reconciliation, and backends MUST commit through it
    // instead of re-sequencing the steps themselves.
    let idx = repo_index();
    let commit_src = idx
        .read_text("packages/core/layout/src/scene/commit.rs")
        .expect("read layout scene/commit.rs");
    let body = &commit_src[commit_src
        .find("pub fn commit_frame_with")
        .expect("commit_frame_with")..];
    let ov_pos = body
        .find("reconcile_overlays_if_needed")
        .expect("reconcile_overlays_if_needed call");
    let rec_pos = body
        .find("reconcile_focus_after_commit")
        .expect("reconcile_focus_after_commit call");
    assert!(
        rec_pos > ov_pos,
        "[INV:focus-unmount-recovery] LaidOutScene::commit_frame_with must run focus recovery after overlay reconciliation"
    );

    for path in [
        "packages/backends/skia/src/lib.rs",
        "packages/backends/headless/src/commit.rs",
        "packages/core/runtime/src/state.rs",
        "packages/core/runtime/src/surface.rs",
    ] {
        let src = idx.read_text(path).expect("read backend commit source");
        assert!(
            src.contains("commit_frame") || src.contains("commit_with("),
            "[INV:focus-unmount-recovery] {path} must commit through LaidOutScene::commit_frame"
        );
        for step in ["reconcile_focus_after_commit", "reconcile_overlays_if_needed"] {
            assert!(
                !src.contains(step),
                "[INV:focus-unmount-recovery] {path} must not re-sequence `{step}` outside commit_frame"
            );
        }
    }
}

/// Enforces [INV:focus-visible-modality].
#[test]
fn focus_visible_modality_matches_w3c_matrix_with_zero_allocs() {
    assert_allocator_probe_active();

    // Pointer focus on a button omits :focus-visible; pointer focus on text entry shows it;
    // keyboard focus always shows it; programmatic focus inherits last input modality.
    assert!(!resolve_focus_visible(
        FocusModality::Pointer,
        FocusModality::Keyboard,
        false
    ));
    assert!(resolve_focus_visible(
        FocusModality::Pointer,
        FocusModality::Pointer,
        true
    ));
    assert!(resolve_focus_visible(
        FocusModality::Keyboard,
        FocusModality::Pointer,
        false
    ));
    assert!(resolve_focus_visible(
        FocusModality::Programmatic,
        FocusModality::Keyboard,
        false
    ));
    assert!(!resolve_focus_visible(
        FocusModality::Programmatic,
        FocusModality::Pointer,
        false
    ));

    let mut tracker = InteractionTracker::new();
    let btn = NodeId::from_raw(10).unwrap();
    let input = NodeId::from_raw(11).unwrap();
    // Warm scratch buffers once (steady-state contract).
    tracker.set_focus_ex(Some(btn), FocusModality::Pointer, false);
    tracker.set_focus_ex(Some(input), FocusModality::Keyboard, true);

    let (_, allocs) = measure_allocs(|| {
        for _ in 0..100 {
            tracker.record_input_modality(FocusModality::Pointer);
            tracker.set_focus_ex(Some(btn), FocusModality::Pointer, false);
            assert!(!tracker.state(btn).contains(InteractionState::FOCUS_VISIBLE));
            tracker.set_focus_ex(Some(input), FocusModality::Pointer, true);
            assert!(tracker.state(input).contains(InteractionState::FOCUS_VISIBLE));
            tracker.record_input_modality(FocusModality::Keyboard);
            tracker.set_focus_ex(Some(btn), FocusModality::Programmatic, false);
            assert!(tracker.state(btn).contains(InteractionState::FOCUS_VISIBLE));
        }
    });
    assert_eq!(
        allocs, 0,
        "[INV:focus-visible-modality] InteractionTracker modality updates must incur 0 heap allocs"
    );
}

static INV_SHORTCUT_HITS: AtomicUsize = AtomicUsize::new(0);

#[component]
fn InvShortcutApp() -> Element {
    rsx! {
        ShortcutProvider {
            platform: PlatformKeyStyle::Apple,
            InvShortcutChild {}
        }
    }
}

#[component]
fn InvShortcutChild() -> Element {
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            INV_SHORTCUT_HITS.fetch_add(1, Ordering::Relaxed);
        },
    );
    rsx! { view {} }
}

/// Enforces [INV:shortcut-zero-alloc-dispatch].
#[test]
fn shortcut_registry_and_surface_dispatch_satisfy_alloc_and_table_invariants() {
    assert_allocator_probe_active();
    register_core_tables();

    assert!(
        CORE_TABLE_DESCS
            .iter()
            .any(|d| d.name == Shortcuts::DESC.name),
        "[INV:shortcut-zero-alloc-dispatch] Shortcuts core table must be registered in CORE_TABLE_DESCS"
    );
    assert_eq!(
        Shortcuts::DESC.defaults.len(),
        1,
        "[INV:shortcut-zero-alloc-dispatch] Shortcuts table must be a sparse 1-word core table"
    );

    let mut registry = ShortcutRegistry::new();
    let root = registry.push_scope(0, true, false);
    let _ = registry.register(
        root,
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
    );
    let input = ShortcutInput {
        key: "л",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };

    let (hit, reg_allocs) = measure_allocs(|| {
        let mut out = None;
        for _ in 0..100 {
            out = registry.resolve(&input, PlatformKeyStyle::Apple);
        }
        out
    });
    assert!(hit.is_some());
    assert_eq!(
        reg_allocs, 0,
        "[INV:shortcut-zero-alloc-dispatch] ShortcutRegistry::resolve must incur 0 heap allocs"
    );

    // End-to-end DioxusSurface fallback to Shortcuts owner when KeyDown targets NodeId::ROOT:
    // <= 2 upstream Dioxus event-boxing allocs per dispatch (0 NVE allocs).
    INV_SHORTCUT_HITS.store(0, Ordering::Relaxed);
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, InvShortcutApp);
    let _ = surface.reconcile(FrameId(1));

    let mut batch = EventBatchBuf::with_capacity(1, 32);
    batch.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(1),
        "л",
        "KeyK",
        EventFlags::MOD_META,
        75,
    );
    // Warm once so Dioxus internal caches settle.
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(INV_SHORTCUT_HITS.load(Ordering::Relaxed), 1);

    let (handled, dispatch_allocs) = measure_allocs(|| surface.dispatch_events(batch.as_validated()));
    assert!(handled);
    assert_eq!(INV_SHORTCUT_HITS.load(Ordering::Relaxed), 2);
    assert!(
        dispatch_allocs <= 2,
        "[INV:shortcut-zero-alloc-dispatch] DioxusSurface::dispatch_events exceeded <=2 upstream Dioxus boxing allocs: {dispatch_allocs}"
    );
}

/// Enforces [INV:web-prevent-default-guard].
#[test]
fn web_prevent_default_guard_bans_legacy_hacks_and_preserves_native_browser_keys() {
    let idx = repo_index();

    let key_events_src = idx
        .read_text("packages/backends/web/src/key_events.rs")
        .expect("read key_events.rs");
    assert!(
        !key_events_src.contains("eq_ignore_ascii_case(\"k\")"),
        "[INV:web-prevent-default-guard] hardcoded Cmd+K preventDefault hack must not exist in key_events.rs"
    );

    let docs_wasm_src = idx
        .read_text("examples/nve-docs-site/src/wasm/mod.rs")
        .expect("read docs-site wasm/mod.rs");
    assert!(
        !docs_wasm_src.contains("retarget_root_keydown"),
        "[INV:web-prevent-default-guard] legacy retarget_root_keydown hack must stay deleted in nve-docs-site"
    );

    let skia_kb_src = idx
        .read_text("hosts/skia-shell/src/window/keyboard.rs")
        .expect("read skia-shell keyboard.rs");
    assert!(
        !skia_kb_src.contains("fn find_keydown_target("),
        "[INV:web-prevent-default-guard] legacy downward DFS find_keydown_target guess must stay deleted in skia-shell"
    );

    // Native browser navigation & native <button> activation MUST NOT be preventDefault-ed.
    assert!(
        !should_prevent_default_widget_key(
            "ArrowLeft",
            EventFlags::MOD_META,
            false,
            "DIV",
            Some("tablist"),
            false,
            ArrowAxes::HORIZONTAL,
            true,
        ),
        "[INV:web-prevent-default-guard] Cmd+ArrowLeft browser back must never be prevented"
    );
    assert!(
        !should_prevent_default_widget_key(
            " ",
            EventFlags::EMPTY,
            false,
            "BUTTON",
            None,
            false,
            ArrowAxes::NONE,
            true,
        ),
        "[INV:web-prevent-default-guard] Space on native <button> must never be prevented"
    );
    assert!(
        should_prevent_default_widget_key(
            "ArrowRight",
            EventFlags::EMPTY,
            false,
            "DIV",
            Some("radiogroup"),
            false,
            ArrowAxes::BOTH,
            true,
        ),
        "[INV:web-prevent-default-guard] unmodified ArrowRight inside radiogroup must be prevented"
    );
}
