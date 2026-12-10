use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_reactive::Signal;
use nativeview_shortcuts::{ActiveShortcuts, ShortcutBindings, Shortcuts};
use nativeview_store::NvTable;
use nativeview_tables::{FocusModality, LayoutDirection, TestIdExt};
use nativeview_ui::{
    use_shortcut, Button, Dialog, FocusScope, FocusableEntry, ModFlags, NamedShortcutKey,
    Orientation, PhysicalKeyCode, PlatformKeyStyle, RovingFocus, ShortcutHint, ShortcutInput,
    ShortcutProvider, ShortcutSpec, Theme, ThemeProvider,
};
use nativeview_view::{component, view, ReactiveSurface, View};

static CMD_K_HITS: AtomicUsize = AtomicUsize::new(0);
static SLASH_HITS: AtomicUsize = AtomicUsize::new(0);

#[component]
fn ShortcutTestInner(dialog_open: Signal<bool>) -> impl View {
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            CMD_K_HITS.fetch_add(1, Ordering::Relaxed);
        },
    );
    use_shortcut(
        ShortcutSpec::logical_char(ModFlags::EMPTY, '/'),
        move || {
            SLASH_HITS.fetch_add(1, Ordering::Relaxed);
        },
    );
    view! {
        ShortcutHint(
            spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
            test_id: "hint-cmd-k",
        )
        Dialog(
            open: dialog_open,
            keep_mounted: true,
            test_id: "sc-modal",
            title: "Test Modal",
            on_open_change: move |next: bool| dialog_open.set(next),
        ) {
            "Modal body"
        }
    }
}

fn find_by_test_id(store: &nativeview_store::NodeStore, tid: &str) -> Option<NodeId> {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<nativeview_tables::tables::DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
        {
            return Some(id);
        }
        stack.extend_from_slice(store.children(id));
    }
    None
}

#[test]
fn shortcut_provider_publishes_store_table_handles_cyrillic_and_respects_keep_mounted_dialog() {
    CMD_K_HITS.store(0, Ordering::Relaxed);
    SLASH_HITS.store(0, Ordering::Relaxed);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let dialog_open = Signal::new(false);
        ShortcutTestAppWithToggle::builder()
            .dialog_open(dialog_open)
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    // 1. Verify Shortcuts table is populated on NodeStore and WebEventState syncs it synchronously!
    let store = surface.store();
    let storage = store
        .table_storage(Shortcuts::slot())
        .expect("Shortcuts storage");
    let mut total_rules = 0usize;
    for &nid in storage.owners.iter().take(storage.row_count) {
        if !nid.is_null() && store.is_live(nid) {
            let row = store.try_row::<Shortcuts>(nid).unwrap();
            let view = store.resource::<ShortcutBindings>(row.bindings()).unwrap();
            total_rules += view.len();
        }
    }
    assert_eq!(
        total_rules, 3,
        "root scope should publish Cmd+K, /, and Cmd+O (closed keep_mounted dialog omitted)"
    );

    let mut active_shortcuts = ActiveShortcuts::new();
    active_shortcuts.sync(store, surface.last_changes());
    let cyrillic_k = ShortcutInput {
        key: "л",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };
    assert!(active_shortcuts.matches_prevent_default(&cyrillic_k, PlatformKeyStyle::Apple));

    // 2. Dispatch Cyrillic Cmd+K targeting NodeId::ROOT (unfocused!) -> falls back to Shortcuts owner!
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "л", code: "KeyK", flags: EventFlags::MOD_META, key_code: 75 });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(CMD_K_HITS.load(Ordering::Relaxed), 1);

    // 3. Bare `/` inside text input is suppressed; outside text input fires!
    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(2), key: "/", code: "Slash", flags: EventFlags::IN_TEXT_INPUT, key_code: 191 });
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(SLASH_HITS.load(Ordering::Relaxed), 0);

    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(3), key: "/", code: "Slash", flags: EventFlags::EMPTY, key_code: 191 });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(SLASH_HITS.load(Ordering::Relaxed), 1);

    // 4. Open keep_mounted Dialog via Cmd+O -> its modal shortcut barrier blocks background Cmd+K!
    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(4), key: "o", code: "KeyO", flags: EventFlags::MOD_META, key_code: 79 });
    assert!(surface.dispatch_events(batch.as_validated()));
    let _ = surface.reconcile(FrameId(2));
    active_shortcuts.sync(surface.store(), surface.last_changes());
    assert!(
        !active_shortcuts.matches_prevent_default(&cyrillic_k, PlatformKeyStyle::Apple),
        "open modal dialog must block background Cmd+K in published Shortcuts table"
    );

    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(5), key: "л", code: "KeyK", flags: EventFlags::MOD_META, key_code: 75 });
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(
        CMD_K_HITS.load(Ordering::Relaxed),
        1,
        "open modal must block background Cmd+K"
    );

    // 5. The modal scope binds no Escape: an unbound Escape is a close request, which the runtime
    // delivers as the dialog's target-only `close` -> background Cmd+K works again!
    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(6), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 27 });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert!(
        surface.take_close_request(),
        "unbound Escape is a close request"
    );
    assert!(
        surface.take_key_outcome().is_unconsumed(),
        "an unbound key down is unconsumed (Web default actions)"
    );
    assert!(!surface.take_key_outcome().is_unconsumed(), "taking resets it");
    let modal = find_by_test_id(surface.store(), "sc-modal").expect("modal dialog");
    batch.clear();
    batch.push_custom_with_flags(
        SurfaceId::ROOT,
        modal,
        TimestampUs(6),
        "close",
        &[],
        EventFlags::NO_BUBBLE,
    );
    assert!(surface.dispatch_events(batch.as_validated()));
    assert!(
        !surface.take_key_outcome().is_unconsumed(),
        "a batch without key downs reports nothing unconsumed"
    );
    let _ = surface.reconcile(FrameId(3));

    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(7), key: "л", code: "KeyK", flags: EventFlags::MOD_META, key_code: 75 });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(CMD_K_HITS.load(Ordering::Relaxed), 2);
}

