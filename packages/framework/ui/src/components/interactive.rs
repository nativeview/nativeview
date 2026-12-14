//! Shared interactive pseudo-state rule builders (`:hover`, `:active`, `:focus-visible`,
//! `:disabled`, typed [`CursorKind`]), reusable `Interaction` table modifiers, and cross-platform
//! monotonic millisecond clock.

use nativeview_abi::ColorRgba;
use nativeview_codec::ByteReader;
use nativeview_reactive::current_scope_id;
use nativeview_store::{NodeId, Transaction, ValidatedEvent};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{CursorKind, Interaction, PointerCaptureMode};
use nativeview_view::{table_effect, IntoOptProp, IntoProp, Modifier, MountCx, OptProp, Prop};

use crate::components::roles::error_indicator;
use crate::theme::{composite, Theme};

/// Computes an opaque composited hover fill for opaque backgrounds or the translucent hover layer
/// for transparent backgrounds (so both Web `getComputedStyle` and Skia pixels visibly respond).
#[inline]
pub const fn hover_bg(theme: &Theme, base_bg: ColorRgba) -> ColorRgba {
    if base_bg.a == 0 {
        theme.state.hover
    } else {
        composite(theme.state.hover, base_bg)
    }
}

/// Computes an opaque composited active/pressed fill or translucent active layer.
#[inline]
pub const fn active_bg(theme: &Theme, base_bg: ColorRgba) -> ColorRgba {
    if base_bg.a == 0 {
        theme.state.active
    } else {
        composite(theme.state.active, base_bg)
    }
}

/// Attaches declarative `:hover`, `:active`, `:focus-visible`, `:disabled`, and `CursorKind` rules
/// to any pressable control (`Button`, `IconButton`, `Checkbox`, `Switch`, `TabTrigger`, triggers,
/// menu/list items, calendar cells, disclosure summary, dismiss buttons).
#[inline]
pub fn with_pressable_states(
    style: TypedStyle,
    theme: &Theme,
    base_bg: ColorRgba,
    disabled: bool,
) -> TypedStyle {
    let hover = hover_bg(theme, base_bg);
    let active = active_bg(theme, base_bg);
    let focus_border = theme.border.focus;
    style
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else {
            CursorKind::Pointer
        })
        .on_hover_with(|p| p.bg(hover))
        .on_active_with(|p| p.bg(active))
        .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
        .on_disabled_with(|p| p.opacity(0.5).cursor(CursorKind::NotAllowed))
}

/// Attaches subtle declarative `:hover`, `:active`, `:focus-visible`, and `CursorKind::Pointer`
/// rules to navigation links, sidebar items, ToC entries, and inline links.
#[inline]
pub fn with_subtle_nav_states(style: TypedStyle, theme: &Theme, active: bool) -> TypedStyle {
    let base_bg = if active {
        theme.status.accent.subtle
    } else {
        ColorRgba::TRANSPARENT
    };
    let hover = hover_bg(theme, base_bg);
    let pressed = active_bg(theme, base_bg);
    let focus_border = theme.border.focus;
    style
        .cursor(CursorKind::Pointer)
        .on_hover_with(|p| p.bg(hover))
        .on_active_with(|p| p.bg(pressed))
        .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
}

/// Attaches declarative `:hover`, `:focus`, `:focus-visible`, `:disabled`, and `CursorKind::Text`
/// rules to text-input controls (`Input`, `Combobox` input).
#[inline]
pub fn with_input_states(
    style: TypedStyle,
    theme: &Theme,
    base_bg: ColorRgba,
    has_error: bool,
    disabled: bool,
) -> TypedStyle {
    let focus_border = if has_error {
        error_indicator(theme)
    } else {
        theme.border.focus
    };
    let hover = hover_bg(theme, base_bg);
    style
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else {
            CursorKind::Text
        })
        .on_hover_with(|p| p.bg(hover).border_color(focus_border))
        .on_focus_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
        .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
        .on_disabled_with(|p| p.opacity(0.55).cursor(CursorKind::NotAllowed))
}

/// Reusable typed modifier writing `Interaction` word-table fields (`disabled`, `focusable`,
/// `tab_index`, `autofocus`, `keep_focus_on_press`, `captures_text_keys`, `roving_focus_group`,
/// `capture_mode`) statically or reactively with zero per-component boilerplate.
#[derive(Default)]
pub(crate) struct InteractionProps {
    disabled: Option<Prop<bool>>,
    focusable: Option<Prop<bool>>,
    tab_index: Option<OptProp<i16>>,
    autofocus: Option<Prop<bool>>,
    keep_focus_on_press: Option<Prop<bool>>,
    captures_text_keys: Option<Prop<bool>>,
    roving_focus_group: Option<Prop<bool>>,
    capture_mode: Option<Prop<PointerCaptureMode>>,
}

impl InteractionProps {
    #[inline]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn disabled<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(v.into_prop());
        self
    }

    #[inline]
    pub(crate) fn focusable<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.focusable = Some(v.into_prop());
        self
    }

    #[inline]
    pub(crate) fn tab_index<M>(mut self, v: impl IntoOptProp<i16, M>) -> Self {
        self.tab_index = Some(v.into_opt_prop());
        self
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn autofocus<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.autofocus = Some(v.into_prop());
        self
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn keep_focus_on_press<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.keep_focus_on_press = Some(v.into_prop());
        self
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn captures_text_keys<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.captures_text_keys = Some(v.into_prop());
        self
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn roving_focus_group<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.roving_focus_group = Some(v.into_prop());
        self
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn capture_mode<M>(mut self, v: impl IntoProp<PointerCaptureMode, M>) -> Self {
        self.capture_mode = Some(v.into_prop());
        self
    }
}

