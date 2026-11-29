//! Store-backed declarative keyboard shortcut registry UI primitives:
//! [`ShortcutProvider`], [`ShortcutScope`], [`ModalShortcutScope`], [`use_shortcut`],
//! [`ShortcutHint`], and [`use_platform_key_style`] / [`use_is_apple_platform`].

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_core::{provide_context, try_consume_context, use_drop, use_hook, Element, EventHandler};
use dioxus_core_macro::{component, Props};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_abi::hash::HashMap;
use nve_dioxus::prelude::*;
use nve_dioxus::table_attr_fn;
use nve_tables::tables::{Display, ShortcutBindings, Shortcuts};
pub use nve_tables::{
    KeyMatchKind, KeyTrigger, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutId, ShortcutInput, ShortcutInputPolicy, ShortcutRegistry,
    ShortcutScopeId, ShortcutSpec,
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
    PlatformKeyStyle::current_compile_target()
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

/// Root provider publishing active [`ShortcutBindings`] into the sparse 1-word `Shortcuts` core
/// table (so Web `attach_keydown` calls synchronous `preventDefault()`) and dispatching global
/// keyboard shortcuts with zero allocations on the hot path.
///
/// Defaults to `display: contents` so wrapping any shell adds zero layout boxes.
#[component]
pub fn ShortcutProvider(
    #[props(default)] platform: Option<PlatformKeyStyle>,
    #[props(default)] nve_style: Option<TypedStyle>,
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

    let shortcuts_table = table_attr_fn(move |tx, node| {
        tx.edit::<Shortcuts>(node)
            .bindings(Some(ShortcutBindings::new(active_rules.clone())));
    });

    let wrapper_style = match nve_style {
        Some(custom) => custom,
        None => TypedStyle::new().display(Display::Contents),
    };
    let manager_for_key = Rc::clone(&ctx.manager);
    let key_platform = ctx.platform;

    rsx! {
        view {
            nve_table: shortcuts_table,
            nve_style: wrapper_style,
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
    let ctx = use_hook(try_consume_context::<ShortcutContext>);
    let scope_id = use_hook(|| {
        let c = ctx.as_ref()?;
        let id = c
            .manager
            .borrow_mut()
            .registry
            .push_scope(priority, active, blocks_lower_scopes);
        provide_context(ActiveShortcutScope(id));
        bump_revision(c.revision);
        Some(id)
    });

    if let (Some(c), Some(id)) = (&ctx, scope_id) {
        let changed = c.manager.borrow_mut().registry.update_scope(
            id,
            priority,
            active,
            blocks_lower_scopes,
        );
        if changed {
            bump_revision(c.revision);
        }
    }

    let drop_ctx = ctx.clone();
    use_drop(move || {
        if let (Some(c), Some(id)) = (drop_ctx, scope_id)
            && c.manager.borrow_mut().registry.pop_scope(id)
        {
            bump_revision(c.revision);
        }
    });

    rsx! { {children} }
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

#[component]
fn ModalEscapeBinding(on_escape: Option<EventHandler<()>>) -> Element {
    use_shortcut(
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape).allow_in_text_input(),
        move || {
            if let Some(handler) = on_escape {
                handler.call(());
            }
        },
    );
    rsx! {}
}

/// Modal shortcut barrier automatically mounted by [`crate::Dialog`], [`crate::Sheet`], and
/// [`crate::BottomSheet`]: blocks lower-scope shortcuts whenever `open == true` (and never when
/// closed with `keep_mounted: true`) while optionally wiring `Escape` dismissal.
#[component]
pub fn ModalShortcutScope(
    open: bool,
    #[props(default = 100)] priority: i16,
    #[props(default = true)] close_on_escape: bool,
    #[props(default)] on_escape: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    rsx! {
        ShortcutScope {
            priority,
            active: open,
            blocks_lower_scopes: true,
            if close_on_escape && on_escape.is_some() {
                ModalEscapeBinding { on_escape }
            }
            {children}
        }
    }
}

/// Compact platform-idiomatic keyboard shortcut badge (e.g. `⌘K` on Apple, `Ctrl+K` elsewhere).
#[component]
pub fn ShortcutHint(
    spec: ShortcutSpec,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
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
        .merge_opt(nve_style.as_ref());

    rsx! {
        text {
            test_id: test_id,
            nve_style: badge_style,
            "{label}"
        }
    }
}
