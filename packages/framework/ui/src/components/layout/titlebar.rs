//! Zero-remount frameless desktop titlebar container ([`WindowTitlebar`]), reactive inset hook
//! ([`use_titlebar_insets`]), and lexical provider ([`TitlebarInsetsProvider`]).
//!
//! Automatically reserves OS-safe physical padding for macOS traffic lights and Windows 11 / Linux
//! caption buttons (respecting ambient RTL when no explicit `insets` prop or provider override is
//! present), emits double-click maximize toggles on caption areas, and optionally renders
//! accessible frameless window controls (`Minimize`, `Maximize`/`Restore`, `Close`) backed by
//! `compact_toolbar_button` on the OS-appropriate physical edge without double-reserving insets.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{
    try_use_trait, use_trait, PlatformOs, TitlebarInsets, WindowControlsSide,
};
use nativeview_reactive::{untrack, Callback, CopyProp, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AlignSelf, AriaRole, Display, Interaction, UserSelect};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp,
    TraitValueScope, View,
};

use crate::parts::{compact_toolbar_button, use_is_rtl, use_reading_direction};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Maximum interval (in µs) between two primary caption presses treated as a double-click maximize
/// toggle (`400 ms`).
const CAPTION_DOUBLE_CLICK_US: u64 = 400_000;
/// Maximum Euclidean distance (in logical dp) between two primary caption presses treated as a
/// double-click maximize toggle (`8.0 dp`).
const CAPTION_DOUBLE_CLICK_MAX_DIST_DP: f32 = 8.0;

/// Subscribes reactively to the active [`TitlebarInsets`] from the nearest
/// [`TitlebarInsetsProvider`] or root `ReactiveTraitStore`.
///
/// When neither a provider nor the root store has explicitly set [`TitlebarInsets`], derives the
/// platform preset from ambient [`PlatformOs`] (falling back to [`PlatformOs::runtime`]) and
/// ambient RTL (`Locale::is_rtl()`).
#[inline]
pub fn use_titlebar_insets() -> TitlebarInsets {
    if let Some(explicit) = try_use_trait::<TitlebarInsets>() {
        return explicit.sanitized();
    }
    let os = match use_trait::<PlatformOs>() {
        PlatformOs::Unknown => PlatformOs::runtime(),
        os => os,
    };
    TitlebarInsets::platform_preset(os, use_is_rtl(None)).sanitized()
}

/// Lexically overrides [`TitlebarInsets`] for its descendant subtree without remounting children.
#[component]
pub fn TitlebarInsetsProvider(
    #[prop(default)] insets: Prop<TitlebarInsets>,
    children: AnyView,
) -> impl View {
    TraitValueScope::<TitlebarInsets, _>::new(insets, children)
}

fn suffix_test_id(
    test_id: &CopyProp<Option<Cow<'static, str>>>,
    is_reactive: bool,
    suffix: &'static str,
) -> OptTextProp {
    if !is_reactive {
        OptTextProp::Static(
            test_id
                .get()
                .map(|b| Cow::Owned(format!("{b}-{suffix}"))),
        )
    } else {
        let tid = *test_id;
        OptTextProp::Derived(Box::new(move || {
            tid.get().map(|b| Cow::Owned(format!("{b}-{suffix}")))
        }))
    }
}

