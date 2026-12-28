//! Integration and `CountingAlloc == 0` tests for [`ShortcutsRuntimeInterceptor`] inside
//! `nv_runtime::SurfaceRuntime`.

#![cfg(feature = "runtime")]

nativeview_test_support::install_counting_allocator!();

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_shortcuts::{
    install_shortcuts_runtime, ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings,
    ShortcutSpec, Shortcuts,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_test_support::count_allocs;
use nv_runtime::{AppFrame, Disposition, RuntimeApp, RuntimeBuilder};

struct ShortcutApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
    key_count: Arc<AtomicUsize>,
    key_outcome: nativeview_abi::KeyOutcome,
}

impl RuntimeApp for ShortcutApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !std::mem::take(&mut self.dirty) {
            return AppFrame::Clean;
        }
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.key_count.fetch_add(events.len(), Ordering::Relaxed);
        self.key_outcome = if events.is_empty() { nativeview_abi::KeyOutcome::Consumed } else { nativeview_abi::KeyOutcome::Unconsumed };
        false
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        std::mem::take(&mut self.key_outcome)
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

#[test]
fn shortcuts_runtime_interceptor_syncs_and_allocates_zero_bytes_when_warm() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let rules = vec![
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
            .allow_in_text_input()
            .pack(),
        ShortcutSpec::logical_char(ModFlags::EMPTY, '/').pack(),
        ShortcutSpec::logical_char(ModFlags::PRIMARY, 'p')
            .prevent_default(false)
            .pack(),
    ];
    {
        let mut tx = store.tx();
        let provider = tx.create();
        tx.set_children(NodeId::ROOT, &[provider]);
        tx.edit::<Shortcuts>(provider)
            .bindings(Some(&ShortcutBindings::new(rules)));
        tx.commit_into(&mut changes);
    }

    let key_count = Arc::new(AtomicUsize::new(0));
    let app = ShortcutApp {
        store,
        changes,
        dirty: true,
        key_count: Arc::clone(&key_count),
        key_outcome: nativeview_abi::KeyOutcome::Consumed,
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    let _hook_id = install_shortcuts_runtime(&mut rt, PlatformKeyStyle::Apple)
        .expect("install shortcuts runtime");
    let _ = rt.tick(0.0).expect("initial tick");

    // 1. Cmd+K (allow_in_text_input, prevent_default = true) -> ConsumedPreventDefault AND app gets KeyDown!
    let mut cmd_k = EventBatchBuf::new();
    cmd_k.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "k", code: "KeyK", flags: EventFlags::MOD_META | EventFlags::IN_TEXT_INPUT, key_code: 75 });
    let out = rt
        .dispatch_events_with_outcome(cmd_k.as_validated())
        .expect("dispatch cmd_k");
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(key_count.load(Ordering::Relaxed), 1, "ShortcutProvider still receives KeyDown");

    // 2. '/' outside text input -> ConsumedPreventDefault; inside text input -> PassThrough.
    let mut slash_outside = EventBatchBuf::new();
    slash_outside.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(2), key: "/", code: "Slash", flags: EventFlags::EMPTY, key_code: 191 });
    assert_eq!(
        rt.dispatch_events_with_outcome(slash_outside.as_validated())
            .expect("dispatch slash_outside")
            .disposition,
        Disposition::ConsumedPreventDefault
    );

    let mut slash_in_input = EventBatchBuf::new();
    slash_in_input.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(3), key: "/", code: "Slash", flags: EventFlags::IN_TEXT_INPUT, key_code: 191 });
    assert_eq!(
        rt.dispatch_events_with_outcome(slash_in_input.as_validated())
            .expect("dispatch slash_in_input")
            .disposition,
        Disposition::PassThrough
    );

    // 3. IME composing suppresses matching shortcut.
    let mut cmd_k_ime = EventBatchBuf::new();
    cmd_k_ime.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(4), key: "k", code: "KeyK", flags: EventFlags::MOD_META | EventFlags::COMPOSING, key_code: 75 });
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_k_ime.as_validated())
            .expect("dispatch cmd_k_ime")
            .disposition,
        Disposition::PassThrough
    );

    // 4. Cmd+P has prevent_default(false) -> PassThrough.
    let mut cmd_p = EventBatchBuf::new();
    cmd_p.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(5), key: "p", code: "KeyP", flags: EventFlags::MOD_META, key_code: 80 });
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_p.as_validated())
            .expect("dispatch cmd_p")
            .disposition,
        Disposition::PassThrough
    );

    // 5. Warm matching & non-matching dispatches allocate 0 bytes!
    key_count.store(0, Ordering::Relaxed);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..500 {
            assert_eq!(
                rt.dispatch_events_with_outcome(cmd_k.as_validated())
                    .expect("cmd_k")
                    .disposition,
                Disposition::ConsumedPreventDefault
            );
            assert_eq!(
                rt.dispatch_events_with_outcome(slash_in_input.as_validated())
                    .expect("slash_in_input")
                    .disposition,
                Disposition::PassThrough
            );
        }
    });
    assert_eq!(allocs, 0, "warm ShortcutsRuntimeInterceptor dispatch must allocate 0 bytes");
    assert_eq!(key_count.load(Ordering::Relaxed), 1_000);
}

