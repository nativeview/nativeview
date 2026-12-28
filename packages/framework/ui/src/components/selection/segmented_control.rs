//! Adaptive [`SegmentedControl`]: renders [`NativeSegmentedControl`] on native OS hosts under
//! [`PresentationPolicy::ADAPTIVE`] / [`PresentationPolicy::NATIVE`] (when the
//! `segmented-control` feature is enabled), and a theme-styled accessible pill segmented control
//! (`role="radiogroup"` / `role="radio"`) on Web, Skia, Headless, or [`PresentationPolicy::CUSTOM`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{Callback, ReadSignal, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierFn, Node, OptProp, OptTextProp, Prop, Text, View, component,
};

use nativeview_primitives::choice_group::{choice_nav_index_any_axis, choice_tab_stop};

use crate::components::interactive::{InteractionProps, use_instance_id};
use crate::components::listbox::ListOption;
#[cfg(feature = "segmented-control")]
use crate::components::native_segmented_control::NativeSegmentedControl;
use crate::parts::use_is_rtl;
use crate::presentation::PresentationPolicy;
use crate::theme::{
    PlatformLook, Radius, Skin, Theme, cached_theme_style, ui_preset_key, use_theme,
};

const TRACK_PADDING: f32 = 2.0;

#[inline]
const fn uses_squircle(theme: &Theme) -> bool {
    !matches!(theme.look, PlatformLook::Terminal)
        && (matches!(theme.look, PlatformLook::Apple) || matches!(theme.skin, Skin::Soft))
}

#[inline]
const fn segment_radii(theme: &Theme) -> (f32, f32) {
    let outer = theme.radius.md;
    (outer, Radius::inner(outer, TRACK_PADDING))
}

