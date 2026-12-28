//! Reactive [`GlideGroupContext`], [`use_glide_group`], and zero-wrapper [`glide_target_mod`]
//! target registration for [`crate::widgets::glide`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_abi::hash::HashMap;
use nativeview_reactive::{
    CopyProp, LocalSignal, StoredValue, Task, create_effect, on_cleanup, provide_context, spawn,
    try_use_context, untrack,
};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{Interaction, Responsive};
use nativeview_view::{
    AnyModifier, ControlledSignal, ModifierList, Prop, TypedEventModifier, table_effect, table_fn,
    use_style_env,
};

use super::state::{GlideSource, glide_anchor_name, is_glide_hover_pointer};

/// Shared reactive context provided by [`super::Scope`] to descendant [`super::Target`]s,
/// [`glide_target_mod`] attachments, and [`super::Indicator`]s.
#[derive(Clone)]
pub struct GlideGroupContext {
    active: ControlledSignal<Option<String>>,
    hovered: LocalSignal<Option<String>>,
    focused: LocalSignal<Option<String>>,
    leave_task: StoredValue<Option<Task>>,
    mounted_counts: Rc<RefCell<HashMap<String, u32>>>,
    pub(super) mount_rev: LocalSignal<u64>,
    direction: CopyProp<Option<LayoutDirection>>,
    warm_window_ms: u32,
    leave_grace_ms: u32,
}

impl GlideGroupContext {
    /// Creates and provides a new [`GlideGroupContext`] in the current reactive scope.
    pub fn provide(
        active: ControlledSignal<Option<String>>,
        direction: CopyProp<Option<LayoutDirection>>,
        warm_window_ms: u32,
        leave_grace_ms: u32,
    ) -> Self {
        let ctx = Self {
            active,
            hovered: LocalSignal::new(None),
            focused: LocalSignal::new(None),
            leave_task: StoredValue::new(None),
            mounted_counts: Rc::new(RefCell::new(HashMap::default())),
            mount_rev: LocalSignal::new(0),
            direction,
            warm_window_ms,
            leave_grace_ms,
        };
        let leave_task = ctx.leave_task;
        on_cleanup(move || cancel_task(leave_task));
        provide_context(ctx.clone());
        ctx
    }

    /// Reads the enclosing [`GlideGroupContext`], if any.
    #[inline]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }

    /// Returns the group's warm-handoff window in milliseconds.
    #[inline]
    pub const fn warm_window_ms(&self) -> u32 {
        self.warm_window_ms
    }

    /// Returns the group's target-leave grace in milliseconds.
    #[inline]
    pub const fn leave_grace_ms(&self) -> u32 {
        self.leave_grace_ms
    }

    /// Returns `true` when this glide scope is laid out RTL (honoring any local [`super::Scope`]
    /// `direction` override before falling back to ambient `StyleEnv::is_rtl`).
    #[inline]
    pub fn is_rtl(&self) -> bool {
        match self.direction.get() {
            Some(LayoutDirection::Rtl) => true,
            Some(LayoutDirection::Ltr) => false,
            None => use_style_env().is_rtl,
        }
    }

    /// Reactive active / selected key.
    #[inline]
    pub fn active(&self) -> Option<String> {
        self.active.get()
    }

    /// Updates the group's active / selected key.
    #[inline]
    pub fn set_active(&self, next: Option<String>) {
        if untrack(|| self.active.get()) != next {
            self.active.set(next);
        }
    }

    /// Reactive currently hovered target key.
    #[inline]
    pub fn hovered(&self) -> Option<String> {
        self.hovered.get()
    }

    /// Reactive currently keyboard-focused target key.
    #[inline]
    pub fn focused(&self) -> Option<String> {
        self.focused.get()
    }

    /// Returns `true` when at least one live visible target node is currently mounted for `key`.
    #[inline]
    pub fn is_target_mounted(&self, key: &str) -> bool {
        self.mounted_counts
            .borrow()
            .get(key)
            .is_some_and(|&c| c > 0)
    }

    /// Resolves `source` reactively while subscribing ONLY to the channels `source` reads
    /// (so hovering never dirties a pure [`GlideSource::Active`] indicator).
    pub fn resolve_source(&self, source: GlideSource) -> Option<String> {
        match source {
            GlideSource::Active => self.active.get().filter(|s| !s.is_empty()),
            GlideSource::Hover => self.hovered.get().filter(|s| !s.is_empty()),
            GlideSource::Focus => self.focused.get().filter(|s| !s.is_empty()),
            GlideSource::HoverOrActive => self
                .hovered
                .get()
                .filter(|s| !s.is_empty())
                .or_else(|| self.active.get().filter(|s| !s.is_empty())),
            GlideSource::HoverExcludingActive => {
                let hovered = self.hovered.get().filter(|s| !s.is_empty())?;
                let active = self.active.get().filter(|s| !s.is_empty());
                if active.as_deref() == Some(hovered.as_str()) {
                    None
                } else {
                    Some(hovered)
                }
            }
            GlideSource::HoverOrFocus => self
                .hovered
                .get()
                .filter(|s| !s.is_empty())
                .or_else(|| self.focused.get().filter(|s| !s.is_empty())),
        }
    }

