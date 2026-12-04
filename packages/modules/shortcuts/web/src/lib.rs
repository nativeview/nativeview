#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Web adapter for `nve-shortcuts`: syncs committed `nve.shortcuts` rows via [`WebTableSystem`]
//! and sets [`WebKeyContext::prevent_default`] via an [`InputInterceptor`] so matching shortcuts
//! suppress browser defaults synchronously while still dispatching `KeyDown` to the app.

use std::sync::{Arc, Mutex};

use nve_abi::{NodeId, ValidatedEvent};
use nve_backend_web::{
    WebBackend, WebKeyContext, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nve_engine::ext::input::{Disposition, InputHookId, InputInterceptor};
use nve_shortcuts::{
    ActiveShortcuts, PackedShortcutRule, PlatformKeyStyle, ShortcutBindings, ShortcutInput,
    Shortcuts,
};
use nve_store::{NodeStore, NveTable, TableSlot};

#[derive(Debug, Default)]
struct ShortcutsShared {
    /// Per-owner rules in stable order; typically 0 or 1 entry (the root `ShortcutProvider`).
    by_node: Vec<(NodeId, Vec<PackedShortcutRule>)>,
    /// Flattened active rules rebuilt only on `Shortcuts` commits/removals (0 allocs on keydown).
    flat: Vec<PackedShortcutRule>,
}

impl ShortcutsShared {
    fn rebuild_flat(&mut self) {
        self.flat.clear();
        for (_, rules) in &self.by_node {
            self.flat.extend_from_slice(rules);
        }
    }

    fn update_node(&mut self, node: NodeId, rules: impl Iterator<Item = PackedShortcutRule>) {
        if let Some((_, existing)) = self.by_node.iter_mut().find(|(n, _)| *n == node) {
            existing.clear();
            existing.extend(rules);
        } else {
            self.by_node.push((node, rules.collect()));
        }
        self.rebuild_flat();
    }

    fn remove_node(&mut self, node: NodeId) {
        let before = self.by_node.len();
        self.by_node.retain(|(n, _)| *n != node);
        if self.by_node.len() != before {
            self.rebuild_flat();
        }
    }

    fn clear(&mut self) {
        self.by_node.clear();
        self.flat.clear();
    }

    #[inline]
    fn matches_prevent_default(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> bool {
        ActiveShortcuts::slice_matches_prevent_default(&self.flat, input, platform)
    }
}

/// `WebTableSystem` syncing `nve.shortcuts` rows into the shared rule cache.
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
            state.update_node(node, view.iter());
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
    platform: PlatformKeyStyle,
}

impl InputInterceptor<WebKeyContext> for ShortcutsKeyInterceptor {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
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
        };
        if let Ok(state) = self.shared.lock()
            && state.matches_prevent_default(&input, self.platform)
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
    let platform = web_sys::window()
        .map(|w| w.navigator())
        .map(|nav| {
            PlatformKeyStyle::from_browser_strings(
                &nav.platform().unwrap_or_default(),
                &nav.user_agent().unwrap_or_default(),
            )
        })
        .unwrap_or_else(PlatformKeyStyle::current_compile_target);
    #[cfg(not(target_arch = "wasm32"))]
    let platform = PlatformKeyStyle::current_compile_target();
    install_shortcuts_web_with_platform(backend, platform)
}

/// Installs [`ShortcutsWebSystem`] and [`ShortcutsKeyInterceptor`] onto `backend` with an explicit
/// [`PlatformKeyStyle`] (useful in deterministic cross-platform tests).
pub fn install_shortcuts_web_with_platform(
    backend: &mut WebBackend,
    platform: PlatformKeyStyle,
) -> InputHookId {
    let shared = Arc::new(Mutex::new(ShortcutsShared::default()));
    backend.register_table_system(ShortcutsWebSystem {
        shared: Arc::clone(&shared),
    });
    backend.add_key_interceptor(ShortcutsKeyInterceptor { shared, platform })
}

#[cfg(test)]
mod tests {
    use nve_abi::EventFlags;
    use nve_backend_web::{WebBackend, WebKeyDown};
    use nve_engine::StoreBackend;
    use nve_shortcuts::{
        ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings, ShortcutRegistry,
        ShortcutSpec, Shortcuts,
    };
    use nve_store::{ChangeSet, NodeId, NodeStore};

    use super::install_shortcuts_web_with_platform;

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
                .bindings(Some(ShortcutBindings::new(rules)));
            tx.commit_into(&mut changes);
            p
        };
        backend.commit(&store, &changes).expect("commit");

        // Cyrillic physical KeyK with Meta on Apple requests preventDefault while letting app run.
        let mut cyrillic_cmd_k = WebKeyDown::new("л", "KeyK", 75);
        cyrillic_cmd_k.modifiers = EventFlags::MOD_META;
        cyrillic_cmd_k.in_text_input = true;
        let disp = backend.run_key_down(&cyrillic_cmd_k, || Some(false));
        assert!(disp.prevents_default());

        // Bare `/` prevented outside text input, NOT inside text input.
        let mut slash_out = WebKeyDown::new("/", "Slash", 191);
        slash_out.in_text_input = false;
        assert!(backend.run_key_down(&slash_out, || Some(false)).prevents_default());

        let mut slash_in = WebKeyDown::new("/", "Slash", 191);
        slash_in.in_text_input = true;
        assert!(!backend.run_key_down(&slash_in, || Some(false)).prevents_default());

        // Rule with prevent_default(false) does NOT prevent default.
        let mut cmd_p = WebKeyDown::new("p", "KeyP", 80);
        cmd_p.modifiers = EventFlags::MOD_META;
        assert!(!backend.run_key_down(&cmd_p, || Some(false)).prevents_default());

        // Removing the Shortcuts provider clears cached rules immediately.
        {
            let mut tx = store.tx();
            tx.set_children(NodeId::ROOT, &[]);
            tx.remove(provider);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit removal");
        assert!(!backend.run_key_down(&cyrillic_cmd_k, || Some(false)).prevents_default());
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
            tx.set_resource(owner, Shortcuts::BINDINGS, Some(ShortcutBindings::new(packed)));
            tx.set_children(NodeId::ROOT, &[owner]);
            tx.commit_into(&mut changes);
            owner
        };
        backend.commit(&store, &changes).expect("commit");

        let mut cmd_k = WebKeyDown::new("k", "KeyK", 75);
        cmd_k.modifiers = EventFlags::MOD_META;
        assert!(
            !backend.run_key_down(&cmd_k, || Some(false)).prevents_default(),
            "higher-priority prevent_default(false) rule must shadow lower prevent_default(true)"
        );

        // Deactivating override scope restores lower scope's prevent_default(true).
        reg.update_scope(override_scope, 10, false, false);
        {
            let mut packed = Vec::new();
            reg.collect_active_packed(&mut packed);
            let mut tx = store.tx();
            tx.set_resource(owner, Shortcuts::BINDINGS, Some(ShortcutBindings::new(packed)));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit update");
        assert!(backend.run_key_down(&cmd_k, || Some(false)).prevents_default());
    }
}
