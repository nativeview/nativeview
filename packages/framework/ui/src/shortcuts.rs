//! Store-backed declarative keyboard shortcut registry UI primitives:
//! [`ShortcutProvider`], [`ShortcutScope`], the modal [`ModalShortcutBarrier`], [`use_shortcut`],
//! [`ShortcutHint`], and [`use_platform_key_style`] / [`use_is_apple_platform`].

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_core::{provide_context, try_consume_context, use_drop, use_hook, Element};
use dioxus_core_macro::{component, Props};
#[cfg(feature = "overlays")]
use dioxus_signals::CopyValue;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::hash::HashMap;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{TableAttr, TableWriter};
pub use nativeview_shortcuts::{
    KeyMatchKind, KeyTrigger, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutBindings, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutRegistry, ShortcutScopeId, ShortcutSpec, Shortcuts,
};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::{Display, Interaction};

use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Writes `Interaction::global_key_target(true)` and `Shortcuts::bindings` with value-keyed
/// equality so unchanged shortcut sets skip resource rewrites on unrelated renders.
struct ShortcutsTableWriter {
    rules: Vec<PackedShortcutRule>,
}

impl TableWriter for ShortcutsTableWriter {
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.edit::<Interaction>(node).global_key_target(true);
        tx.edit::<Shortcuts>(node)
            .bindings(Some(&ShortcutBindings::new(self.rules.clone())));
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        if tx.store().has::<Interaction>(node) {
            tx.edit::<Interaction>(node).global_key_target(false);
        }
        tx.detach::<Shortcuts>(node);
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased Dioxus attribute diff: runs once per ShortcutProvider render after TypeId match"
    )]
    fn writes_same(&self, other: &dyn TableWriter) -> bool {
        (other as &dyn std::any::Any)
            .downcast_ref::<Self>()
            .is_some_and(|o| o.rules == self.rules)
    }

    // Writes both `Interaction::global_key_target` and `Shortcuts::bindings`, so `target_table()`
    // stays `None` per `TableWriter`'s single-table contract.
}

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

#[derive(Clone)]
struct ShortcutContext {
    manager: Rc<RefCell<ShortcutManager>>,
    revision: Signal<u64>,
    platform: PlatformKeyStyle,
}

#[derive(Clone, Copy)]
struct ActiveShortcutScope(ShortcutScopeId);

#[inline]
fn bump_revision(mut revision: Signal<u64>) {
    if let Ok(mut rev) = revision.try_write() {
        *rev = rev.wrapping_add(1);
    }
}

/// Detects the current host's [`PlatformKeyStyle`] (`Apple` on macOS/iOS/Apple browsers,
/// `Standard` elsewhere).
pub fn detect_platform_key_style() -> PlatformKeyStyle {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(nav) = web_sys::window().map(|w| w.navigator()) {
            let platform = nav.platform().unwrap_or_default();
            let ua = nav.user_agent().unwrap_or_default();
            return PlatformKeyStyle::from_browser_strings(&platform, &ua);
        }
    }
    PlatformKeyStyle::detect_current()
}

/// Returns the active [`PlatformKeyStyle`] from the nearest [`ShortcutProvider`], or detects it.
pub fn use_platform_key_style() -> PlatformKeyStyle {
    try_consume_context::<ShortcutContext>()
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
    #[props(default)] platform: Option<PlatformKeyStyle>,
    #[props(default)] nv_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let revision = use_signal(|| 0u64);
    let ctx = use_hook(|| {
        let mut mgr = ShortcutManager::new();
        let root_scope = mgr.registry.push_scope(0, true, false);
        let ctx = ShortcutContext {
            manager: Rc::new(RefCell::new(mgr)),
            revision,
            platform: platform.unwrap_or_else(detect_platform_key_style),
        };
        provide_context(ctx.clone());
        provide_context(ActiveShortcutScope(root_scope));
        ctx
    });

    // Subscribe strictly to registry mutation revisions.
    let _rev = *ctx.revision.read();
    let active_rules: Vec<PackedShortcutRule> = {
        let mut mgr = ctx.manager.borrow_mut();
        let ShortcutManager {
            registry,
            packed_scratch,
            ..
        } = &mut *mgr;
        registry.collect_active_packed(packed_scratch);
        packed_scratch.clone()
    };

    let shortcuts_table = TableAttr::new(ShortcutsTableWriter {
        rules: active_rules,
    });

    let wrapper_style = match nv_style {
        Some(custom) => custom,
        None => TypedStyle::new().display(Display::Contents),
    };
    let manager_for_key = Rc::clone(&ctx.manager);
    let key_platform = ctx.platform;

    rsx! {
        view {
            nv_table: shortcuts_table,
            nv_style: wrapper_style,
            onkeydown: move |ev: KeyEvent| {
                let data = ev.data();
                let input = ShortcutInput {
                    key: data.key.as_str(),
                    code: data.code.as_str(),
                    key_code: data.key_code,
                    meta: data.meta,
                    ctrl: data.ctrl,
                    shift: data.shift,
                    alt: data.alt,
                    repeat: data.repeat,
                    is_composing: data.is_composing,
                    in_text_input: data.in_text_input,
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
                    ev.stop_propagation();
                    if let Ok(mut f) = cb.try_borrow_mut() {
                        (f)();
                    }
                }
            },
            {children}
        }
    }
}

