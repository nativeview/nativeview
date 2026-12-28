//! Shortcut scope registration, [`ShortcutScope`], [`use_shortcut`], [`use_shortcut_with`], and
//! modal shortcut barriers.

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "overlays")]
use nativeview_reactive::StoredValue;
use nativeview_reactive::{
    CopyProp, Signal, create_effect, on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_shortcuts::{ShortcutRegistration, ShortcutScopeId, ShortcutSpec};
use nativeview_view::{AnyView, IntoProp, Prop, View, component};

use super::{ActiveShortcutScope, ShortcutCallback, ShortcutContext, bump_revision};

/// Priority-ordered keyboard shortcut scope.
///
/// When `active == false` (for example a closed `keep_mounted: true` modal dialog), neither the
/// scope's bindings nor its `blocks_lower_scopes` barrier take effect.
#[component]
pub fn ShortcutScope(
    #[prop(default = 0)] priority: Prop<i16>,
    #[prop(default = true)] active: Prop<bool>,
    #[prop(default = false)] blocks_lower_scopes: Prop<bool>,
    children: AnyView,
) -> impl View {
    let _ = use_registered_scope(
        priority.into_copy(),
        active.into_copy(),
        blocks_lower_scopes.into_copy(),
        None,
    );
    children
}

/// A scope registered in the nearest [`super::ShortcutProvider`].
#[derive(Clone)]
struct RegisteredScope {
    ctx: ShortcutContext,
    id: ShortcutScopeId,
}

/// Registers a scope in the nearest [`super::ShortcutProvider`] once, provides it to the calling
/// component's descendants ([`use_shortcut`]), reactively updates `(priority, active,
/// blocks_lower_scopes)` on changes, and pops it on scope disposal. `None` outside a provider.
fn use_registered_scope(
    priority: CopyProp<i16>,
    active: CopyProp<bool>,
    blocks_lower_scopes: CopyProp<bool>,
    rearm_epoch: Option<Signal<u64>>,
) -> Option<RegisteredScope> {
    let ctx = try_use_context::<ShortcutContext>()?;
    let init_priority = untrack(|| priority.get());
    let init_active = untrack(|| active.get());
    let init_blocks = untrack(|| blocks_lower_scopes.get());

    let id = ctx
        .manager
        .borrow_mut()
        .registry
        .push_scope(init_priority, init_active, init_blocks);
    provide_context(ActiveShortcutScope(id));
    bump_revision(ctx.revision);
    let registered = RegisteredScope { ctx, id };

    if priority.is_reactive()
        || active.is_reactive()
        || blocks_lower_scopes.is_reactive()
        || rearm_epoch.is_some()
    {
        let eff_scope = registered.clone();
        create_effect(move || {
            if let Some(epoch) = rearm_epoch {
                let _ = epoch.get();
            }
            let p = priority.get();
            let a = active.get();
            let b = blocks_lower_scopes.get();
            let changed =
                eff_scope
                    .ctx
                    .manager
                    .borrow_mut()
                    .registry
                    .update_scope(eff_scope.id, p, a, b);
            if changed {
                bump_revision(eff_scope.ctx.revision);
            }
        });
    }

    let drop_scope = registered.clone();
    on_cleanup(move || {
        if drop_scope
            .ctx
            .manager
            .borrow_mut()
            .registry
            .pop_scope(drop_scope.id)
        {
            bump_revision(drop_scope.ctx.revision);
        }
    });

    Some(registered)
}

/// Registers a declarative keyboard shortcut in the nearest [`ShortcutScope`] (or
/// [`super::ShortcutProvider`] root scope), updating reactively when `spec` changes and
/// unregistering on scope disposal.
pub fn use_shortcut<M>(spec: impl IntoProp<ShortcutSpec, M>, handler: impl FnMut() + 'static) {
    let spec_prop = spec.into_prop();
    let init_spec = untrack(|| spec_prop.get());
    debug_assert!(
        init_spec.validate_portable().is_ok(),
        "non-portable ShortcutSpec: {:?}",
        init_spec.validate_portable()
    );
    let Some(ctx) = try_use_context::<ShortcutContext>() else {
        return;
    };
    let Some(scope) = try_use_context::<ActiveShortcutScope>() else {
        return;
    };

    let cb: ShortcutCallback = Rc::new(RefCell::new(Box::new(handler)));
    let id = {
        let mut mgr = ctx.manager.borrow_mut();
        let id = mgr.registry.register(scope.0, init_spec);
        mgr.handlers.insert(id, cb);
        id
    };
    bump_revision(ctx.revision);

    if spec_prop.is_reactive() {
        let eff_ctx = ctx.clone();
        create_effect(move || {
            let next_spec = spec_prop.get();
            debug_assert!(
                next_spec.validate_portable().is_ok(),
                "non-portable ShortcutSpec: {:?}",
                next_spec.validate_portable()
            );
            let changed = eff_ctx
                .manager
                .borrow_mut()
                .registry
                .update_binding(id, next_spec);
            if changed {
                bump_revision(eff_ctx.revision);
            }
        });
    }

    on_cleanup(move || {
        let removed = {
            let mut mgr = ctx.manager.borrow_mut();
            mgr.handlers.remove(&id);
            mgr.registry.unregister(id)
        };
        if removed {
            bump_revision(ctx.revision);
        }
    });
}

/// Registers a full [`ShortcutRegistration`] (chords, alternatives, `group`/`label` introspection,
/// `capture`, and `within` subtree guard) in the nearest [`ShortcutScope`].
pub fn use_shortcut_with<M>(
    registration: impl IntoProp<ShortcutRegistration, M>,
    handler: impl FnMut() + 'static,
) {
    let reg_prop = registration.into_prop();
    let init_reg = untrack(|| reg_prop.get());
    let Some(ctx) = try_use_context::<ShortcutContext>() else {
        return;
    };
    let Some(scope) = try_use_context::<ActiveShortcutScope>() else {
        return;
    };

    let cb: ShortcutCallback = Rc::new(RefCell::new(Box::new(handler)));
    let id = {
        let mut mgr = ctx.manager.borrow_mut();
        let id = mgr.registry.register_with(scope.0, init_reg);
        mgr.handlers.insert(id, cb);
        id
    };
    bump_revision(ctx.revision);

    if reg_prop.is_reactive() {
        let eff_ctx = ctx.clone();
        create_effect(move || {
            let next_reg = reg_prop.get();
            let changed = eff_ctx
                .manager
                .borrow_mut()
                .registry
                .update_registration(id, next_reg);
            if changed {
                bump_revision(eff_ctx.revision);
            }
        });
    }

    on_cleanup(move || {
        let removed = {
            let mut mgr = ctx.manager.borrow_mut();
            mgr.handlers.remove(&id);
            mgr.registry.unregister(id)
        };
        if removed {
            bump_revision(ctx.revision);
        }
    });
}

/// Dispatch priority of a [`ModalShortcutBarrier`], above app scopes.
#[cfg(feature = "overlays")]
const MODAL_BARRIER_PRIORITY: i16 = 100;

/// Modal shortcut barrier of [`crate::Dialog`], [`crate::Sheet`] and [`crate::BottomSheet`],
/// mounted through `use_modal_close_latch`: a scope of the modal's subtree that blocks lower-scope
/// shortcuts while the modal is open (never while closed with `keep_mounted: true`). It binds no
/// `Escape`: an unconsumed `Escape` is a runtime close request delivered to the modal's `onclose`
/// ([INV:close-request-single-path]).
#[cfg(feature = "overlays")]
#[derive(Clone, Copy)]
pub struct ModalShortcutBarrier {
    scope: StoredValue<Option<RegisteredScope>>,
    rearm_epoch: Signal<u64>,
}

/// Mounts the calling modal's [`ModalShortcutBarrier`], active while `open`.
#[cfg(feature = "overlays")]
pub fn use_modal_shortcut_barrier(open: CopyProp<bool>) -> ModalShortcutBarrier {
    let rearm_epoch = Signal::new(0u64);
    let scope = use_registered_scope(
        CopyProp::from_static(MODAL_BARRIER_PRIORITY),
        open,
        CopyProp::from_static(true),
        Some(rearm_epoch),
    );
    ModalShortcutBarrier {
        scope: StoredValue::new(scope),
        rearm_epoch,
    }
}

#[cfg(feature = "overlays")]
impl ModalShortcutBarrier {
    /// Releases the barrier the moment the modal reports its close, so input dispatched before
    /// the next render (later in the same host batch, or in a host dispatch not rendered yet)
    /// reaches lower scopes. On the next reconcile, `rearm_epoch` re-applies `open`: a vetoed
    /// close re-arms the barrier automatically.
    pub fn release(self) {
        let _ = self.scope.try_with(|opt| {
            if let Some(s) = opt.as_ref()
                && s.ctx
                    .manager
                    .borrow_mut()
                    .registry
                    .set_scope_active(s.id, false)
            {
                bump_revision(s.ctx.revision);
            }
        });
        if self.rearm_epoch.is_alive() {
            let next = self.rearm_epoch.peek().wrapping_add(1);
            let _ = self.rearm_epoch.try_set(next);
        }
    }
}
