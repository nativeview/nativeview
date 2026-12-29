//! Shared interactive pseudo-state rule builders (`:hover`, `:active`, `:focus-visible`,
//! `:disabled`, typed [`CursorKind`]), reusable `Interaction` table modifiers, and cross-platform
//! monotonic millisecond clock.

use nativeview_abi::ColorRgba;
use nativeview_codec::ByteReader;
use nativeview_store::{NodeId, Transaction, ValidatedEvent};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{CursorKind, FocusRequestToken, Interaction, PointerCaptureMode};
use nativeview_view::{IntoOptProp, IntoProp, Modifier, MountCx, OptProp, Prop, table_effect};

pub use nativeview_primitives::use_instance_id;

use crate::components::roles::error_indicator;
use crate::theme::{Theme, composite};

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
/// `tab_index`, `autofocus`, `focus_request`, `keep_focus_on_press`, `captures_text_keys`, `roving_focus_group`,
/// `capture_mode`) statically or reactively with zero per-component boilerplate.
#[derive(Default)]
pub struct InteractionProps {
    disabled: Option<Prop<bool>>,
    inert: Option<Prop<bool>>,
    focusable: Option<Prop<bool>>,
    tab_index: Option<OptProp<i16>>,
    autofocus: Option<Prop<bool>>,
    focus_times: Option<Prop<u32>>,
    keep_focus_on_press: Option<Prop<bool>>,
    captures_text_keys: Option<Prop<bool>>,
    roving_focus_group: Option<Prop<bool>>,
    capture_mode: Option<Prop<PointerCaptureMode>>,
}

impl InteractionProps {
    /// Creates an empty [`InteractionProps`] modifier builder.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `Interaction::disabled`.
    #[inline]
    pub fn disabled<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(v.into_prop());
        self
    }

    /// Sets `Interaction::inert`.
    #[inline]
    pub fn inert<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.inert = Some(v.into_prop());
        self
    }

    /// Sets `Interaction::focusable`.
    #[inline]
    pub fn focusable<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.focusable = Some(v.into_prop());
        self
    }

    /// Sets `Interaction::tab_index`.
    #[inline]
    pub fn tab_index<M>(mut self, v: impl IntoOptProp<i16, M>) -> Self {
        self.tab_index = Some(v.into_opt_prop());
        self
    }

    /// Sets `Interaction::autofocus`.
    #[inline]
    pub fn autofocus<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.autofocus = Some(v.into_prop());
        self
    }

    /// Takes the focus each time `times` counts up. At 0 nothing happens.
    #[inline]
    pub fn focus_times<M>(mut self, times: impl IntoProp<u32, M>) -> Self {
        self.focus_times = Some(times.into_prop());
        self
    }

    /// Sets `Interaction::keep_focus_on_press`.
    #[inline]
    pub fn keep_focus_on_press<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.keep_focus_on_press = Some(v.into_prop());
        self
    }

    /// Sets `Interaction::captures_text_keys`.
    #[inline]
    pub fn captures_text_keys<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.captures_text_keys = Some(v.into_prop());
        self
    }

    /// Sets `Interaction::roving_focus_group`.
    #[inline]
    pub fn roving_focus_group<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.roving_focus_group = Some(v.into_prop());
        self
    }

    /// Sets `Interaction::capture_mode`.
    #[inline]
    pub fn capture_mode<M>(mut self, v: impl IntoProp<PointerCaptureMode, M>) -> Self {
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
        if let Some(p) = self.inert {
            table_effect(p, |tx, n, &v| {
                tx.edit::<Interaction>(n).inert(v);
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
        if let Some(p) = self.focus_times {
            table_effect(p, |tx, n, &times: &u32| {
                if times > 0 {
                    let tokens = [
                        FocusRequestToken::A,
                        FocusRequestToken::B,
                        FocusRequestToken::C,
                    ];
                    tx.edit::<Interaction>(n)
                        .focus_request(tokens[times as usize % 3]);
                }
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
pub fn custom_event_f64(ev: &ValidatedEvent<'_>) -> Option<f64> {
    let mut r = ByteReader::new(ev.custom_data());
    let value = r.read_f64_raw().ok()?;
    r.finish().ok()?;
    value.is_finite().then_some(value)
}