/// Priority-ordered keyboard shortcut scope.
///
/// When `active == false` (for example a closed `keep_mounted: true` modal dialog), neither the
/// scope's bindings nor its `blocks_lower_scopes` barrier take effect.
#[component]
pub fn ShortcutScope(
    #[props(default = 0)] priority: i16,
    #[props(default = true)] active: bool,
    #[props(default = false)] blocks_lower_scopes: bool,
    children: Element,
) -> Element {
    let _ = use_registered_scope(priority, active, blocks_lower_scopes);
    rsx! { {children} }
}

/// A scope registered in the nearest [`ShortcutProvider`].
#[derive(Clone)]
struct RegisteredScope {
    ctx: ShortcutContext,
    id: ShortcutScopeId,
}

/// Registers a scope in the nearest [`ShortcutProvider`] once, provides it to the calling
/// component's descendants ([`use_shortcut`]), re-applies `(priority, active,
/// blocks_lower_scopes)` on every render and pops it on drop. `None` outside a provider.
fn use_registered_scope(
    priority: i16,
    active: bool,
    blocks_lower_scopes: bool,
) -> Option<RegisteredScope> {
    let scope = use_hook(|| {
        let ctx = try_consume_context::<ShortcutContext>()?;
        let id = ctx
            .manager
            .borrow_mut()
            .registry
            .push_scope(priority, active, blocks_lower_scopes);
        provide_context(ActiveShortcutScope(id));
        bump_revision(ctx.revision);
        Some(RegisteredScope { ctx, id })
    });
    if let Some(s) = &scope {
        let changed = s.ctx.manager.borrow_mut().registry.update_scope(
            s.id,
            priority,
            active,
            blocks_lower_scopes,
        );
        if changed {
            bump_revision(s.ctx.revision);
        }
    }
    let drop_scope = scope.clone();
    use_drop(move || {
        if let Some(s) = drop_scope
            && s.ctx.manager.borrow_mut().registry.pop_scope(s.id)
        {
            bump_revision(s.ctx.revision);
        }
    });
    scope
}

/// Registers a declarative keyboard shortcut in the nearest [`ShortcutScope`] (or
/// [`ShortcutProvider`] root scope), updating in place on re-renders and unregistering on drop.
pub fn use_shortcut(spec: ShortcutSpec, handler: impl FnMut() + 'static) {
    debug_assert!(
        spec.validate_portable().is_ok(),
        "non-portable ShortcutSpec: {:?}",
        spec.validate_portable()
    );
    let state = use_hook(|| {
        let ctx = try_consume_context::<ShortcutContext>()?;
        let scope = try_consume_context::<ActiveShortcutScope>()?;
        let cb: ShortcutCallback = Rc::new(RefCell::new(Box::new(|| {})));
        let id = {
            let mut mgr = ctx.manager.borrow_mut();
            let id = mgr.registry.register(scope.0, spec);
            mgr.handlers.insert(id, Rc::clone(&cb));
            id
        };
        bump_revision(ctx.revision);
        Some((ctx, id, cb))
    });

    if let Some((ref ctx, id, ref cb)) = state {
        if let Ok(mut slot) = cb.try_borrow_mut() {
            *slot = Box::new(handler);
        }
        let changed = ctx.manager.borrow_mut().registry.update_binding(id, spec);
        if changed {
            bump_revision(ctx.revision);
        }
    }

    let drop_state = state.as_ref().map(|(c, id, _)| (c.clone(), *id));
    use_drop(move || {
        if let Some((c, id)) = drop_state {
            let removed = {
                let mut mgr = c.manager.borrow_mut();
                mgr.handlers.remove(&id);
                mgr.registry.unregister(id)
            };
            if removed {
                bump_revision(c.revision);
            }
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
pub(crate) struct ModalShortcutBarrier(CopyValue<Option<RegisteredScope>>);

/// Mounts the calling modal's [`ModalShortcutBarrier`], active while `open`.
#[cfg(feature = "overlays")]
pub(crate) fn use_modal_shortcut_barrier(open: bool) -> ModalShortcutBarrier {
    let scope = use_registered_scope(MODAL_BARRIER_PRIORITY, open, true);
    ModalShortcutBarrier(use_hook(|| CopyValue::new(scope)))
}

#[cfg(feature = "overlays")]
impl ModalShortcutBarrier {
    /// Releases the barrier the moment the modal reports its close, so input dispatched before
    /// the next render (later in the same host batch, or in a host dispatch not rendered yet)
    /// reaches lower scopes. The next render re-applies `open`: a vetoed close re-arms it.
    pub(crate) fn release(self) {
        if let Some(s) = self.0.peek().as_ref()
            && s.ctx.manager.borrow_mut().registry.set_scope_active(s.id, false)
        {
            bump_revision(s.ctx.revision);
        }
    }
}

/// Compact platform-idiomatic keyboard shortcut badge (e.g. `⌘K` on Apple, `Ctrl+K` elsewhere).
#[component]
pub fn ShortcutHint(
    spec: ShortcutSpec,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let platform = use_platform_key_style();
    let mut label = String::with_capacity(16);
    spec.format_into(platform, &mut label);

    let badge_style = TypedStyle::new()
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
        .merge_opt(nv_style.as_ref());

    rsx! {
        text {
            test_id: test_id,
            nv_style: badge_style,
            "{label}"
        }
    }
}