    /// Registers a live visible target for `key`, bumping `mount_rev` on `0 -> 1` so an
    /// indicator previously hidden by unmount wakes up and snaps back onto a remounted target.
    pub fn register_target(&self, key: &str) {
        if key.is_empty() {
            return;
        }
        let became_mounted = {
            let mut counts = self.mounted_counts.borrow_mut();
            if let Some(c) = counts.get_mut(key) {
                *c = c.saturating_add(1);
                false
            } else {
                counts.insert(key.to_owned(), 1);
                true
            }
        };
        if became_mounted {
            let _ = self.mount_rev.try_write(|rev| *rev = rev.wrapping_add(1));
        }
    }

    /// Unregisters a target for `key` on unmount or collapse (`Display::None`), clearing
    /// hover/focus if no live visible target remains and bumping `mount_rev`.
    pub fn unregister_target(&self, key: &str) {
        let removed_last = {
            let mut counts = self.mounted_counts.borrow_mut();
            if let Some(c) = counts.get_mut(key) {
                *c = c.saturating_sub(1);
                if *c == 0 {
                    counts.remove(key);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if removed_last {
            self.clear_hover_and_focus_if_matching(key);
            let _ = self.mount_rev.try_write(|rev| *rev = rev.wrapping_add(1));
        }
    }

    /// Clears `hovered` and `focused` if they currently match `key`.
    pub fn clear_hover_and_focus_if_matching(&self, key: &str) {
        if untrack(|| self.hovered.get()).as_deref() == Some(key) {
            cancel_task(self.leave_task);
            let _ = self.hovered.try_set(None);
        }
        if untrack(|| self.focused.get()).as_deref() == Some(key) {
            let _ = self.focused.try_set(None);
        }
    }

    /// Records pointer entry onto `key`. Touch contacts clear any pre-existing mouse hover state
    /// without activating hover glide so taps on hybrid devices never leave sticky highlights.
    pub fn enter_hover(&self, key: &str, pointer_type: u8) {
        if !is_glide_hover_pointer(pointer_type) {
            cancel_task(self.leave_task);
            if untrack(|| self.hovered.get()).is_some() {
                let _ = self.hovered.try_set(None);
            }
            return;
        }
        if key.is_empty() {
            return;
        }
        cancel_task(self.leave_task);
        if untrack(|| self.hovered.get()).as_deref() != Some(key) {
            let _ = self.hovered.try_set(Some(key.to_owned()));
        }
    }

    /// Records pointer exit from `key` (ignoring touch contacts), using `leave_grace_ms` to bridge
    /// gaps between adjacent items without flickering the hover highlight off.
    pub fn leave_hover(&self, key: &str, pointer_type: u8) {
        if !is_glide_hover_pointer(pointer_type) {
            return;
        }
        if untrack(|| self.hovered.get()).as_deref() != Some(key) {
            return;
        }
        cancel_task(self.leave_task);
        if self.leave_grace_ms == 0 {
            let _ = self.hovered.try_set(None);
            return;
        }
        let hovered = self.hovered;
        let leave_task = self.leave_task;
        let expected = key.to_owned();
        let delay = self.leave_grace_ms;
        let task = spawn(async move {
            nativeview_timer::sleep_ms(delay).await;
            let _ = leave_task.try_write(|slot| slot.take());
            if untrack(|| hovered.get()).as_deref() == Some(expected.as_str()) {
                let _ = hovered.try_set(None);
            }
        });
        let _ = self.leave_task.try_write(|slot| *slot = task);
    }

    /// Immediately clears hover when the pointer exits the enclosing [`super::Scope`] (0 ms lag).
    pub fn leave_scope(&self, pointer_type: u8) {
        let _ = pointer_type;
        cancel_task(self.leave_task);
        if untrack(|| self.hovered.get()).is_some() {
            let _ = self.hovered.try_set(None);
        }
    }

    /// Records keyboard focus entering `key`.
    pub fn enter_focus(&self, key: &str) {
        if key.is_empty() {
            return;
        }
        if untrack(|| self.focused.get()).as_deref() != Some(key) {
            let _ = self.focused.try_set(Some(key.to_owned()));
        }
    }

    /// Records keyboard focus leaving `key`.
    pub fn leave_focus(&self, key: &str) {
        if untrack(|| self.focused.get()).as_deref() == Some(key) {
            let _ = self.focused.try_set(None);
        }
    }
}

fn cancel_task(slot: StoredValue<Option<Task>>) {
    if let Some(task) = slot.try_write(Option::take).ok().flatten() {
        task.cancel();
    }
}

/// Reads the nearest enclosing [`GlideGroupContext`], if mounted inside a [`super::Scope`].
#[inline]
pub fn use_glide_group() -> Option<GlideGroupContext> {
    GlideGroupContext::try_use()
}

/// Zero-wrapper modifier turning ANY existing node or interactive component (`Pressable`,
/// `TabTrigger`, `SidebarItem`, `Button`, custom card) into a gliding anchor target inside the
/// nearest enclosing [`super::Scope`].
///
/// Sets `Responsive::anchor_name(glide_anchor_name(key))`, tracks mount/unmount lifecycle, clears
/// hover/focus if `disabled` flips to `true`, and feeds pointer hover (filtering touch) and focus
/// events into [`GlideGroupContext`]. Attached targets should paint above indicators (e.g.
/// `position: relative; z-index: 1`).
pub fn glide_target_mod(key: impl Into<String>, disabled: Prop<bool>) -> ModifierList {
    glide_target_mod_visible(key, disabled, CopyProp::from_static(true))
}

/// Like [`glide_target_mod`], additionally tracking a reactive `visible` signal (used by
/// collapsible subtrees that hide children with `Display::None` instead of unmounting them) so
/// hiding a hovered/exiting target updates `GlideGroupContext`'s live mount count cleanly.
pub fn glide_target_mod_visible(
    key: impl Into<String>,
    disabled: Prop<bool>,
    visible: CopyProp<bool>,
) -> ModifierList {
    let key = key.into();
    let anchor = glide_anchor_name(&key);
    let dis = disabled.into_copy();
    let mut mods = ModifierList::new();

    mods.push(AnyModifier::new(table_effect(
        Prop::Static(anchor),
        |tx, node, anchor_name: &String| {
            tx.edit::<Responsive>(node)
                .anchor_name(anchor_name.as_str());
        },
    )));

    // Resolve `GlideGroupContext` lazily at mount time inside `table_fn` (NOT eagerly at builder
    // time!) so raw `Node::new().with(glide_target_mod(...))` children passed to
    // `Scope::builder().children(...)` bind to the enclosing `Scope` reliably.
    let resolved_group: Rc<RefCell<Option<GlideGroupContext>>> = Rc::new(RefCell::new(None));

    let group_mount = Rc::clone(&resolved_group);
    let k_reg = key.clone();
    mods.push(table_fn(move |_tx, _node| {
        let Some(g_reg) = GlideGroupContext::try_use() else {
            return;
        };
        *group_mount.borrow_mut() = Some(g_reg.clone());

        let counted = Rc::new(Cell::new(false));
        if visible.is_reactive() {
            let g_vis = g_reg.clone();
            let k_vis = k_reg.clone();
            let c_vis = Rc::clone(&counted);
            create_effect(move || {
                let is_vis = visible.get();
                let was = c_vis.get();
                if is_vis != was {
                    c_vis.set(is_vis);
                    if is_vis {
                        g_vis.register_target(&k_vis);
                    } else {
                        g_vis.unregister_target(&k_vis);
                    }
                }
            });
        } else if untrack(|| visible.get()) {
            counted.set(true);
            g_reg.register_target(&k_reg);
        }
        if dis.is_reactive() {
            let g_dis = g_reg.clone();
            let k_dis = k_reg.clone();
            create_effect(move || {
                if dis.get() {
                    g_dis.clear_hover_and_focus_if_matching(&k_dis);
                }
            });
        }
        let g_drop = g_reg;
        let k_drop = k_reg;
        let c_drop = counted;
        on_cleanup(move || {
            if c_drop.replace(false) {
                g_drop.unregister_target(&k_drop);
            }
            *group_mount.borrow_mut() = None;
        });
    }));

    let g_enter = Rc::clone(&resolved_group);
    let k_enter = key.clone();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerEnter,
        listener: Rc::new(move |cx| {
            if !untrack(|| dis.get())
                && let Some(ref g) = *g_enter.borrow()
            {
                g.enter_hover(&k_enter, cx.event().pointer_type());
            }
        }),
    });

    let g_leave = Rc::clone(&resolved_group);
    let k_leave = key.clone();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerLeave,
        listener: Rc::new(move |cx| {
            if let Some(ref g) = *g_leave.borrow() {
                g.leave_hover(&k_leave, cx.event().pointer_type());
            }
        }),
    });

    let g_focus = Rc::clone(&resolved_group);
    let k_focus = key.clone();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::Focus,
        listener: Rc::new(move |_| {
            if !untrack(|| dis.get())
                && let Some(ref g) = *g_focus.borrow()
            {
                g.enter_focus(&k_focus);
            }
        }),
    });

    let g_blur = resolved_group;
    let k_blur = key;
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::Blur,
        listener: Rc::new(move |_| {
            if let Some(ref g) = *g_blur.borrow() {
                g.leave_focus(&k_blur);
            }
        }),
    });

    mods
}
