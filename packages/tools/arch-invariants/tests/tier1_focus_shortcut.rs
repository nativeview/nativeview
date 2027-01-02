//! Architectural invariant guards for Tier-1 focus recovery, `:focus-visible` modality,
//! store-backed declarative keyboard shortcuts, and Web `preventDefault()` discipline.

use nativeview_engine::semantics::StaticSemanticOracle;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_arch_invariants::repo_index;
use nativeview_backend_web::key_events::{should_prevent_default_widget_key, ArrowAxes};
use nativeview_engine::{
    resolve_focus_recovery, snapshot_focus_anchor, FocusAnchor, FocusRecoveryResult,
    InteractionTracker,
};
use nativeview_shortcuts::{
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput, ShortcutRegistry, ShortcutSpec,
    Shortcuts,
};
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::interaction::{resolve_focus_visible, FocusModality, InteractionState};
use nativeview_tables::tables::{register_core_tables, Interaction, CORE_TABLE_DESCS};
use nativeview_ui::{use_shortcut, ShortcutProvider};
use nativeview_view::{component, view, Node, ReactiveSurface, View};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

/// Enforces [INV:focus-unmount-recovery].
#[test]
fn focus_unmount_recovery_is_deterministic_zero_alloc_and_post_overlay() {
    nativeview_test_support::assert_counts_only_this_thread();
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

    let (res, allocs) = count_allocs(|| {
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
    let (steady, steady_allocs) = count_allocs(|| {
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
        "packages/backends/skia/src/retained/trait_impl.rs",
        "packages/backends/headless/src/commit.rs",
        "packages/core/runtime/src/state.rs",
        "packages/core/runtime/src/surface.rs",
    ] {
        let src = idx.read_text(path).expect("read backend commit source");
        assert!(
            src.contains("commit_frame")
                || src.contains("commit_with(")
                || src.contains("commit_scene_with("),
            "[INV:focus-unmount-recovery] {path} must commit through LaidOutScene::commit_frame"
        );
        for step in ["reconcile_focus_after_commit", "reconcile_overlays_if_needed"] {
            assert!(
                !src.contains(step),
                "[INV:focus-unmount-recovery] {path} must not re-sequence `{step}` outside commit_frame"
            );
        }
    }

    // Verify `HeadlessBackend::commit_scene_with` and `commit_with` both route directly into
    // `commit_inner` -> `self.scene.commit_frame_with(...)` so Skia's `commit_scene_with` call
    // genuinely stays on the single commit pipeline.
    let headless_commit = idx
        .read_text("packages/backends/headless/src/commit.rs")
        .expect("read headless commit.rs");
    for fn_name in ["pub fn commit_scene_with", "pub fn commit_with"] {
        let start = headless_commit.find(fn_name).expect(fn_name);
        let tail = &headless_commit[start..];
        let body = &tail[..tail.find("\n    }").unwrap_or(tail.len())];
        assert!(
            body.contains("self.commit_inner("),
            "[INV:focus-unmount-recovery] HeadlessBackend::{fn_name} must delegate to commit_inner"
        );
    }
    let inner_start = headless_commit
        .find("fn commit_inner")
        .expect("commit_inner");
    let inner_body = &headless_commit[inner_start..];
    assert!(
        inner_body.contains("self.scene.commit_frame_with("),
        "[INV:focus-unmount-recovery] HeadlessBackend::commit_inner must commit through LaidOutScene::commit_frame_with"
    );

    // Single-source overlay return-focus: Dialog/Sheet return focus travels via `Overlay::return_focus_id`
    // and shared `resolve_focus_recovery`, never via a Web-only DOM `data-nv-return-focus` branch.
    let mut overlay_paths = vec![
        "packages/modules/web-html/web/src/overlay.rs".to_owned(),
        "packages/framework/ui/src/components/overlays/dialog.rs".to_owned(),
    ];
    let sheet_files: Vec<String> = idx
        .rs_files_under("packages/framework/ui/src/components/overlays/sheet")
        .into_iter()
        .filter(|rel| !idx.is_test_tooling(rel))
        .collect();
    assert!(
        !sheet_files.is_empty(),
        "[INV:focus-unmount-recovery] expected sheet production sources under overlays/sheet/"
    );
    overlay_paths.extend(sheet_files);
    for path in overlay_paths {
        let src = idx
            .read_text(&path)
            .unwrap_or_else(|| panic!("read overlay return-focus source: {path}"));
        for banned in ["data-nv-return-focus", "nv-return-focus", "restore_overlay_focus"] {
            assert!(
                !src.contains(banned),
                "[INV:focus-unmount-recovery] {path} must not contain Web-only return-focus branch `{banned}`"
            );
        }
    }
}

/// Enforces [INV:focus-visible-modality].
#[test]
fn focus_visible_modality_matches_w3c_matrix_with_zero_allocs() {
    nativeview_test_support::assert_counts_only_this_thread();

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

    let (_, allocs) = count_allocs(|| {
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
fn InvShortcutApp() -> impl View {
    view! {
        ShortcutProvider(platform: PlatformKeyStyle::Apple) {
            InvShortcutChild()
        }
    }
}

#[component]
fn InvShortcutChild() -> impl View {
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            INV_SHORTCUT_HITS.fetch_add(1, Ordering::Relaxed);
        },
    );
    Node::new()
}

/// Enforces [INV:shortcut-zero-alloc-dispatch].
#[test]
fn shortcut_registry_and_surface_dispatch_satisfy_alloc_and_table_invariants() {
    nativeview_test_support::assert_counts_only_this_thread();
    register_core_tables();

    assert!(
        !CORE_TABLE_DESCS
            .iter()
            .any(|d| d.name == Shortcuts::DESC.name),
        "[INV:shortcut-zero-alloc-dispatch] Shortcuts must live in standalone nativeview-shortcuts (not CORE_TABLE_DESCS)"
    );
    assert_eq!(
        Shortcuts::DESC.defaults.len(),
        1,
        "[INV:shortcut-zero-alloc-dispatch] Shortcuts table must be a sparse 1-word module table"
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

    let (hit, reg_allocs) = count_allocs(|| {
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

    // End-to-end ReactiveSurface fallback to Shortcuts owner when KeyDown targets NodeId::ROOT:
    // strictly 0 heap allocations per steady-state dispatch.
    INV_SHORTCUT_HITS.store(0, Ordering::Relaxed);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, InvShortcutApp::new);
    let _ = surface.reconcile(FrameId(1));

    let mut batch = EventBatchBuf::with_capacity(1, 32);
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "л", code: "KeyK", flags: EventFlags::MOD_META, key_code: 75 });
    // Warm once so internal caches settle.
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(INV_SHORTCUT_HITS.load(Ordering::Relaxed), 1);

    let (handled, dispatch_allocs) = count_allocs(|| surface.dispatch_events(batch.as_validated()));
    assert!(handled);
    assert_eq!(INV_SHORTCUT_HITS.load(Ordering::Relaxed), 2);
    assert_eq!(
        dispatch_allocs, 0,
        "[INV:shortcut-zero-alloc-dispatch] ReactiveSurface::dispatch_events must incur 0 heap allocs: {dispatch_allocs}"
    );
}

/// Enforces [INV:web-prevent-default-guard].
#[test]
fn web_prevent_default_guard_bans_legacy_hacks_and_preserves_native_browser_keys() {
    let idx = repo_index();

    let key_events_src = idx
        .read_text("packages/backends/web/src/events/keys.rs")
        .expect("read key_events.rs");
    assert!(
        !key_events_src.contains("eq_ignore_ascii_case(\"k\")"),
        "[INV:web-prevent-default-guard] hardcoded Cmd+K preventDefault hack must not exist in key_events.rs"
    );

    let docs_wasm_src = idx
        .read_text("examples/nativeview-docs-site/src/wasm/mod.rs")
        .expect("read docs-site wasm/mod.rs");
    assert!(
        !docs_wasm_src.contains("retarget_root_keydown"),
        "[INV:web-prevent-default-guard] legacy retarget_root_keydown hack must stay deleted in nativeview-docs-site"
    );

    let skia_kb_src = idx
        .read_text("packages/backends/skia-desktop/src/key/mod.rs")
        .expect("read skia-desktop key/mod.rs");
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

/// Cross-host parity & structural guard: `Focus` and `Blur` follow W3C target-only semantics
/// (non-bubbling) identically across Web (`focusin`/`focusout` root delegation) and native hosts
/// (`ReactiveSurface`, `skia-shell`, `SurfaceRuntime`).
#[test]
fn focus_and_blur_delivery_is_target_only_across_web_and_native_hosts() {
    use nativeview_abi::InteractionEvent;
    use nativeview_backend_web::events::{resolve_focus_dispatch, WebEventState};
    use nativeview_tables::TestIdExt;
    use std::cell::Cell;
    use std::rc::Rc;

    let parent_focus = Rc::new(Cell::new(0u32));
    let parent_blur = Rc::new(Cell::new(0u32));
    let child_focus = Rc::new(Cell::new(0u32));
    let child_blur = Rc::new(Cell::new(0u32));

    let (pf, pb, cf, cb) = (
        Rc::clone(&parent_focus),
        Rc::clone(&parent_blur),
        Rc::clone(&child_focus),
        Rc::clone(&child_blur),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .test_id("focus-parent")
            .on_focus(move |_| pf.set(pf.get() + 1))
            .on_blur(move |_| pb.set(pb.get() + 1))
            .child(Node::new().test_id("focus-child-plain"))
            .child(
                Node::new()
                    .test_id("focus-child-listening")
                    .on_focus(move |_| cf.set(cf.get() + 1))
                    .on_blur(move |_| cb.set(cb.get() + 1)),
            )
    });
    let _ = surface.reconcile(FrameId(1));

    let parent_id = surface.store().find_by_test_id("focus-parent").expect("parent");
    let plain_id = surface
        .store()
        .find_by_test_id("focus-child-plain")
        .expect("plain child");
    let listening_id = surface
        .store()
        .find_by_test_id("focus-child-listening")
        .expect("listening child");

    // 1. Native / ReactiveSurface dispatch: focusing/blurring a child without Focus/Blur listeners
    //    must NEVER bubble to an ancestor listener.
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SurfaceId::ROOT, plain_id, TimestampUs(1));
    batch.push_blur(SurfaceId::ROOT, plain_id, TimestampUs(2));
    assert!(!surface.dispatch_events(batch.as_validated()));
    assert_eq!((parent_focus.get(), parent_blur.get()), (0, 0));

    // Focusing/blurring a listening child fires ONLY the child, never the parent.
    batch.clear();
    batch.push_focus(SurfaceId::ROOT, listening_id, TimestampUs(3));
    batch.push_blur(SurfaceId::ROOT, listening_id, TimestampUs(4));
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!((child_focus.get(), child_blur.get()), (1, 1));
    assert_eq!((parent_focus.get(), parent_blur.get()), (0, 0));

    // Direct focus/blur on parent fires parent.
    batch.clear();
    batch.push_focus(SurfaceId::ROOT, parent_id, TimestampUs(5));
    batch.push_blur(SurfaceId::ROOT, parent_id, TimestampUs(6));
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!((parent_focus.get(), parent_blur.get()), (1, 1));

    // 2. Web root-delegated `focusin` / `focusout` on the same NodeStore. An ancestor may observe the focus within its
    //    subtree, so the web reports the focused node itself, and never the ancestor that listens. Delivered to the
    //    surface, that reaches the handlers of this node alone.
    let mut web_state = WebEventState::new();
    web_state.sync(surface.store(), surface.last_changes(), |_, _, _| {});
    for ev in [InteractionEvent::Focus, InteractionEvent::Blur] {
        assert_eq!(
            resolve_focus_dispatch(&web_state, [plain_id, parent_id].into_iter(), ev),
            Some(plain_id),
            "Web {ev:?} on plain child must name the child and not the ancestor that listens"
        );
        assert_eq!(
            resolve_focus_dispatch(&web_state, [plain_id].into_iter(), ev),
            None,
            "Web {ev:?} that nobody listens to must not be sent"
        );
        assert_eq!(
            resolve_focus_dispatch(&web_state, [listening_id, parent_id].into_iter(), ev),
            Some(listening_id),
            "Web {ev:?} on listening child must target child"
        );
        assert_eq!(
            resolve_focus_dispatch(&web_state, [parent_id].into_iter(), ev),
            Some(parent_id),
            "Web {ev:?} directly on parent must target parent"
        );
    }
    let before = [&parent_focus, &parent_blur, &child_focus, &child_blur].map(|count| count.get());
    for (chain, heard) in [([plain_id, parent_id], [0, 0, 0, 0]), ([listening_id, parent_id], [0, 0, 1, 1])] {
        let target = |ev| resolve_focus_dispatch(&web_state, chain.into_iter(), ev).expect("a listener in the chain");
        batch.clear();
        batch.push_focus(SurfaceId::ROOT, target(InteractionEvent::Focus), TimestampUs(7));
        batch.push_blur(SurfaceId::ROOT, target(InteractionEvent::Blur), TimestampUs(8));
        surface.dispatch_events(batch.as_validated());
        let now = [&parent_focus, &parent_blur, &child_focus, &child_blur].map(|count| count.get());
        assert_eq!(now, std::array::from_fn(|i| before[i] + heard[i]), "delivered from the web for {chain:?}");
    }

    // 3. Structural guard: Web `attach_focusin`/`attach_focusout` must resolve target-only via
    //    `resolve_focus_dispatch` (never `sinks.find(&chain, ...)`), matching `dispatch.rs`.
    let idx = repo_index();
    let dispatch_src = idx
        .read_text("packages/core/view/src/events/dispatch.rs")
        .expect("read dispatch.rs");
    assert!(
        dispatch_src.contains("InteractionEvent::Focus")
            && dispatch_src.contains("InteractionEvent::Blur"),
        "dispatch.rs must explicitly declare Focus/Blur non-bubbling"
    );

    let web_dom_src = idx
        .read_text("packages/backends/web/src/events/dom.rs")
        .expect("read web events/dom.rs");
    for (fn_name, ev_name) in [
        ("fn attach_focusin", "InteractionEvent::Focus"),
        ("fn attach_focusout", "InteractionEvent::Blur"),
    ] {
        let start = web_dom_src.find(fn_name).expect(fn_name);
        let tail = &web_dom_src[start..];
        let body = &tail[..tail.find("\n    fn ").unwrap_or(tail.len())];
        assert!(
            body.contains("resolve_focus_dispatch"),
            "{fn_name} must route through target-only resolve_focus_dispatch"
        );
        assert!(
            !body.contains("sinks.find(&chain"),
            "{fn_name} must not walk ancestor chain via sinks.find for {ev_name}"
        );
    }
}
