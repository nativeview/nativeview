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
    unconsumed_key: bool,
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
        self.unconsumed_key = !events.is_empty();
        false
    }

    fn take_unconsumed_key(&mut self) -> bool {
        std::mem::take(&mut self.unconsumed_key)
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
        unconsumed_key: false,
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
    cmd_k.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(1),
        "k",
        "KeyK",
        EventFlags::MOD_META | EventFlags::IN_TEXT_INPUT,
        75,
    );
    let out = rt
        .dispatch_events_with_outcome(cmd_k.as_validated())
        .expect("dispatch cmd_k");
    assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(key_count.load(Ordering::Relaxed), 1, "ShortcutProvider still receives KeyDown");

    // 2. '/' outside text input -> ConsumedPreventDefault; inside text input -> PassThrough.
    let mut slash_outside = EventBatchBuf::new();
    slash_outside.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(2),
        "/",
        "Slash",
        EventFlags::EMPTY,
        191,
    );
    assert_eq!(
        rt.dispatch_events_with_outcome(slash_outside.as_validated())
            .expect("dispatch slash_outside")
            .disposition,
        Disposition::ConsumedPreventDefault
    );

    let mut slash_in_input = EventBatchBuf::new();
    slash_in_input.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(3),
        "/",
        "Slash",
        EventFlags::IN_TEXT_INPUT,
        191,
    );
    assert_eq!(
        rt.dispatch_events_with_outcome(slash_in_input.as_validated())
            .expect("dispatch slash_in_input")
            .disposition,
        Disposition::PassThrough
    );

    // 3. IME composing suppresses matching shortcut.
    let mut cmd_k_ime = EventBatchBuf::new();
    cmd_k_ime.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(4),
        "k",
        "KeyK",
        EventFlags::MOD_META | EventFlags::COMPOSING,
        75,
    );
    assert_eq!(
        rt.dispatch_events_with_outcome(cmd_k_ime.as_validated())
            .expect("dispatch cmd_k_ime")
            .disposition,
        Disposition::PassThrough
    );

    // 4. Cmd+P has prevent_default(false) -> PassThrough.
    let mut cmd_p = EventBatchBuf::new();
    cmd_p.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(5),
        "p",
        "KeyP",
        EventFlags::MOD_META,
        80,
    );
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