/// Adaptive segmented control for selecting one option from a small inline set.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SegmentedControl(
    options: Prop<Vec<ListOption>>,
    #[prop(default)] value: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let options_copy = options.into_copy();
    let value_copy = value.into_copy();
    let disabled_copy = disabled.into_copy();
    let tint = tint.into_copy();
    let direction = direction.into_copy();
    let focusable = focusable.into_copy();
    let tab_index = tab_index.into_copy();
    let id = id.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_describedby = aria_describedby.into_copy();
    let test_id = test_id.into_copy();
    let presentation = presentation.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    #[cfg(feature = "segmented-control")]
    let native = {
        let with = with.clone();
        move || {
            let mut native = NativeSegmentedControl::builder()
                .options(options_copy)
                .value(value_copy)
                .disabled(disabled_copy)
                .tint(tint)
                .direction(direction)
                .focusable(focusable)
                .tab_index(tab_index)
                .id(id)
                .accessibility_label(a11y_copy)
                .aria_describedby(aria_describedby)
                .test_id(test_id)
                .nv_style(nv_style_copy)
                .with(with.call());
            if let Some(n) = name.clone() {
                native = native.name(n);
            }
            if let Some(cb) = on_change {
                native = native.on_change(cb);
            }
            native.build()
        }
    };

    let drawn = move || {
        let with = with.call();
        let id_init = untrack(|| id.get()).map(Cow::into_owned);
        let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
        let base_id = use_instance_id(
            "nv-segmented",
            id_init
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(tid_init.as_deref()),
        );
        let group_tid = tid_init.unwrap_or_else(|| base_id.clone());

        let segments = For::new(
            Prop::Derived(Box::new(move || options_copy.get())),
            |opt| opt.value.clone(),
            move |row: ReadSignal<ListOption>| {
                let opt_val = row.peek().value;
                let opt_val_press = opt_val.clone();
                let opt_val_key = opt_val.clone();
                let seg_tid = format!("{group_tid}-option-{opt_val}");
                let is_opt_disabled = move || disabled_copy.get() || row.with(|o| o.disabled);
                let is_selected =
                    move || row.with(|o| value_copy.get().as_deref() == Some(o.value.as_str()));

                Node::new()
                    .test_id(seg_tid)
                    .data_slot("segmented-option")
                    .aria(AriaProps::new().role(AriaRole::Radio).checked(move || {
                        Some(if is_selected() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .with(
                        InteractionProps::new()
                            .disabled(is_opt_disabled)
                            .focusable(true)
                            .tab_index(move || {
                                Some(if is_opt_disabled() {
                                    -1i16
                                } else {
                                    let cur = value_copy.get();
                                    let is_stop = options_copy.with(|list| {
                                        let stop = choice_tab_stop(
                                            list.len(),
                                            |i| cur.as_deref() == Some(list[i].value.as_str()),
                                            |i| list[i].disabled,
                                        );
                                        stop.is_some_and(|idx| {
                                            row.with(|cur_opt| list[idx].value == cur_opt.value)
                                        })
                                    });
                                    if is_stop { 0i16 } else { -1i16 }
                                })
                            }),
                    )
                    .class(move || {
                        let theme = use_theme();
                        let sel = is_selected();
                        let dis = is_opt_disabled();
                        let key = ui_preset_key(
                            "nv.ui.segmented.opt",
                            (sel as u64) | ((dis as u64) << 1),
                        );
                        cached_theme_style(&theme, key, |theme| {
                            let (_, inner_radius) = segment_radii(theme);
                            let mut base = TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                .radius(inner_radius)
                                .border(1.0, nativeview_abi::ColorRgba::TRANSPARENT)
                                .cursor(if dis {
                                    CursorKind::Default
                                } else {
                                    CursorKind::Pointer
                                })
                                .opacity(if dis { 0.5 } else { 1.0 });
                            if uses_squircle(theme) {
                                base = base.squircle();
                            }
                            if sel {
                                base.bg(theme.surface.raised)
                                    .border(1.0, theme.border.strong)
                                    .color(theme.text.primary)
                            } else {
                                base.color(theme.text.secondary)
                            }
                        })
                    })
                    .on_press(move |_| {
                        if !untrack(is_opt_disabled)
                            && untrack(|| value_copy.get()).as_deref()
                                != Some(opt_val_press.as_str())
                            && let Some(cb) = on_change
                        {
                            let _ = cb.try_call(opt_val_press.clone());
                        }
                    })
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        let ev = cx.event();
                        if untrack(|| disabled_copy.get())
                            || ev.is_composing()
                            || ev.meta()
                            || ev.ctrl()
                            || ev.alt()
                        {
                            return;
                        }
                        let key = ev.key();
                        let next_val = match key {
                            "Enter" | " " | "Space" => {
                                if untrack(is_opt_disabled)
                                    || untrack(|| value_copy.get()).as_deref()
                                        == Some(opt_val_key.as_str())
                                {
                                    None
                                } else {
                                    Some(opt_val_key.clone())
                                }
                            }
                            "ArrowRight" | "ArrowDown" | "ArrowLeft" | "ArrowUp" | "Home"
                            | "End" => untrack(|| {
                                let is_rtl = use_is_rtl(direction.get());
                                let cur = value_copy.get();
                                options_copy.with(|opts| {
                                    let cur_idx = cur
                                        .as_deref()
                                        .and_then(|v| opts.iter().position(|o| o.value == v))
                                        .or_else(|| {
                                            opts.iter().position(|o| o.value == opt_val_key)
                                        });
                                    let next_idx = choice_nav_index_any_axis(
                                        opts.len(),
                                        cur_idx,
                                        key,
                                        is_rtl,
                                        true,
                                        |i| opts[i].disabled,
                                    )?;
                                    (Some(next_idx) != cur_idx)
                                        .then(|| opts[next_idx].value.clone())
                                })
                            }),
                            _ => None,
                        };
                        if let Some(v) = next_val {
                            cx.stop_propagation();
                            if let Some(cb) = on_change {
                                let _ = cb.try_call(v);
                            }
                        }
                    })
                    .child(Text(move || row.with(|o| o.label.clone())).class(move || {
                        let theme = use_theme();
                        let sel = is_selected();
                        cached_theme_style(
                            &theme,
                            ui_preset_key("nv.ui.segmented.label", sel as u64),
                            |theme| {
                                let color = if sel {
                                    theme.text.primary
                                } else {
                                    theme.text.secondary
                                };
                                TypedStyle::new()
                                    .font_size(theme.typography.label.size)
                                    .font_weight(500)
                                    .color(color)
                            },
                        )
                    }))
            },
        );

        AnyView::new(
            Node::new()
                .debug_id(id)
                .test_id(test_id)
                .data_slot("segmented-control")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::RadioGroup)
                        .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                        .described_by(aria_describedby),
                )
                .with(
                    InteractionProps::new()
                        .disabled(disabled_copy)
                        .roving_focus_group(true),
                )
                .class(move || {
                    let theme = use_theme();
                    let base = cached_theme_style(
                        &theme,
                        ui_preset_key("nv.ui.segmented.root", 0),
                        |theme| {
                            let (outer_radius, _) = segment_radii(theme);
                            let mut style = TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(TRACK_PADDING)
                                .padding(TRACK_PADDING)
                                .radius(outer_radius)
                                .bg(theme.surface.sunken)
                                .border(1.0, theme.border.subtle);
                            if uses_squircle(theme) {
                                style = style.squircle();
                            }
                            style
                        },
                    );
                    base.merge(class_copy.get())
                })
                .style_opt(nv_style_copy)
                .with(with)
                .child(segments),
        )
    };

    #[cfg(feature = "segmented-control")]
    return AnyView::new(crate::presentation::leaf_presentation::<
        nativeview_segmented_control::SegmentedControl,
        _,
        _,
    >(presentation, native, drawn));
    #[cfg(not(feature = "segmented-control"))]
    {
        let _ = (presentation, name, tint, direction, focusable, tab_index);
        drawn()
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::{CornerCurve, Layout, Visual};
    use nativeview_view::{ReactiveSurface, view};

    use super::{SegmentedControl, TRACK_PADDING};
    use crate::components::listbox::ListOption;
    use crate::presentation::PresentationPolicy;
    use crate::theme::{PlatformLook, Polarity, Radius, Skin, Theme, ThemeProvider};

    #[test]
    fn segmented_control_thumb_is_concentric_and_squircle_follows_look_and_skin() {
        let cases = [
            ("default", Theme::LIGHT, 6.0, 4.0, CornerCurve::Circular),
            (
                "apple",
                Theme::LIGHT.with_platform_look(PlatformLook::Apple),
                10.0,
                8.0,
                CornerCurve::Continuous,
            ),
            (
                "fluent",
                Theme::LIGHT.with_platform_look(PlatformLook::Fluent),
                4.0,
                2.0,
                CornerCurve::Circular,
            ),
            (
                "material",
                Theme::LIGHT.with_platform_look(PlatformLook::Material),
                12.0,
                10.0,
                CornerCurve::Circular,
            ),
            (
                "soft",
                Theme::preset(Polarity::Light, Skin::Soft),
                12.0,
                10.0,
                CornerCurve::Continuous,
            ),
            (
                "terminal",
                Theme::DARK.with_platform_look(PlatformLook::Terminal),
                0.0,
                0.0,
                CornerCurve::Circular,
            ),
            (
                "soft_terminal",
                Theme::preset(Polarity::Dark, Skin::Soft)
                    .with_platform_look(PlatformLook::Terminal),
                0.0,
                0.0,
                CornerCurve::Circular,
            ),
        ];

        for (label, theme, expected_outer, expected_inner, expected_curve) in cases {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                let opts = vec![ListOption::new("a", "Day"), ListOption::new("b", "Week")];
                view! {
                    ThemeProvider(theme: theme) {
                        SegmentedControl(
                            test_id: "seg",
                            presentation: PresentationPolicy::CUSTOM,
                            options: opts,
                            value: "a",
                        )
                    }
                }
            });
            let mut headless = HeadlessBackend::new();
            surface
                .commit_to(FrameId(1), &mut headless)
                .expect("commit segmented control");
            let store = surface.store();
            let root_id = store.find_by_test_id("seg").expect("seg root");
            let opt_id = store.find_by_test_id("seg-option-a").expect("seg option");
            let root_vis = store.row::<Visual>(root_id);
            let root_lay = store.row::<Layout>(root_id);
            let opt_vis = store.row::<Visual>(opt_id);

            assert_eq!(
                root_lay.padding_left().value(),
                TRACK_PADDING,
                "{label} padding"
            );
            assert_eq!(
                root_vis.border_radius(),
                expected_outer,
                "{label} outer radius"
            );
            assert_eq!(
                opt_vis.border_radius(),
                expected_inner,
                "{label} inner radius"
            );
            assert_eq!(
                opt_vis.border_radius(),
                Radius::inner(root_vis.border_radius(), root_lay.padding_left().value()),
                "{label} concentric invariant"
            );
            assert_eq!(
                root_vis.corner_curve(),
                expected_curve,
                "{label} root curve"
            );
            assert_eq!(
                opt_vis.corner_curve(),
                expected_curve,
                "{label} option curve"
            );
        }
    }
}
