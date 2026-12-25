//! Store-backed declarative keyboard shortcut registry UI primitives:
//! [`ShortcutProvider`], [`ShortcutScope`], modal shortcut barriers, [`use_shortcut`],
//! [`ShortcutHint`], and [`use_platform_key_style`] / [`use_is_apple_platform`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, try_use_context, untrack, CopyProp, Signal,
};
#[cfg(feature = "overlays")]
use nativeview_reactive::StoredValue;
pub use nativeview_shortcuts::{
    KeyMatchKind, KeyTrigger, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutBindings, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutRegistry, ShortcutScopeId, ShortcutSpec, Shortcuts,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, TextAlign};
use nativeview_view::{
    component, table_effect, AnyView, IntoProp, Node, OptProp, OptTextProp, Prop, Text, View,
};

use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

type ShortcutCallback = Rc<RefCell<Box<dyn FnMut()>>>;

struct ShortcutManager {
    registry: ShortcutRegistry,
    handlers: HashMap<ShortcutId, ShortcutCallback>,
    packed_scratch: Vec<PackedShortcutRule>,
}

impl ShortcutManager {
    fn new() -> Self {
        Self {
            registry: ShortcutRegistry::new(),
            handlers: HashMap::default(),
            packed_scratch: Vec::new(),
        }
    }
}

/// Reactive context provided by [`ShortcutProvider`] to descendant scopes and hints.
#[derive(Clone)]
pub struct ShortcutContext {
    manager: Rc<RefCell<ShortcutManager>>,
    revision: Signal<u64>,
    platform: PlatformKeyStyle,
}

/// Active shortcut scope token provided by [`ShortcutProvider`] and [`ShortcutScope`].
#[derive(Clone, Copy)]
pub struct ActiveShortcutScope(ShortcutScopeId);

#[inline]
fn bump_revision(revision: Signal<u64>) {
    let next = revision.peek().wrapping_add(1);
    let _ = revision.try_set(next);
}

/// Detects the current host's [`PlatformKeyStyle`] (`Apple` on macOS/iOS/Apple browsers,
/// `Standard` elsewhere).
pub fn detect_platform_key_style() -> PlatformKeyStyle {
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    if nativeview_style::PlatformKind::runtime().is_web()
        && let Some(nav) = web_sys::window().map(|w| w.navigator())
    {
        let platform = nav.platform().unwrap_or_default();
        let ua = nav.user_agent().unwrap_or_default();
        return PlatformKeyStyle::from_browser_strings(&platform, &ua);
    }
    if nativeview_interop::traits::PlatformOs::runtime().is_apple() {
        PlatformKeyStyle::Apple
    } else {
        PlatformKeyStyle::Standard
    }
}

/// Returns the active [`PlatformKeyStyle`] from the nearest [`ShortcutProvider`], or detects it.
pub fn use_platform_key_style() -> PlatformKeyStyle {
    try_use_context::<ShortcutContext>()
        .map(|ctx| ctx.platform)
        .unwrap_or_else(detect_platform_key_style)
}

/// Returns `true` when running under Apple modifier conventions (`⌘` for [`ModFlags::PRIMARY`]).
pub fn use_is_apple_platform() -> bool {
    use_platform_key_style() == PlatformKeyStyle::Apple
}