/// Zero-remount frameless desktop titlebar with automatic macOS traffic-light / Windows 11 caption
/// safe insets, caption drag-start & double-click maximize hooks, and optional custom window
/// control buttons (`Minimize`, `Maximize`/`Restore`, `Close`).
///
/// # Modal OS Window Drag & Double-Click
///
/// Hosts wiring `on_drag_start` to modal OS window-move loops (`NSWindow performWindowDragWithEvent:`,
/// Win32 `WM_SYSCOMMAND`/`SC_MOVE`, or Wayland `xdg_toplevel_move`) should defer modal capture
/// past pointer drag slop (or rely on OS caption hit-testing via `classify_window_chrome_hit`) so
/// the second primary press for double-click maximize remains reachable.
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
    let test_id_is_reactive = test_id.is_reactive();
    let test_id = test_id.into_copy();
    let last_down: StoredValue<Option<(u64, f32, f32, u32)>> = StoredValue::new(None);

    let resolve_insets = move || {
        insets
            .get()
            .unwrap_or_else(use_titlebar_insets)
            .sanitized()
    };

    let drag_band = Node::new()
        .test_id(suffix_test_id(&test_id, test_id_is_reactive, "drag"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .flex_grow(1.0)
                .min_width_px(0.0)
                .align_self(AlignSelf::Stretch)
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
            let x = ev.x();
            let y = ev.y();
            let pointer_id = ev.pointer_id();
            let finite_coords = x.is_finite() && y.is_finite();

            let mut out_of_order = false;
            let is_double = if on_toggle_maximize.is_some() {
                last_down
                    .try_write(|prev| {
                        if let Some((prev_ts, prev_x, prev_y, prev_pid)) = *prev {
                            if ts < prev_ts {
                                out_of_order = true;
                                return false;
                            }
                            let within_time = ts - prev_ts <= CAPTION_DOUBLE_CLICK_US;
                            let same_pointer = pointer_id == prev_pid;
                            let within_dist = finite_coords
                                && prev_x.is_finite()
                                && prev_y.is_finite()
                                && (x - prev_x).hypot(y - prev_y)
                                    <= CAPTION_DOUBLE_CLICK_MAX_DIST_DP;
                            if within_time && same_pointer && within_dist {
                                *prev = None;
                                return true;
                            }
                        }
                        *prev = finite_coords.then_some((ts, x, y, pointer_id));
                        false
                    })
                    .unwrap_or(false)
            } else {
                false
            };
            if out_of_order {
                return;
            }
            if is_double {
                if let Some(cb) = on_toggle_maximize {
                    let _ = cb.try_call(());
                }
            } else if let Some(cb) = on_drag_start {
                let _ = cb.try_call(());
            }
        })
        .child(Text(move || title.get()));

    let mut content_row = Node::new().style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .direction(use_reading_direction(None))
            .flex_direction(FlexDirection::Row)
            .flex_grow(1.0)
            .min_width_px(0.0)
            .align_self(AlignSelf::Stretch)
            .gap(theme.spacing.xs)
            .align_items(FlexAlign::Center)
    });
    if let Some(lead) = leading {
        content_row = content_row.child(lead);
    }
    content_row = content_row.child(drag_band);
    if let Some(trail) = trailing {
        content_row = content_row.child(trail);
    }

    let mut root = Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Banner).label("Window titlebar"))
        .with(with)
        .style(move || {
            let theme = use_theme();
            let rtl = use_is_rtl(None);
            let ins = resolve_insets();
            let show_controls = show_window_controls.get();
            let controls_left = ins.controls_on_left(rtl);
            let min_h = if ins.height > 0.0 {
                ins.height
            } else if ins.controls_side == WindowControlsSide::None {
                0.0
            } else {
                36.0
            };
            let (pad_left, pad_right) = ins.resolve_horizontal_padding(
                rtl,
                show_controls,
                theme.spacing.sm,
                theme.spacing.xs,
            );
            TypedStyle::new()
                // The system decides on which side its buttons are, and not the direction of the language.
                .direction(LayoutDirection::Ltr)
                .flex_direction(if show_controls && controls_left {
                    FlexDirection::RowReverse
                } else {
                    FlexDirection::Row
                })
                .width_pct(100.0)
                .min_height_px(min_h)
                .padding_left(pad_left)
                .padding_right(pad_right)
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
        })
        .child(content_row);

    if untrack(|| show_window_controls.get()) || show_window_controls.is_reactive() {
        let btn_id = |suffix: &'static str| suffix_test_id(&test_id, test_id_is_reactive, suffix);
        let controls = Node::new()
            .aria(AriaProps::new().role(AriaRole::Group).label("Window controls"))
            .style(move || {
                let theme = use_theme();
                let mut st = TypedStyle::new()
                    // Systems have these in the order of the language, too.
                    .direction(use_reading_direction(None))
                    .flex_row()
                    .gap(theme.spacing.xs)
                    .align_items(FlexAlign::Center);
                if !show_window_controls.get() {
                    st = st.display(Display::None);
                }
                st
            })
            .child(compact_toolbar_button(
                btn_id("min"),
                "—",
                "Minimize window",
                on_minimize.is_some(),
                move || {
                    if let Some(cb) = on_minimize {
                        let _ = cb.try_call(());
                    }
                },
            ))
            .child(compact_toolbar_button(
                btn_id("max"),
                move || if is_maximized.get() { "❐" } else { "□" },
                move || {
                    if is_maximized.get() {
                        "Restore window"
                    } else {
                        "Maximize window"
                    }
                },
                on_toggle_maximize.is_some(),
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
                on_close.is_some(),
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
