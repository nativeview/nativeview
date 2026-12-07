//! Zero-remount frameless desktop titlebar container ([`WindowTitlebar`]), reactive inset hook
//! ([`use_titlebar_insets`]), and lexical provider ([`TitlebarInsetsProvider`]).
//!
//! Automatically reserves OS-safe padding for macOS traffic lights (`leading_controls_width`) and
//! Windows 11 / Linux caption buttons (`trailing_controls_width`), emits double-click maximize
//! toggles on caption areas, and optionally renders accessible frameless window controls
//! (`Minimize`, `Maximize`/`Restore`, `Close`) backed by [`compact_toolbar_button`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, TitlebarInsets};
use nativeview_reactive::{untrack, Callback, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Interaction, UserSelect};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp,
    TraitValueScope, View,
};

use crate::components::control_chrome::compact_toolbar_button;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Maximum interval (in µs) between two primary caption presses treated as a double-click maximize
/// toggle (`400 ms`).
const CAPTION_DOUBLE_CLICK_US: u64 = 400_000;

/// Subscribes reactively to the active [`TitlebarInsets`] from the nearest
/// [`TitlebarInsetsProvider`] or root `ReactiveTraitStore`.
#[inline]
pub fn use_titlebar_insets() -> TitlebarInsets {
    use_trait::<TitlebarInsets>().sanitized()
}

/// Lexically overrides [`TitlebarInsets`] for its descendant subtree without remounting children.
#[component]
pub fn TitlebarInsetsProvider(
    #[prop(default)] insets: Prop<TitlebarInsets>,
    children: AnyView,
) -> impl View {
    TraitValueScope::<TitlebarInsets, _>::new(insets, children)
}

/// Zero-remount frameless desktop titlebar with automatic macOS traffic-light / Windows 11 caption
/// safe insets, caption drag-start & double-click maximize hooks, and optional custom window
/// control buttons (`Minimize`, `Maximize`/`Restore`, `Close`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn WindowTitlebar(
    #[prop(default = "")] title: TextProp,
    #[prop(default)] insets: OptProp<TitlebarInsets>,
    #[prop(default = false)] is_maximized: Prop<bool>,
    #[prop(default = false)] show_window_controls: Prop<bool>,
    #[prop(optional, strip_option, into)] on_drag_start: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_toggle_maximize: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_minimize: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option)] leading: Option<AnyView>,
    #[prop(optional, strip_option)] trailing: Option<AnyView>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let title = title.into_copy();
    let insets = insets.into_copy();
    let is_maximized = is_maximized.into_copy();
    let show_window_controls = show_window_controls.into_copy();
    let nv_style = nv_style.into_copy();
    let test_id = test_id.into_copy();
    let base_id = untrack(|| test_id.get().map(|t| t.as_ref().to_owned()));
    let last_down_us: StoredValue<Option<u64>> = StoredValue::new(None);

    let resolve_insets = move || {
        insets
            .get()
            .unwrap_or_else(use_titlebar_insets)
            .sanitized()
    };

    let mut drag_band = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .flex_grow(1.0)
                .min_width_px(0.0)
                .height_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .user_select(UserSelect::None)
                .color(theme.text.primary)
                .font_size(theme.typography.label.size)
                .font_weight(theme.typography.label.weight)
        })
        .on_event::<Interaction>(InteractionEvent::PointerDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.pointer_button() != 0 {
                return;
            }
            let ts = ev.timestamp().0;
            let is_double = last_down_us
                .try_write(|prev| {
                    let hit = prev.is_some_and(|p| ts >= p && ts - p <= CAPTION_DOUBLE_CLICK_US);
                    *prev = if hit { None } else { Some(ts) };
                    hit
                })
                .unwrap_or(false);
            if is_double {
                if let Some(cb) = on_toggle_maximize {
                    let _ = cb.try_call(());
                }
            } else if let Some(cb) = on_drag_start {
                let _ = cb.try_call(());
            }
        })
        .child(Text(move || title.get()));
    if let Some(ref b) = base_id {
        drag_band = drag_band.test_id(format!("{b}-drag"));
    }

    let mut root = Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Banner).label("Window titlebar"))
        .with(with)
        .style(move || {
            let theme = use_theme();
            let ins = resolve_insets();
            let min_h = if ins.height > 0.0 { ins.height } else { 36.0 };
            let trailing_pad = if show_window_controls.get() {
                theme.spacing.xs
            } else {
                ins.trailing_controls_width.max(theme.spacing.sm)
            };
            let leading_pad = ins.leading_controls_width.max(theme.spacing.sm);
            TypedStyle::new()
                .flex_row()
                .width_pct(100.0)
                .min_height_px(min_h)
                .padding_left(leading_pad)
                .padding_right(trailing_pad)
                .gap(theme.spacing.xs)
                .align_items(FlexAlign::Center)
                .user_select(UserSelect::None)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.raised,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: 0.0,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        });

    if let Some(lead) = leading {
        root = root.child(lead);
    }
    root = root.child(drag_band);
    if let Some(trail) = trailing {
        root = root.child(trail);
    }

    if untrack(|| show_window_controls.get()) || show_window_controls.is_reactive() {
        let btn_id = |suffix: &str| base_id.as_ref().map(|b| format!("{b}-{suffix}"));
        let controls = Node::new()
            .aria(AriaProps::new().role(AriaRole::Group).label("Window controls"))
            .style(move || {
                let theme = use_theme();
                let mut st = TypedStyle::new()
                    .flex_row()
                    .gap(theme.spacing.xs)
                    .align_items(FlexAlign::Center);
                if !show_window_controls.get() {
                    st = st.display(nativeview_tables::tables::Display::None);
                }
                st
            })
            .child(compact_toolbar_button(
                btn_id("min"),
                "—",
                "Minimize window",
                move || on_minimize.is_some(),
                move || {
                    if let Some(cb) = on_minimize {
                        let _ = cb.try_call(());
                    }
                },
            ))
            .child(compact_toolbar_button(
                btn_id("max"),
                move || if is_maximized.get() { "❐" } else { "□" },
                "Maximize or restore window",
                move || on_toggle_maximize.is_some(),
                move || {
                    if let Some(cb) = on_toggle_maximize {
                        let _ = cb.try_call(());
                    }
                },
            ))
            .child(compact_toolbar_button(
                btn_id("close"),
                "✕",
                "Close window",
                move || on_close.is_some(),
                move || {
                    if let Some(cb) = on_close {
                        let _ = cb.try_call(());
                    }
                },
            ));
        root = root.child(controls);
    }

    root
}