#[component]
fn ShortcutTestAppWithToggle(dialog_open: Signal<bool>) -> impl View {
    view! {
        ThemeProvider(theme: Theme::default()) {
            ShortcutProvider(platform: PlatformKeyStyle::Apple) {
                ToggleBinding(dialog_open: dialog_open)
                ShortcutTestInner(dialog_open: dialog_open)
            }
        }
    }
}

#[component]
fn ToggleBinding(dialog_open: Signal<bool>) -> impl View {
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyO),
        move || {
            let cur = dialog_open.peek();
            dialog_open.set(!cur);
        },
    );
}

#[test]
fn focus_scope_recovers_nearest_sibling_and_roving_focus_supports_rtl() {
    let mut scope = FocusScope::with_items([
        FocusableEntry::new("a"),
        FocusableEntry::new("b"),
        FocusableEntry::new("c"),
        FocusableEntry::new("d"),
    ])
    .with_fallback("container");
    scope.set_modality(FocusModality::Keyboard);
    assert_eq!(scope.modality(), FocusModality::Keyboard);

    assert!(scope.focus("b"));
    // Unmount "b" -> recovers to following sibling "c" (NOT index 0 "a"!).
    scope.unregister("b");
    assert_eq!(scope.active(), Some("c"));

    // Disable "c" -> recovers to following sibling "d".
    scope.set_disabled("c", true);
    assert_eq!(scope.active(), Some("d"));

    // Unmount last item "d" -> recovers backward to surviving preceding sibling "a".
    scope.unregister("d");
    assert_eq!(scope.active(), Some("a"));

    // Unmount final enabled item "a" -> falls back to explicit fallback_id.
    scope.unregister("a");
    assert_eq!(scope.active(), Some("container"));

    // RovingFocus RTL flips ArrowLeft (forward) and ArrowRight (backward) in Horizontal mode.
    let mut roving = RovingFocus::with_items(
        Orientation::Horizontal,
        [
            FocusableEntry::new("t0"),
            FocusableEntry::new("t1"),
            FocusableEntry::new("t2"),
        ],
    )
    .with_direction(LayoutDirection::Rtl);
    assert_eq!(roving.active_id(), Some("t0"));
    assert_eq!(roving.handle_key("ArrowLeft"), Some(1));
    assert_eq!(roving.active_id(), Some("t1"));
    assert_eq!(roving.handle_key("ArrowRight"), Some(0));
    assert_eq!(roving.active_id(), Some("t0"));
}

static BTN_PRESS_HITS: AtomicUsize = AtomicUsize::new(0);
static ENTER_SHORTCUT_HITS: AtomicUsize = AtomicUsize::new(0);

#[component]
fn ButtonStopPropApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::default()) {
            ShortcutProvider(platform: PlatformKeyStyle::Apple) {
                ButtonStopPropInner()
            }
        }
    }
}

#[component]
fn ButtonStopPropInner() -> impl View {
    use_shortcut(
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter),
        move || {
            ENTER_SHORTCUT_HITS.fetch_add(1, Ordering::Relaxed);
        },
    );
    use_shortcut(
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Space),
        move || {
            ENTER_SHORTCUT_HITS.fetch_add(1, Ordering::Relaxed);
        },
    );
    view! {
        Button(
            test_id: "stop-prop-btn",
            on_press: move |()| {
                BTN_PRESS_HITS.fetch_add(1, Ordering::Relaxed);
            },
        ) {
            "Activate"
        }
    }
}

#[test]
fn native_button_enter_and_space_stop_propagation_to_enclosing_shortcuts() {
    nativeview_tables::tables::register_core_tables();
    BTN_PRESS_HITS.store(0, Ordering::Relaxed);
    ENTER_SHORTCUT_HITS.store(0, Ordering::Relaxed);

    let mut surface =
        ReactiveSurface::new(SurfaceId::ROOT, || ButtonStopPropApp::builder().build());
    let _ = surface.reconcile(FrameId(1));

    let btn_id = surface
        .store()
        .find_by_test_id("stop-prop-btn")
        .expect("stop-prop-btn mounted");

    for (i, (key, code, kc)) in [("Enter", "Enter", 13u32), (" ", "Space", 32u32)]
        .into_iter()
        .enumerate()
    {
        let mut batch = EventBatchBuf::with_capacity(1, 32);
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: btn_id, timestamp: TimestampUs((i + 1) as u64), key, code, flags: EventFlags::EMPTY, key_code: kc });
        assert!(surface.dispatch_events(batch.as_validated()));
    }

    assert_eq!(BTN_PRESS_HITS.load(Ordering::Relaxed), 2);
    assert_eq!(
        ENTER_SHORTCUT_HITS.load(Ordering::Relaxed),
        0,
        "Button Enter/Space activation must call stop_propagation so enclosing shortcuts do not fire"
    );
}