fn apply_opt_prop<T: Copy + 'static>(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<OptProp<T>>,
    mut f: impl FnMut(&mut Transaction<'_>, NodeId, Option<T>) + 'static,
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        OptProp::Static(v) => f(&mut cx.tx, node, v),
        reactive => {
            let derived = Prop::Derived(Box::new(move || reactive.get()));
            table_effect(derived, move |tx, n, v| f(tx, n, *v)).apply(cx, node);
        }
    }
}

impl Modifier for InteractionProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if let Some(p) = self.disabled {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).disabled(v);
            })
            .apply(cx, node);
        }
        if let Some(p) = self.focusable {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).focusable(v);
            })
            .apply(cx, node);
        }
        apply_opt_prop(cx, node, self.tab_index, |tx, n, v| {
            tx.edit::<Interaction>(n).tab_index(v);
        });
        if let Some(p) = self.autofocus {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).autofocus(v);
            })
            .apply(cx, node);
        }
        if let Some(p) = self.keep_focus_on_press {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).keep_focus_on_press(v);
            })
            .apply(cx, node);
        }
        if let Some(p) = self.captures_text_keys {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).captures_text_keys(v);
            })
            .apply(cx, node);
        }
        if let Some(p) = self.roving_focus_group {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).roving_focus_group(v);
            })
            .apply(cx, node);
        }
        if let Some(p) = self.capture_mode {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).capture_mode(v);
            })
            .apply(cx, node);
        }
    }
}

/// Decodes an 8-byte little-endian finite `f64` from a custom event payload (e.g. `setnumericvalue`).
#[inline]
pub(crate) fn custom_event_f64(ev: &ValidatedEvent<'_>) -> Option<f64> {
    let mut r = ByteReader::new(ev.custom_data());
    let value = r.read_f64_raw().ok()?;
    r.finish().ok()?;
    value.is_finite().then_some(value)
}

/// Returns `explicit` when provided and non-empty, or a deterministic per-component-instance ID
/// scoped by the active reactive `ScopeId` (`"{prefix}-s{id}"`) so multiple unnamed instances
/// never collide on DOM `id`, `anchor-name`, or ARIA IDREFs across SSR and client hydration.
#[inline]
pub(crate) fn use_instance_id(prefix: &str, explicit: Option<&str>) -> String {
    let scope_idx = current_scope_id().index();
    match explicit {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => format!("{prefix}-s{scope_idx}"),
    }
}

thread_local! {
    static MONOTONIC_CLOCK_HOOK: core::cell::Cell<Option<fn() -> u64>> =
        const { core::cell::Cell::new(None) };
}

/// Installs a monotonic millisecond clock hook (e.g. `nv_host_clock_ms(0)`) used by interactive
/// timers in `nativeview-ui` on non-browser `wasm32` guests.
#[inline]
pub fn set_monotonic_clock_hook(hook: fn() -> u64) {
    MONOTONIC_CLOCK_HOOK.with(|slot| slot.set(Some(hook)));
}

/// Clears any monotonic clock hook previously installed via [`set_monotonic_clock_hook`].
#[inline]
pub fn clear_monotonic_clock_hook() {
    MONOTONIC_CLOCK_HOOK.with(|slot| slot.set(None));
}

/// Monotonic timestamp in milliseconds, safe on native targets, browser `wasm32`, and
/// non-browser WASM guests.
pub(crate) fn monotonic_now_ms() -> f64 {
    if let Some(hook) = MONOTONIC_CLOCK_HOOK.with(core::cell::Cell::get) {
        return hook() as f64;
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    {
        if nativeview_style::PlatformKind::runtime().is_web() {
            return web_sys::window()
                .and_then(|w| w.performance())
                .map_or(0.0, |p| p.now());
        }
        #[cfg(feature = "overlays")]
        {
            nativeview_timer::guest_clock_ms() as f64
        }
        #[cfg(not(feature = "overlays"))]
        {
            0.0
        }
    }
    #[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
    {
        #[cfg(feature = "overlays")]
        {
            nativeview_timer::guest_clock_ms() as f64
        }
        #[cfg(not(feature = "overlays"))]
        {
            0.0
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static EPOCH: OnceLock<Instant> = OnceLock::new();
        EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

#[cfg(test)]
mod clock_hook_tests {
    use super::*;

    struct HookReset;
    impl Drop for HookReset {
        fn drop(&mut self) {
            clear_monotonic_clock_hook();
        }
    }

    #[test]
    fn monotonic_clock_hook_overrides_and_restores() {
        let _reset = HookReset;
        fn fixed_clock() -> u64 {
            42_500
        }
        set_monotonic_clock_hook(fixed_clock);
        assert_eq!(monotonic_now_ms(), 42_500.0);
        clear_monotonic_clock_hook();
        // After clearing, native clock returns elapsed ms (finite, non-negative).
        let now = monotonic_now_ms();
        assert!(now.is_finite() && now >= 0.0);
    }
}
