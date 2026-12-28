//! Reactive [`TooltipTriggerContext`] and [`TooltipTrigger`] shared between `Tooltip` and every
//! interactive trigger control (`Button`, `IconButton`, `Checkbox`, `Switch`, `Input`, `RadioGroup`,
//! `Slider`, `Select`).

use nativeview_reactive::{Callback, LocalSignal, Signal, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::PointerEvents;

/// Reactive context provided by `Tooltip` to its wrapped interactive trigger control.
///
/// Enabled controls (`Button`, `IconButton`, `Checkbox`, `Switch`, `Input`, `RadioGroup`,
/// `Slider`, `Select`) consume this context to attach `aria-describedby` directly onto the real
/// focusable element (merging with any existing error/helper IDs) and notify focus/blur without
/// creating nested double tab stops.
///
/// With [`TooltipTrigger::Wrapper`] the outer `Tooltip` wrapper is the focusable trigger
/// (`tab_index: 0`, `aria-describedby`) and wrapped disabled controls apply `PointerEvents::None`
/// so hover events reach the wrapper; standalone disabled controls preserve `PointerEvents::Auto`
/// and `CursorKind::NotAllowed`.
#[derive(Clone, Copy)]
pub struct TooltipTriggerContext {
    /// Reactive ID of the active tooltip bubble for `aria-describedby`.
    pub described_by: LocalSignal<Option<String>>,
    /// `true` when the outer wrapper acts as the focusable trigger instead of the child control.
    pub wrapper_trigger: Signal<bool>,
    /// Callback invoked by an enabled child control when it gains focus.
    pub on_focus: Callback<()>,
    /// Target-aware variant invoked by an enabled child control passing its focusable ID (`id` /
    /// `test_id`) so surface+target-bound focus-return suppression matches the real control.
    pub on_focus_target: Callback<Option<String>>,
    /// Callback invoked by a child control when it loses focus.
    pub on_blur: Callback<()>,
}

impl TooltipTriggerContext {
    /// Notifies an enclosing `Tooltip` (if any) that its enabled trigger gained focus.
    #[inline]
    pub fn notify_focus(ctx: Option<Self>, disabled: bool) {
        if !disabled && let Some(tip) = ctx {
            let _ = tip.on_focus.try_call(());
        }
    }

    /// Target-aware variant passing the focused child control's ID (`id` or `test_id`).
    #[inline]
    pub fn notify_focus_target(ctx: Option<Self>, disabled: bool, target_id: Option<String>) {
        if !disabled && let Some(tip) = ctx {
            let _ = tip.on_focus_target.try_call(target_id);
        }
    }

    /// Resolves the canonical focus target ID (`id`, falling back to `test_id`) for target-aware
    /// tooltip focus-return suppression.
    #[inline]
    pub fn resolve_target_id(
        id: &nativeview_view::OptTextProp,
        test_id: &nativeview_view::OptTextProp,
    ) -> Option<String> {
        nativeview_reactive::untrack(|| id.get())
            .filter(|s| !s.is_empty())
            .or_else(|| nativeview_reactive::untrack(|| test_id.get()).filter(|s| !s.is_empty()))
            .map(std::borrow::Cow::into_owned)
    }

    /// Notifies an enclosing `Tooltip` (if any) that its trigger lost focus.
    #[inline]
    pub fn notify_blur(ctx: Option<Self>) {
        if let Some(tip) = ctx {
            let _ = tip.on_blur.try_call(());
        }
    }
}

/// Reads an enclosing [`TooltipTriggerContext`] if rendered inside a `Tooltip`.
#[inline]
pub fn use_tooltip_trigger() -> Option<TooltipTriggerContext> {
    try_use_context::<TooltipTriggerContext>()
}

/// Merges a control's own `aria-describedby` (e.g. `Input` error/helper IDs) with an enclosing
/// [`TooltipTriggerContext`]'s active bubble ID without dropping existing references.
pub fn merge_aria_describedby(
    existing: Option<String>,
    tip_ctx: Option<TooltipTriggerContext>,
) -> Option<String> {
    let tip_id = tip_ctx.and_then(|ctx| {
        if ctx.wrapper_trigger.get() {
            None
        } else {
            ctx.described_by.get()
        }
    });
    nativeview_view::merge_aria_ids(existing.as_deref(), tip_id.as_deref())
}

/// Applies `PointerEvents::None` ONLY when `disabled` is `true` inside a
/// `<Tooltip trigger: TooltipTrigger::Wrapper>`, preserving `PointerEvents::Auto` +
/// `CursorKind::NotAllowed` on standalone disabled controls.
#[inline]
pub fn apply_tooltip_disabled_pointer_events(
    style: TypedStyle,
    disabled: bool,
    tip_ctx: Option<TooltipTriggerContext>,
) -> TypedStyle {
    if disabled && tip_ctx.is_some_and(|ctx| ctx.wrapper_trigger.get()) {
        style.pointer_events(PointerEvents::None)
    } else {
        style
    }
}

/// Which element of a `Tooltip` is its keyboard-focusable trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TooltipTrigger {
    /// The wrapped enabled control (`Button`, `Input`, `Slider`, …) is the trigger: it carries
    /// `aria-describedby` and reports focus through [`TooltipTriggerContext`], so the wrapper
    /// adds no second tab stop.
    #[default]
    Control,
    /// The wrapper is the trigger (`tab_index: 0`, `aria-describedby`): required for static,
    /// non-focusable content and for disabled controls, which cannot take focus themselves.
    Wrapper,
}