/// Root provider publishing active [`ShortcutBindings`] into the sparse 1-word `nv.shortcuts`
/// table (so `nativeview-shortcuts-web`'s `InputInterceptor` calls synchronous `preventDefault()`) and
/// dispatching global keyboard shortcuts with zero allocations on the hot path.
///
/// Defaults to `display: contents` so wrapping any shell adds zero layout boxes.
#[component]
pub fn ShortcutProvider(
    #[prop(optional, strip_option)] platform: Option<PlatformKeyStyle>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: AnyView,
) -> impl View {
    let revision = Signal::new(0u64);
    let mut mgr = ShortcutManager::new();
    let root_scope = mgr.registry.push_scope(0, true, false);
    let ctx = ShortcutContext {
        manager: Rc::new(RefCell::new(mgr)),
        revision,
        platform: platform.unwrap_or_else(detect_platform_key_style),
    };
    provide_context(ctx.clone());
    provide_context(ActiveShortcutScope(root_scope));

    let manager_for_table = Rc::clone(&ctx.manager);
    let mut prev_rules: Option<Vec<PackedShortcutRule>> = None;
    let bindings_mod = table_effect(revision, move |tx, node, _: &u64| {
        let active_rules: Vec<PackedShortcutRule> = {
            let mut mgr = manager_for_table.borrow_mut();
            let ShortcutManager {
                registry,
                packed_scratch,
                ..
            } = &mut *mgr;
            registry.collect_active_packed(packed_scratch);
            packed_scratch.clone()
        };
        if prev_rules.as_ref() == Some(&active_rules) {
            return;
        }
        tx.edit::<Shortcuts>(node)
            .bindings(Some(&ShortcutBindings::new(active_rules.clone())));
        prev_rules = Some(active_rules);
    });

    let manager_for_key = Rc::clone(&ctx.manager);
    let key_platform = ctx.platform;

    Node::new()
        .global_key_target(true)
        .with(bindings_mod)
        .style(move || {
            nv_style
                .get()
                .unwrap_or_else(|| TypedStyle::new().display(Display::Contents))
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            let input = ShortcutInput {
                key: ev.key(),
                code: ev.code(),
                key_code: ev.key_code(),
                meta: ev.meta(),
                ctrl: ev.ctrl(),
                shift: ev.shift(),
                alt: ev.alt(),
                repeat: ev.repeat(),
                is_composing: ev.is_composing(),
                in_text_input: ev.in_text_input(),
            };
            // Clone callback Rc and drop manager borrow BEFORE invoking user handler
            // so handlers can safely open modals, register shortcuts, or mutate signals.
            let matched_cb = {
                let mgr = manager_for_key.borrow();
                mgr.registry
                    .resolve(&input, key_platform)
                    .and_then(|id| mgr.handlers.get(&id).cloned())
            };
            if let Some(cb) = matched_cb {
                cx.stop_propagation();
                if let Ok(mut f) = cb.try_borrow_mut() {
                    (f)();
                }
            }
        })
        .child(children)
}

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

/// A scope registered in the nearest [`ShortcutProvider`].
#[derive(Clone)]
struct RegisteredScope {
    ctx: ShortcutContext,
    id: ShortcutScopeId,
}

/// Registers a scope in the nearest [`ShortcutProvider`] once, provides it to the calling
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
            let changed = eff_scope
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
/// [`ShortcutProvider`] root scope), updating reactively when `spec` changes and unregistering on
/// scope disposal.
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
                && s.ctx.manager.borrow_mut().registry.set_scope_active(s.id, false)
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

/// Compact platform-idiomatic keyboard shortcut badge (e.g. `⌘K` on Apple, `Ctrl+K` elsewhere).
#[component]
pub fn ShortcutHint(
    spec: Prop<ShortcutSpec>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let platform = use_platform_key_style();
    let spec = spec.into_copy();

    Text(move || {
        let mut label = String::with_capacity(16);
        spec.with(|s| s.format_into(platform, &mut label));
        label
    })
    .test_id(test_id)
    .style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .padding_xy(theme.spacing.xs, 2.0)
            .surface(TypedSurfaceStyle {
                background: theme.surface.subtle,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.sm,
                opacity: 1.0,
                box_shadow: None,
            })
            .text_style(TypedTextStyle {
                color: theme.text.secondary,
                font_size: theme.typography.caption.size,
                font_weight: 600,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
            .merge_opt(nv_style.get().as_ref())
    })
}

#[cfg(test)]
mod runtime_platform_shortcut_tests {
    use super::*;
    use nativeview_interop::traits::{scoped_runtime_platform_os, PlatformOs};

    #[test]
    fn detect_platform_key_style_follows_runtime_platform_os() {
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::MacOs);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Apple);
        }
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::Ios);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Apple);
        }
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::Windows);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Standard);
        }
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::Linux);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Standard);
        }
    }
}
