//! Web adapter for `nativeview-shortcuts`: syncs committed `nv.shortcuts` rows via [`WebTableSystem`]
//! and sets [`WebKeyContext::prevent_default`] via an [`InputInterceptor`] so matching shortcuts
//! suppress browser defaults synchronously while still dispatching `KeyDown` to the app.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NodeId, ValidatedEvent};
use nativeview_backend_web::{
    WebBackend, WebKeyContext, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_engine::ext::input::{Disposition, InputHookId, InputInterceptor};
use nativeview_shortcuts::{
    ActiveShortcuts, PackedShortcutRule, PlatformKeyStyle, ShortcutBindings, ShortcutInput,
    Shortcuts,
};
use nativeview_store::{NodeStore, NvTable, TableSlot};

#[derive(Debug)]
struct ShortcutsShared {
    /// Per-owner `(node, rules, per_rule_pending_deadlines_ms)`.
    by_node: Vec<(NodeId, Vec<PackedShortcutRule>, Vec<u64>)>,
    /// Flattened active rules rebuilt only on `Shortcuts` commits/removals (0 allocs on keydown).
    flat: Vec<PackedShortcutRule>,
    /// Parallel per-rule expiration timestamps in ms (`0` = no deadline); empty when none.
    flat_deadlines: Vec<u64>,
    /// Lock-free mirror of `!self.flat.is_empty()` for O(1) keydown fast-path and lazy DOM
    /// listener attachment (`InputInterceptor::is_active`).
    has_rules: Arc<AtomicBool>,
}

impl ShortcutsShared {
    fn new(has_rules: Arc<AtomicBool>) -> Self {
        Self {
            by_node: Vec::new(),
            flat: Vec::new(),
            flat_deadlines: Vec::new(),
            has_rules,
        }
    }

    fn rebuild_flat(&mut self) {
        self.flat.clear();
        self.flat_deadlines.clear();
        let any_deadlines = self.by_node.iter().any(|(_, _, dls)| !dls.is_empty());
        for (_, rules, dls) in &self.by_node {
            for (idx, &rule) in rules.iter().enumerate() {
                self.flat.push(rule);
                if any_deadlines {
                    self.flat_deadlines.push(dls.get(idx).copied().unwrap_or(0));
                }
            }
        }
        self.has_rules.store(!self.flat.is_empty(), Ordering::Relaxed);
    }

    fn update_node(
        &mut self,
        node: NodeId,
        view: nativeview_shortcuts::ShortcutBindingsView<'_>,
    ) {
        let pending = view.pending_chord_count();
        if let Some((_, existing, dls)) = self.by_node.iter_mut().find(|(n, ..)| *n == node) {
            existing.clear();
            existing.extend(view.iter());
            dls.clear();
            for i in 0..pending {
                dls.push(view.pending_deadline_at(i));
            }
        } else {
            let dls: Vec<u64> = (0..pending).map(|i| view.pending_deadline_at(i)).collect();
            self.by_node.push((node, view.iter().collect(), dls));
        }
        self.rebuild_flat();
    }

    fn remove_node(&mut self, node: NodeId) {
        let before = self.by_node.len();
        self.by_node.retain(|(n, ..)| *n != node);
        if self.by_node.len() != before {
            self.rebuild_flat();
        }
    }

    fn clear(&mut self) {
        self.by_node.clear();
        self.flat.clear();
        self.flat_deadlines.clear();
        self.has_rules.store(false, Ordering::Relaxed);
    }

    #[inline]
    fn matches_prevent_default_at(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
        now_ms: u64,
    ) -> bool {
        ActiveShortcuts::slice_matches_prevent_default_at(
            &self.flat,
            &self.flat_deadlines,
            input,
            platform,
            now_ms,
        )
    }
}

/// `WebTableSystem` syncing `nv.shortcuts` rows into the shared rule cache.
#[derive(Debug, Clone)]
pub struct ShortcutsWebSystem {
    shared: Arc<Mutex<ShortcutsShared>>,
}

impl WebTableSystem for ShortcutsWebSystem {
    fn slot(&self) -> TableSlot {
        Shortcuts::slot()
    }

    fn priority(&self) -> u8 {
        20
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::REMOVE_NODE
    }

    fn commit_node(
        &self,
        _ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Ok(mut state) = self.shared.lock() else {
            return;
        };
        if let Some(row) = store.try_row::<Shortcuts>(node)
            && let Some(view) = store.resource::<ShortcutBindings>(row.bindings())
        {
            state.update_node(node, view);
        } else {
            state.remove_node(node);
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        if let Ok(mut state) = self.shared.lock() {
            state.remove_node(node);
        }
    }

    fn reset(&self) {
        if let Ok(mut state) = self.shared.lock() {
            state.clear();
        }
    }
}

/// Pass-through [`InputInterceptor`] marking [`WebKeyContext::prevent_default`] when the
/// highest-priority active shortcut rule matching a keydown requests `preventDefault()`.
#[derive(Debug, Clone)]
pub struct ShortcutsKeyInterceptor {
    shared: Arc<Mutex<ShortcutsShared>>,
    has_rules: Arc<AtomicBool>,
    platform: PlatformKeyStyle,
}

impl InputInterceptor<WebKeyContext> for ShortcutsKeyInterceptor {
    #[inline]
    fn is_active(&self) -> bool {
        self.has_rules.load(Ordering::Relaxed)
    }

    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
        if !self.has_rules.load(Ordering::Relaxed) {
            return Disposition::PassThrough;
        }
        let flags = ev.flags();
        let input = ShortcutInput {
            key: ev.key(),
            code: ev.code(),
            key_code: ev.key_code(),
            meta: flags.meta(),
            ctrl: flags.ctrl(),
            shift: flags.shift(),
            alt: flags.alt(),
            repeat: flags.repeat(),
            is_composing: flags.is_composing(),
            in_text_input: flags.in_text_input(),
            in_interactive_control: flags.in_interactive_control(),
        };
        let now_ms = ev.timestamp().0 / 1_000;
        if let Ok(state) = self.shared.lock()
            && state.matches_prevent_default_at(&input, self.platform, now_ms)
        {
            cx.prevent_default = true;
        }
        Disposition::PassThrough
    }
}

/// Installs [`ShortcutsWebSystem`] and [`ShortcutsKeyInterceptor`] onto `backend` using the
/// detected browser [`PlatformKeyStyle`].
pub fn install_shortcuts_web(backend: &mut WebBackend) -> InputHookId {
    #[cfg(target_arch = "wasm32")]
    let style = web_sys::window()
        .map(|w| w.navigator())
        .map(|nav| {
            PlatformKeyStyle::from_browser_strings(
                &nav.platform().unwrap_or_default(),
                &nav.user_agent().unwrap_or_default(),
            )
        })
        .unwrap_or_else(PlatformKeyStyle::current_compile_target);
    #[cfg(not(target_arch = "wasm32"))]
    let style = PlatformKeyStyle::current_compile_target();
    install_shortcuts_web_with_platform(backend, style)
}

/// Installs [`ShortcutsWebSystem`] and [`ShortcutsKeyInterceptor`] onto `backend` with an explicit
/// [`PlatformKeyStyle`] (useful in deterministic cross-platform tests).
pub fn install_shortcuts_web_with_platform(
    backend: &mut WebBackend,
    platform: PlatformKeyStyle,
) -> InputHookId {
    let has_rules = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Mutex::new(ShortcutsShared::new(Arc::clone(&has_rules))));
    backend.register_table_system(ShortcutsWebSystem {
        shared: Arc::clone(&shared),
    });
    backend.add_key_interceptor(ShortcutsKeyInterceptor {
        shared,
        has_rules,
        platform,
    })
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    use nativeview_abi::EventFlags;
    use nativeview_backend_web::{WebBackend, WebKeyDown};
    use nativeview_engine::ext::input::InputInterceptor;
    use nativeview_engine::StoreBackend;
    use nativeview_shortcuts::{
        ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings, ShortcutRegistry,
        ShortcutSpec, Shortcuts,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_test_support::count_allocs;

    use super::{
        install_shortcuts_web_with_platform, ShortcutsKeyInterceptor, ShortcutsShared,
        ShortcutsWebSystem,
    };

    nativeview_test_support::install_counting_allocator!();

    #[test]
    fn shortcuts_web_syncs_bindings_and_sets_prevent_default_synchronously() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = WebBackend::new();
        let _hook = install_shortcuts_web_with_platform(&mut backend, PlatformKeyStyle::Apple);

        let rules = vec![
            ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
                .allow_in_text_input()
                .pack(),
            ShortcutSpec::logical_char(ModFlags::EMPTY, '/').pack(),
            ShortcutSpec::logical_char(ModFlags::PRIMARY, 'p')
                .prevent_default(false)
                .pack(),
        ];

        let provider = {
            let mut tx = store.tx();
            let p = tx.create();
            tx.set_children(NodeId::ROOT, &[p]);
            tx.edit::<Shortcuts>(p)
                .bindings(Some(&ShortcutBindings::new(rules)));
            tx.commit_into(&mut changes);
            p
        };
        backend.commit(&store, &changes).expect("commit");

        // Cyrillic physical KeyK with Meta on Apple requests preventDefault while letting app run.
        let mut cyrillic_cmd_k = WebKeyDown::new("л", "KeyK", 75);
        cyrillic_cmd_k.modifiers = EventFlags::MOD_META;
        cyrillic_cmd_k.in_text_input = true;
        let disp = backend.run_key_down(&cyrillic_cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed));
        assert!(disp.prevents_default());

        // Bare `/` prevented outside text input, NOT inside text input.
        let mut slash_out = WebKeyDown::new("/", "Slash", 191);
        slash_out.in_text_input = false;
        assert!(backend.run_key_down(&slash_out, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        let mut slash_in = WebKeyDown::new("/", "Slash", 191);
        slash_in.in_text_input = true;
        assert!(!backend.run_key_down(&slash_in, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        // Rule with prevent_default(false) does NOT prevent default.
        let mut cmd_p = WebKeyDown::new("p", "KeyP", 80);
        cmd_p.modifiers = EventFlags::MOD_META;
        assert!(!backend.run_key_down(&cmd_p, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        // Removing the Shortcuts provider clears cached rules immediately.
        {
            let mut tx = store.tx();
            tx.set_children(NodeId::ROOT, &[]);
            tx.remove(provider);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit removal");
        assert!(!backend.run_key_down(&cyrillic_cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
    }

    #[test]
    fn shortcuts_web_respects_priority_shadowing() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = WebBackend::new();
        let _hook = install_shortcuts_web_with_platform(&mut backend, PlatformKeyStyle::Apple);

        let mut reg = ShortcutRegistry::new();
        let base_scope = reg.push_scope(0, true, false);
        let _ = reg.register(
            base_scope,
            ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
        );
        let override_scope = reg.push_scope(10, true, false);
        let _ = reg.register(
            override_scope,
            ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
                .prevent_default(false),
        );

        let owner = {
            let mut packed = Vec::new();
            reg.collect_active_packed(&mut packed);
            let mut tx = store.tx();
            let owner = tx.create();
            tx.set_resource(owner, Shortcuts::BINDINGS, Some(&ShortcutBindings::new(packed)));
            tx.set_children(NodeId::ROOT, &[owner]);
            tx.commit_into(&mut changes);
            owner
        };
        backend.commit(&store, &changes).expect("commit");

        let mut cmd_k = WebKeyDown::new("k", "KeyK", 75);
        cmd_k.modifiers = EventFlags::MOD_META;
        assert!(
            !backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default(),
            "higher-priority prevent_default(false) rule must shadow lower prevent_default(true)"
        );

        // Deactivating override scope restores lower scope's prevent_default(true).
        reg.update_scope(override_scope, 10, false, false);
        {
            let mut packed = Vec::new();
            reg.collect_active_packed(&mut packed);
            let mut tx = store.tx();
            tx.set_resource(owner, Shortcuts::BINDINGS, Some(&ShortcutBindings::new(packed)));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit update");
        assert!(backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
    }

    #[test]
    fn shortcuts_web_detach_reset_multi_owner_ime_and_zero_alloc_hot_path() {
        let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]).len());
        assert!(probe >= 1, "CountingAlloc positive control must observe allocations");

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = WebBackend::new();

        // Install manually with a cloned interceptor handle so we can assert `is_active()` directly.
        let has_rules = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(ShortcutsShared::new(Arc::clone(&has_rules))));
        let probe_interceptor = ShortcutsKeyInterceptor {
            shared: Arc::clone(&shared),
            has_rules: Arc::clone(&has_rules),
            platform: PlatformKeyStyle::Apple,
        };
        backend.register_table_system(ShortcutsWebSystem {
            shared: Arc::clone(&shared),
        });
        let _hook = backend.add_key_interceptor(probe_interceptor.clone());
        assert!(
            !probe_interceptor.is_active(),
            "0 active shortcuts must keep InputInterceptor::is_active() false for lazy keydown"
        );

        let cmd_k_rule = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).pack();
        let cmd_j_rule = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyJ).pack();
        let cmd_l_rule = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyL).pack();

        let mut cmd_k = WebKeyDown::new("k", "KeyK", 75);
        cmd_k.modifiers = EventFlags::MOD_META;
        let mut cmd_j = WebKeyDown::new("j", "KeyJ", 74);
        cmd_j.modifiers = EventFlags::MOD_META;
        let mut cmd_l = WebKeyDown::new("l", "KeyL", 76);
        cmd_l.modifiers = EventFlags::MOD_META;
        let mut cmd_k_ime = cmd_k.clone();
        cmd_k_ime.is_composing = true;

        // 0-rule fast path (lock-free AtomicBool short-circuit) is 0-alloc.
        let _ = backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Unconsumed));
        let (disp_empty, allocs_empty) = count_allocs(|| backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Unconsumed)));
        assert!(!disp_empty.prevents_default());
        assert_eq!(allocs_empty, 0, "0-rule fast-path run_key_down must perform 0 heap allocs");

        // Multi-owner (`by_node.len() > 1`): attach two providers `p1` and `p2`.
        let (p1, p2) = {
            let mut tx = store.tx();
            let p1 = tx.create();
            let p2 = tx.create();
            tx.set_children(NodeId::ROOT, &[p1, p2]);
            tx.edit::<Shortcuts>(p1)
                .bindings(Some(&ShortcutBindings::new(vec![cmd_k_rule])));
            tx.edit::<Shortcuts>(p2)
                .bindings(Some(&ShortcutBindings::new(vec![cmd_j_rule])));
            tx.commit_into(&mut changes);
            (p1, p2)
        };
        backend.commit(&store, &changes).expect("commit two owners");
        assert!(probe_interceptor.is_active());
        assert!(backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
        assert!(backend.run_key_down(&cmd_j, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        // IME composition suppression (`is_composing = true`) must NOT prevent default.
        assert!(
            !backend.run_key_down(&cmd_k_ime, || Some(nativeview_abi::KeyOutcome::Unconsumed)).prevents_default(),
            "IME composing keydown must never match shortcuts"
        );

        // Steady-state warm `run_key_down` with active rules performs 0 heap allocations.
        let (hit_disp, hit_allocs) = count_allocs(|| {
            let mut d = backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed));
            for _ in 0..64 {
                d = backend.run_key_down(black_box(&cmd_k), || Some(nativeview_abi::KeyOutcome::Consumed));
                let _ = black_box(backend.run_key_down(black_box(&cmd_l), || Some(nativeview_abi::KeyOutcome::Unconsumed)));
            }
            d
        });
        assert!(hit_disp.prevents_default());
        assert_eq!(hit_allocs, 0, "active-rule run_key_down must perform 0 heap allocs");

        // Update `p1` in-place from Cmd+K to Cmd+L while `p2` stays on Cmd+J.
        {
            let mut tx = store.tx();
            tx.edit::<Shortcuts>(p1)
                .bindings(Some(&ShortcutBindings::new(vec![cmd_l_rule])));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("update p1");
        assert!(!backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
        assert!(backend.run_key_down(&cmd_l, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
        assert!(backend.run_key_down(&cmd_j, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        // `tx.detach::<Shortcuts>(p1)` clears p1's rules while keeping p2 active.
        {
            let mut tx = store.tx();
            tx.detach::<Shortcuts>(p1);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("detach p1");
        assert!(probe_interceptor.is_active(), "p2 still owns Cmd+J");
        assert!(!backend.run_key_down(&cmd_l, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
        assert!(backend.run_key_down(&cmd_j, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        // `tx.detach::<Shortcuts>(p2)` clears the last owner and flips `is_active()` false.
        {
            let mut tx = store.tx();
            tx.detach::<Shortcuts>(p2);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("detach p2");
        assert!(!probe_interceptor.is_active());
        assert!(!backend.run_key_down(&cmd_j, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        // Re-attach on `p1`, then `backend.reset()` must clear cached rules and flip `is_active()` false.
        {
            let mut tx = store.tx();
            tx.edit::<Shortcuts>(p1)
                .bindings(Some(&ShortcutBindings::new(vec![cmd_k_rule])));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("re-attach p1");
        assert!(probe_interceptor.is_active());
        assert!(backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());

        backend.reset();
        assert!(!probe_interceptor.is_active(), "backend.reset() must clear has_rules");
        assert!(!backend.run_key_down(&cmd_k, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default());
    }

    #[test]
    fn shortcuts_web_focused_button_keeps_enter_and_space_unless_opted_in() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = WebBackend::new();
        let _hook = install_shortcuts_web_with_platform(&mut backend, PlatformKeyStyle::Apple);

        let rules = vec![
            ShortcutSpec::named(ModFlags::EMPTY, nativeview_shortcuts::NamedShortcutKey::Enter)
                .pack(),
            ShortcutSpec::logical_char(ModFlags::EMPTY, ' ')
                .allow_on_interactive_control()
                .pack(),
        ];
        {
            let mut tx = store.tx();
            let p = tx.create();
            tx.set_children(NodeId::ROOT, &[p]);
            tx.edit::<Shortcuts>(p)
                .bindings(Some(&ShortcutBindings::new(rules)));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit");

        // Enter while focused on a Button must NOT preventDefault so the button activates itself.
        let mut enter_on_btn = WebKeyDown::new("Enter", "Enter", 13);
        enter_on_btn.in_interactive_control = true;
        assert!(
            !backend
                .run_key_down(&enter_on_btn, || Some(nativeview_abi::KeyOutcome::Unconsumed))
                .prevents_default(),
            "focused interactive control must keep Enter"
        );

        // Enter when not on an interactive control prevents default as a page-wide shortcut.
        let enter_page = WebKeyDown::new("Enter", "Enter", 13);
        assert!(
            backend
                .run_key_down(&enter_page, || Some(nativeview_abi::KeyOutcome::Consumed))
                .prevents_default()
        );

        // Space explicitly opted in via allow_on_interactive_control() still prevents default.
        let mut space_on_btn = WebKeyDown::new(" ", "Space", 32);
        space_on_btn.in_interactive_control = true;
        assert!(
            backend
                .run_key_down(&space_on_btn, || Some(nativeview_abi::KeyOutcome::Consumed))
                .prevents_default()
        );

        assert!(nativeview_backend_web::events::keys::is_interactive_activation_element(
            "BUTTON", None, None, false
        ));
        assert!(nativeview_backend_web::events::keys::is_interactive_activation_element(
            "DIV",
            None,
            Some("button"),
            false
        ));
        assert!(!nativeview_backend_web::events::keys::is_interactive_activation_element(
            "DIV", None, None, false
        ));
    }
}
