//! Store-backed declarative keyboard shortcut registry UI primitives:
//! [`ShortcutProvider`], [`ShortcutScope`], modal shortcut barriers, [`use_shortcut`],
//! [`ShortcutHint`], and [`use_platform_key_style`] / [`use_is_apple_platform`].

mod hint;
mod hooks;
pub use hint::ShortcutHint;
pub use hooks::{ShortcutScope, use_shortcut, use_shortcut_with};
#[cfg(feature = "overlays")]
pub use hooks::{ModalShortcutBarrier, use_modal_shortcut_barrier};

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_abi::hash::HashMap;
use nativeview_reactive::{
    Memo, Signal, StoredValue, Task, on_cleanup, provide_context, try_use_context, untrack,
};
pub use nativeview_shortcuts::{
    ActiveShortcutInfo, DEFAULT_CHORD_TIMEOUT_MS, HeldModifiersState, KeyMatchKind, KeyTrigger,
    MAX_CHORD_STEPS, ModFlags, NamedShortcutKey, PackedChord, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutBindings, ShortcutControlPolicy, ShortcutId, ShortcutInput,
    ShortcutInputPolicy, ShortcutRegistration, ShortcutRegistry, ShortcutResolution,
    ShortcutScopeId, ShortcutSequence, ShortcutSpec, Shortcuts,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_view::{AnyView, Node, OptProp, View, component, table_effect};

pub(super) type ShortcutCallback = Rc<RefCell<Box<dyn FnMut()>>>;

pub(super) struct ShortcutManager {
    pub(super) registry: ShortcutRegistry,
    pub(super) handlers: HashMap<ShortcutId, ShortcutCallback>,
    packed_scratch: Vec<PackedShortcutRule>,
    deadlines_scratch: Vec<u64>,
    held: HeldModifiersState,
    last_key_ms: u64,
}

impl ShortcutManager {
    fn new() -> Self {
        Self {
            registry: ShortcutRegistry::new(),
            handlers: HashMap::default(),
            packed_scratch: Vec::new(),
            deadlines_scratch: Vec::new(),
            held: HeldModifiersState::new(),
            last_key_ms: 0,
        }
    }
}

#[inline]
fn cancel_chord_timer(slot: StoredValue<Option<Task>>) {
    if let Ok(Some(old)) = slot.try_write(Option::take) {
        old.cancel();
    }
}

/// Reactive context provided by [`ShortcutProvider`] to descendant scopes and hints.
#[derive(Clone)]
pub struct ShortcutContext {
    pub(super) manager: Rc<RefCell<ShortcutManager>>,
    pub(super) revision: Signal<u64>,
    held_modifiers: Signal<u8>,
    platform: PlatformKeyStyle,
}

/// Active shortcut scope token provided by [`ShortcutProvider`] and [`ShortcutScope`].
#[derive(Clone, Copy)]
pub struct ActiveShortcutScope(pub(super) ShortcutScopeId);

#[inline]
pub(super) fn bump_revision(revision: Signal<u64>) {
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

/// Returns a live reactive [`Memo`] of currently held keyboard modifiers ([`ModFlags`]),
/// updated on `KeyDown`/`KeyUp` and cleared cleanly on window/surface blur so `Kbd` hints and
/// hold-Option details never stick.
pub fn use_held_modifiers() -> Memo<ModFlags> {
    let bits = try_use_context::<ShortcutContext>().map(|ctx| ctx.held_modifiers);
    Memo::new(move || bits.map_or(ModFlags::EMPTY, |s| ModFlags::from_bits_truncate(s.get())))
}

/// Returns a reactive [`Memo<bool>`] indicating whether every modifier in `required` is currently
/// held (e.g. `use_is_modifier_held(ModFlags::PRIMARY)` or `use_is_modifier_held(ModFlags::ALT)`).
pub fn use_is_modifier_held(required: ModFlags) -> Memo<bool> {
    let held = use_held_modifiers();
    Memo::new(move || held.get().contains(required))
}

/// Returns a live reactive [`Memo`] listing every currently reachable active shortcut (respecting
/// active scopes and modal barriers) for help overlays, `Kbd` hint bars, and command palettes.
pub fn use_active_shortcuts() -> Memo<Vec<ActiveShortcutInfo>> {
    let ctx = try_use_context::<ShortcutContext>();
    Memo::new(move || {
        let Some(ref ctx) = ctx else {
            return Vec::new();
        };
        let _ = ctx.revision.get();
        ctx.manager.borrow().registry.active_shortcuts()
    })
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
    let held_modifiers = Signal::new(ModFlags::EMPTY.bits());
    let mut mgr = ShortcutManager::new();
    let root_scope = mgr.registry.push_scope(0, true, false);
    let ctx = ShortcutContext {
        manager: Rc::new(RefCell::new(mgr)),
        revision,
        held_modifiers,
        platform: platform.unwrap_or_else(detect_platform_key_style),
    };
    provide_context(ctx.clone());
    provide_context(ActiveShortcutScope(root_scope));

    let manager_for_table = Rc::clone(&ctx.manager);
    let mut prev_published: Option<(Vec<PackedShortcutRule>, Vec<u64>)> = None;
    let bindings_mod = table_effect(revision, move |tx, node, _: &u64| {
        let (active_rules, pending_deadlines) = {
            let mut mgr = manager_for_table.borrow_mut();
            let ShortcutManager {
                registry,
                packed_scratch,
                deadlines_scratch,
                last_key_ms,
                ..
            } = &mut *mgr;
            registry.collect_active_packed_with_deadlines(
                *last_key_ms,
                packed_scratch,
                deadlines_scratch,
            );
            (packed_scratch.clone(), deadlines_scratch.clone())
        };
        if prev_published
            .as_ref()
            .is_some_and(|(r, d)| *d == pending_deadlines && *r == active_rules)
        {
            return;
        }
        let bindings = ShortcutBindings::with_pending_deadlines(
            active_rules.clone(),
            pending_deadlines.clone(),
        );
        tx.edit::<Shortcuts>(node).bindings(Some(&bindings));
        prev_published = Some((active_rules, pending_deadlines));
    });

    let chord_expiry_task: StoredValue<Option<Task>> = StoredValue::new(None);
    on_cleanup(move || cancel_chord_timer(chord_expiry_task));
    let manager_for_key = Rc::clone(&ctx.manager);
    let manager_for_timer = Rc::clone(&ctx.manager);
    let manager_for_keyup = Rc::clone(&ctx.manager);
    let manager_for_blur = Rc::clone(&ctx.manager);
    let manager_for_win_blur = Rc::clone(&ctx.manager);
    let key_platform = ctx.platform;
    let rev_for_key = ctx.revision;
    let rev_for_blur = ctx.revision;
    let rev_for_win_blur = ctx.revision;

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
            let raw_target = cx.target();
            let provider_node = cx.current_target();
            let store = cx.store();
            // Resolve the real focused node for `within` guards and interactive-control checks:
            // when a host dispatches to `NodeId::ROOT` or the provider wrapper, fall back to the
            // active `FocusScope` node if present in `store`.
            let focus_node = if !raw_target.is_null()
                && raw_target != nativeview_store::NodeId::ROOT
                && raw_target != provider_node
            {
                raw_target
            } else {
                nativeview_primitives::current_focused_id()
                    .and_then(|fid| nativeview_engine::find_node_by_focus_label(store, &fid))
                    .unwrap_or(raw_target)
            };
            let in_interactive_control = ev.in_interactive_control()
                || (!focus_node.is_null()
                    && nativeview_engine::is_interactive_activation_target(store, focus_node));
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
                in_interactive_control,
            };
            let now_ms = ev.timestamp().0 / 1_000;
            // Clone callback Rc and drop manager borrow BEFORE invoking user handler
            // so handlers can safely open modals, register shortcuts, or mutate signals.
            let (resolution, chord_state_changed, next_deadline_ms, next_held) = {
                let mut mgr = manager_for_key.borrow_mut();
                mgr.last_key_ms = now_ms;
                let was_pending = mgr.registry.has_pending_chord();
                let held_changed = mgr.held.on_key_down(
                    ev.key(),
                    ev.meta(),
                    ev.ctrl(),
                    ev.shift(),
                    ev.alt(),
                    key_platform,
                );
                let next_held = held_changed.then(|| mgr.held.flags());
                let res = mgr
                    .registry
                    .resolve_ex(&input, key_platform, now_ms, |root| {
                        !focus_node.is_null()
                            && nativeview_engine::semantics::is_within_subtree(
                                store, focus_node, root,
                            )
                    });
                let cb = res
                    .matched_id()
                    .and_then(|id| mgr.handlers.get(&id).cloned());
                let is_pending = mgr.registry.has_pending_chord();
                let deadline = mgr.registry.next_chord_deadline_ms();
                (
                    (res, cb),
                    was_pending != is_pending || is_pending,
                    deadline,
                    next_held,
                )
            };
            if chord_state_changed {
                bump_revision(rev_for_key);
                cancel_chord_timer(chord_expiry_task);
                if let Some(first_deadline) = next_deadline_ms
                    && untrack(|| {
                        nativeview_interop::traits::use_trait::<
                            nativeview_interop::traits::HostToolkit,
                        >() != nativeview_interop::traits::HostToolkit::Headless
                    })
                {
                    let mgr_t = Rc::clone(&manager_for_timer);
                    let task = nativeview_reactive::spawn(async move {
                        let mut cur_now = now_ms;
                        let mut cur_dl = Some(first_deadline);
                        while let Some(dl) = cur_dl {
                            let wait_u64 = dl.saturating_sub(cur_now).saturating_add(1);
                            let wait_ms = u32::try_from(wait_u64).unwrap_or(u32::MAX);
                            crate::parts::sleep_ms(wait_ms).await;
                            let expire_at = dl.saturating_add(1);
                            let (pruned, next_dl) = {
                                let mut mgr = mgr_t.borrow_mut();
                                mgr.last_key_ms = mgr.last_key_ms.max(expire_at);
                                let p = mgr.registry.prune_expired_chords(expire_at);
                                (p, mgr.registry.next_chord_deadline_ms())
                            };
                            if pruned {
                                bump_revision(rev_for_key);
                            }
                            cur_now = expire_at;
                            cur_dl = next_dl;
                        }
                        let _ = chord_expiry_task.try_write(Option::take);
                    });
                    let _ = chord_expiry_task.try_write(|slot| *slot = task);
                }
            }
            if let Some(flags) = next_held {
                let _ = held_modifiers.try_set(flags.bits());
            }
            match resolution {
                (
                    res @ (ShortcutResolution::PendingChord { .. }
                    | ShortcutResolution::CancelledChord),
                    _,
                ) => {
                    cx.stop_propagation();
                    if res.prevent_default() {
                        cx.prevent_default();
                    }
                }
                (res @ ShortcutResolution::Matched { .. }, Some(cb)) => {
                    cx.stop_propagation();
                    if res.prevent_default() {
                        cx.prevent_default();
                    }
                    if let Ok(mut f) = cb.try_borrow_mut() {
                        (f)();
                    }
                }
                _ => {}
            }
        })
        .on_key(InteractionEvent::KeyUp, move |cx| {
            let ev = cx.event();
            let next_held = {
                let mut mgr = manager_for_keyup.borrow_mut();
                mgr.held
                    .on_key_up(
                        ev.key(),
                        ev.meta(),
                        ev.ctrl(),
                        ev.shift(),
                        ev.alt(),
                        key_platform,
                    )
                    .then(|| mgr.held.flags())
            };
            if let Some(flags) = next_held {
                let _ = held_modifiers.try_set(flags.bits());
            }
        })
        .on_event::<nativeview_tables::tables::Interaction>(InteractionEvent::Blur, move |cx| {
            // Only clear on surface/provider blur (never on internal Tab movement between siblings).
            let target = cx.target();
            if target != cx.current_target() && target != nativeview_store::NodeId::ROOT {
                return;
            }
            let (cleared_held, had_chord) = {
                let mut mgr = manager_for_blur.borrow_mut();
                let had = mgr.registry.has_pending_chord();
                mgr.registry.reset_chord();
                (mgr.held.on_blur(), had)
            };
            if had_chord {
                cancel_chord_timer(chord_expiry_task);
                bump_revision(rev_for_blur);
            }
            if cleared_held {
                let _ = held_modifiers.try_set(ModFlags::EMPTY.bits());
            }
        })
        .on_custom("window_blur", move |_| {
            let (cleared_held, had_chord) = {
                let mut mgr = manager_for_win_blur.borrow_mut();
                let had = mgr.registry.has_pending_chord();
                mgr.registry.reset_chord();
                (mgr.held.on_blur(), had)
            };
            if had_chord {
                cancel_chord_timer(chord_expiry_task);
                bump_revision(rev_for_win_blur);
            }
            if cleared_held {
                let _ = held_modifiers.try_set(ModFlags::EMPTY.bits());
            }
        })
        .child(children)
}