#[test]
fn shortcuts_runtime_interceptor_handles_dynamic_store_mutations_and_repeat_suppression() {
    use std::sync::atomic::AtomicU8;

    // Phase 0: empty store; Phase 1: mount Cmd+K; Phase 2: remove Cmd+K.
    let phase = Arc::new(AtomicU8::new(0));
    struct DynamicShortcutApp {
        store: NodeStore,
        changes: ChangeSet,
        provider: Option<NodeId>,
        phase: Arc<AtomicU8>,
        applied_phase: u8,
    }
    impl RuntimeApp for DynamicShortcutApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            let target = self.phase.load(Ordering::Relaxed);
            if target == self.applied_phase && self.provider.is_some() {
                return AppFrame::Clean;
            }
            self.applied_phase = target;
            self.changes = ChangeSet::default();
            let mut tx = self.store.tx();
            let provider = match self.provider {
                Some(p) => p,
                None => {
                    let p = tx.create();
                    tx.set_children(NodeId::ROOT, &[p]);
                    self.provider = Some(p);
                    p
                }
            };
            match target {
                1 => {
                    let rules = vec![ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).pack()];
                    tx.edit::<Shortcuts>(provider)
                        .bindings(Some(&ShortcutBindings::new(rules)));
                }
                _ => {
                    tx.edit::<Shortcuts>(provider).bindings(None);
                }
            }
            tx.commit_into(&mut self.changes);
            AppFrame::Direct {
                changes: &self.changes,
            }
        }
        fn poll_async_work(&mut self) -> bool {
            self.phase.load(Ordering::Relaxed) != self.applied_phase
        }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }
        fn direct_store(&self) -> Option<&NodeStore> {
            Some(&self.store)
        }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            Some(&mut self.store)
        }
    }

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .app(Box::new(DynamicShortcutApp {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            provider: None,
            phase: Arc::clone(&phase),
            applied_phase: u8::MAX,
        }))
        .build();
    let _ = install_shortcuts_runtime(&mut rt, PlatformKeyStyle::Apple).expect("install");
    let _ = rt.tick(0.0).expect("tick 0");

    let mut cmd_k = EventBatchBuf::new();
    cmd_k.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "k", code: "KeyK", flags: EventFlags::MOD_META, key_code: 75 });
    let mut cmd_k_repeat = EventBatchBuf::new();
    cmd_k_repeat.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(2), key: "k", code: "KeyK", flags: EventFlags::MOD_META | EventFlags::MOD_REPEAT, key_code: 75 });

    // Phase 0 (empty): PassThrough.
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_k.as_validated())
            .expect("empty dispatch")
            .disposition,
        Disposition::PassThrough
    );

    // Phase 1 (Cmd+K mounted on tick 2): fresh Cmd+K -> ConsumedPreventDefault; repeat -> PassThrough.
    phase.store(1, Ordering::Relaxed);
    rt.wake_bridge().trigger();
    let _ = rt.tick(0.0).expect("tick 1");
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_k.as_validated())
            .expect("mounted dispatch")
            .disposition,
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_k_repeat.as_validated())
            .expect("repeat dispatch")
            .disposition,
        Disposition::PassThrough,
        "repeated key must be suppressed when allow_repeat is false"
    );

    // Phase 2 (Cmd+K removed on tick 3): reverts cleanly to PassThrough.
    phase.store(2, Ordering::Relaxed);
    rt.wake_bridge().trigger();
    let _ = rt.tick(0.0).expect("tick 2");
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_k.as_validated())
            .expect("removed dispatch")
            .disposition,
        Disposition::PassThrough
    );
}

#[test]
fn shortcuts_runtime_interceptor_yields_enter_and_space_to_focused_interactive_controls() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let rules = vec![
        ShortcutSpec::named(ModFlags::EMPTY, nativeview_shortcuts::NamedShortcutKey::Enter).pack(),
        ShortcutSpec::logical_char(ModFlags::EMPTY, ' ')
            .allow_on_interactive_control()
            .pack(),
    ];
    {
        let mut tx = store.tx();
        let provider = tx.create();
        tx.set_children(NodeId::ROOT, &[provider]);
        tx.edit::<Shortcuts>(provider)
            .bindings(Some(&ShortcutBindings::new(rules)));
        tx.commit_into(&mut changes);
    }

    let key_count = Arc::new(AtomicUsize::new(0));
    let app = ShortcutApp {
        store,
        changes,
        dirty: true,
        key_count: Arc::clone(&key_count),
        key_outcome: nativeview_abi::KeyOutcome::Consumed,
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    let _hook_id = install_shortcuts_runtime(&mut rt, PlatformKeyStyle::Apple)
        .expect("install shortcuts runtime");
    let _ = rt.tick(0.0).expect("initial tick");

    // Plain Enter on a focused Button (IN_INTERACTIVE_CONTROL) must NOT be prevented.
    let mut enter_on_btn = EventBatchBuf::new();
    enter_on_btn.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(1),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::IN_INTERACTIVE_CONTROL,
        key_code: 13,
    });
    assert_eq!(
        rt.dispatch_events_with_outcome(enter_on_btn.as_validated())
            .expect("enter on button")
            .disposition,
        Disposition::PassThrough
    );

    // Plain Enter off an interactive control DOES match and prevents default.
    let mut enter_page = EventBatchBuf::new();
    enter_page.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(2),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: 13,
    });
    assert_eq!(
        rt.dispatch_events_with_outcome(enter_page.as_validated())
            .expect("enter page")
            .disposition,
        Disposition::ConsumedPreventDefault
    );

    // Space opted-in via allow_on_interactive_control() still fires on a focused button.
    let mut space_on_btn = EventBatchBuf::new();
    space_on_btn.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(3),
        key: " ",
        code: "Space",
        flags: EventFlags::IN_INTERACTIVE_CONTROL,
        key_code: 32,
    });
    assert_eq!(
        rt.dispatch_events_with_outcome(space_on_btn.as_validated())
            .expect("space opt-in on button")
            .disposition,
        Disposition::ConsumedPreventDefault
    );
}
