//! Accessible width-measured middle-truncating label ([`MiddleTruncate`]) for paths, hashes, and
//! filenames.
//!
//! Uses one consistent measurement policy regardless of Cargo features (`measure_width` prop ->
//! ambient [`provide_text_width_measurer`] host shaper -> UAX #29 grapheme width-class fallback
//! differentiating narrow/wide Latin, digits, CJK, and emoji clusters while honoring live
//! `Typography` & `nv_style` overrides), caps width to `min(measured_width, max_width_px)`,
//! memoizes the computed truncation result once across display/hint/focusability/tooltip,
//! observes direction & typography reactively, gates tooltip focusability on `overlays`, and
//! passes the focusable control ID to `TooltipTriggerContext::notify_focus_target`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{EventFlags, FlexAlign, InteractionEvent};
use nativeview_interop::traits::{Locale, use_trait};
use nativeview_primitives::craft::{
    GraphemeIter, MiddleTruncateConfig, MiddleTruncateParts, middle_truncate_parts,
    middle_truncate_to_width,
};
#[cfg(feature = "overlays")]
use nativeview_primitives::use_instance_id;
use nativeview_reactive::{
    Callback, LocalSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Typography, UserSelect, WhiteSpace, resolve_node_rtl};
use nativeview_view::{
    AnyView, AriaProps, LazyChildren, ModifierList, Node, OptProp, OptTextProp, Prop, Text,
    TextProp, View, component, table_effect,
};

use crate::components::interactive::InteractionProps;
use crate::theme::{FontStack, use_theme};

/// Signature of a host-shaped text advance measurer: `(text, font_size_px, weight, letter_spacing_px, monospace) -> width_px`.
pub type TextWidthMeasurerFn = Rc<dyn Fn(&str, f32, u16, f32, bool) -> f32>;

#[derive(Clone)]
struct TextWidthMeasurerContext(TextWidthMeasurerFn);

/// Provides an ambient host-shaped text width measurer (e.g. backed by `nativeview-text`,
/// CoreText, Skia, or Canvas2D) consumed by descendant [`MiddleTruncate`] instances.
#[inline]
pub fn provide_text_width_measurer(measurer: TextWidthMeasurerFn) {
    provide_context(TextWidthMeasurerContext(measurer));
}

#[derive(Clone, Copy, PartialEq)]
struct ObservedTypography {
    font_size: f32,
    font_weight: u16,
    letter_spacing: f32,
    role_size_bits: u32,
    role_weight: u16,
    role_ls_bits: u32,
}

#[inline]
fn is_wide_cluster(cluster: &str) -> bool {
    let Some(first) = cluster.chars().next() else {
        return false;
    };
    let cp = first as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
    )
}

#[inline]
fn proportional_cluster_em(cluster: &str) -> f32 {
    if is_wide_cluster(cluster) {
        return 1.0;
    }
    let Some(first) = cluster.chars().next() else {
        return 0.0;
    };
    match first {
        ' ' | 'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' => 0.30,
        'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '/' | '\\' | '-' => 0.38,
        'm' | 'w' | 'M' | 'W' | '…' | '@' | '%' => 0.82,
        'A'..='Z' => 0.66,
        '0'..='9' => 0.56,
        _ => 0.54,
    }
}

/// Consistent UAX #29 width-class advance fallback used when no host-shaped measurer is installed
/// (differentiating narrow Latin, wide `M`/`W`, CJK fullwidth, and emoji clusters while honoring
/// font weight and tracking).
fn measure_fallback_grapheme_width(
    text: &str,
    font_size: f32,
    font_weight: u16,
    letter_spacing_px: f32,
    monospace: bool,
) -> f32 {
    if text.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
        return 0.0;
    }
    let weight_scale = if font_weight >= 600 { 1.04 } else { 1.0 };
    let tracking = if letter_spacing_px.is_finite() {
        letter_spacing_px
    } else {
        0.0
    };
    let mut total = 0.0f32;
    let mut clusters = 0usize;
    for (_, cluster) in GraphemeIter::new(text) {
        clusters += 1;
        let em = if monospace {
            if is_wide_cluster(cluster) { 1.2 } else { 0.60 }
        } else {
            proportional_cluster_em(cluster)
        };
        total += em * font_size * weight_scale;
    }
    if clusters > 1 {
        total += ((clusters - 1) as f32) * tracking;
    }
    total.max(0.0)
}

/// Middle-ellipsizing text display preserving distinctive head + tail for paths, hashes, and
/// filenames, with unified host-backed width measurement, memoized truncation across display/hint/
/// Shaped advance measurer callback (`text -> width in logical px`).
pub type TextWidthMeasurer = Rc<dyn Fn(&str) -> f32>;

/// tooltip/focusability, `min(viewport, max_width_px)` clamping, and reactive RTL & typography.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn MiddleTruncate(
    /// Full untruncated string (path, git SHA, filename, identifier).
    text: TextProp,
    /// Optional explicit upper width bound in logical pixels (capped by live `Resize` width).
    #[prop(default)]
    max_width_px: OptProp<f32>,
    /// Optional per-instance shaped advance measurer overriding the ambient context/fallback.
    #[prop(optional, strip_option)]
    measure_width: Option<TextWidthMeasurer>,
    /// Fallback grapheme budget when unconstrained by `max_width_px` or layout resize (default `28`).
    #[prop(default = 28)]
    max_graphemes: Prop<usize>,
    /// Minimum trailing grapheme clusters preserved (default `8`).
    #[prop(default = 8)]
    tail_graphemes: Prop<usize>,
    /// Keep filename extensions intact within budget (default `true`).
    #[prop(default = true)]
    preserve_extension: Prop<bool>,
    /// Optional explicit RTL override (`None` observes `resolve_node_rtl` then ambient `Locale`).
    #[prop(default)]
    rtl: OptProp<bool>,
    /// Render in monospace typography (recommended for hashes and paths).
    #[prop(default = false)]
    monospace: Prop<bool>,
    /// Show full string in a tooltip when truncated (requires `overlays` feature).
    #[prop(default = true)]
    show_tooltip: Prop<bool>,
    /// Optional callback receiving the exact full untruncated string when the user presses
    /// `Cmd/Ctrl+C` while focused.
    #[prop(optional, strip_option, into)]
    on_copy: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    LazyChildren::new(move || {
        let text = text.into_copy();
        let max_width_px = max_width_px.into_copy();
        let max_graphemes = max_graphemes.into_copy();
        let tail_graphemes = tail_graphemes.into_copy();
        let preserve_extension = preserve_extension.into_copy();
        let rtl = rtl.into_copy();
        let monospace = monospace.into_copy();
        let show_tooltip = show_tooltip.into_copy();
        let class = class.into_copy();
        let nv_style = nv_style.into_copy();
        let ambient_measurer = try_use_context::<TextWidthMeasurerContext>().map(|c| c.0);

        #[cfg(feature = "overlays")]
        let ctrl_id = {
            let tid_str = untrack(|| test_id.get()).map(Cow::into_owned);
            use_instance_id("nv-middle-truncate", tid_str.as_deref())
        };

        let measured_width: LocalSignal<Option<f32>> = LocalSignal::new(None);
        let layout_rtl: LocalSignal<Option<bool>> = LocalSignal::new(None);
        let observed_typo: LocalSignal<Option<ObservedTypography>> = LocalSignal::new(None);

        let compute_display = move || -> (Cow<'static, str>, bool) {
            let raw = text.get();
            let theme = use_theme();
            let is_mono = monospace.get();
            let role = if is_mono {
                theme.typography.code
            } else {
                theme.typography.ui
            };
            let default_ls = if role.tracking.is_finite() && role.size.is_finite() {
                role.tracking * role.size
            } else {
                0.0
            };
            let style_ov = nv_style.get();
            let has_class = !matches!(class.get(), StyleSpec::Empty);
            let obs = if has_class { observed_typo.get() } else { None };
            let role_size_bits = role.size.to_bits();
            let role_ls_bits = default_ls.to_bits();
            let font_size = style_ov
                .as_ref()
                .and_then(|s| s.explicit_font_size())
                .filter(|s| s.is_finite() && *s > 0.0)
                .or_else(|| {
                    obs.filter(|o| o.role_size_bits == role_size_bits)
                        .map(|o| o.font_size)
                        .filter(|s| s.is_finite() && *s > 0.0)
                })
                .unwrap_or(role.size);
            let font_weight = style_ov
                .as_ref()
                .and_then(|s| s.font_weight)
                .or_else(|| {
                    obs.filter(|o| o.role_weight == role.weight)
                        .map(|o| o.font_weight)
                        .filter(|&w| w > 0)
                })
                .unwrap_or(role.weight);
            let letter_spacing_px = style_ov
                .as_ref()
                .and_then(|s| s.letter_spacing)
                .or_else(|| {
                    obs.filter(|o| o.role_ls_bits == role_ls_bits)
                        .map(|o| o.letter_spacing)
                })
                .filter(|v| v.is_finite())
                .unwrap_or(default_ls);

            let effective_rtl = rtl
                .get()
                .or_else(|| layout_rtl.get())
                .unwrap_or_else(|| use_trait::<Locale>().is_rtl());
            let cfg = MiddleTruncateConfig::new(max_graphemes.get(), tail_graphemes.get())
                .with_preserve_extension(preserve_extension.get())
                .with_rtl(effective_rtl);

            let explicit_w = max_width_px.get().filter(|w| w.is_finite() && *w >= 0.0);
            let live_w = measured_width.get().filter(|w| w.is_finite() && *w >= 0.0);
            let active_w = match (explicit_w, live_w) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };

            let parts: MiddleTruncateParts<'_> = if let Some(w) = active_w {
                if let Some(custom) = measure_width.as_ref() {
                    middle_truncate_to_width(&raw, w, cfg, |s| custom(s))
                } else if let Some(host_m) = ambient_measurer.as_ref() {
                    middle_truncate_to_width(&raw, w, cfg, |s| {
                        host_m(s, font_size, font_weight, letter_spacing_px, is_mono)
                    })
                } else {
                    middle_truncate_to_width(&raw, w, cfg, |s| {
                        measure_fallback_grapheme_width(
                            s,
                            font_size,
                            font_weight,
                            letter_spacing_px,
                            is_mono,
                        )
                    })
                }
            } else {
                middle_truncate_parts(&raw, cfg)
            };
            if !parts.truncated {
                (raw, false)
            } else {
                let mut out = String::with_capacity(
                    parts.head.len()
                        + parts.tail.len()
                        + parts.ellipsis.len()
                        + usize::from(parts.rtl_isolate) * 18,
                );
                parts.write_into(&mut out);
                (Cow::Owned(out), true)
            }
        };

        // Memoize the computed truncation result ONCE per reactive change and share across display,
        // accessibility hint, focusability, and tooltip open gating (zero redundant recomputation).
        let display_state: LocalSignal<(Cow<'static, str>, bool)> =
            LocalSignal::new(untrack(&compute_display));
        create_effect(move || {
            let next = compute_display();
            if display_state.with_untracked(|cur| *cur != next) {
                display_state.set(next);
            }
        });

        let has_copy = on_copy.is_some();
        #[cfg(feature = "overlays")]
        let is_focusable = Prop::Derived(Box::new(move || {
            has_copy || (show_tooltip.get() && display_state.with(|s| s.1))
        }))
        .into_copy();
        #[cfg(not(feature = "overlays"))]
        let is_focusable = Prop::Static(has_copy).into_copy();

        let full_label = OptTextProp::Derived(Box::new(move || Some(text.get())));
        let full_hint = OptTextProp::Derived(Box::new(move || {
            display_state.with(|s| s.1).then(|| text.get())
        }));
        let display_text = TextProp::Derived(Box::new(move || display_state.with(|s| s.0.clone())));

        let sync_node_metrics =
            move |store: &nativeview_store::NodeStore, node: nativeview_store::NodeId| {
                let next_rtl = resolve_node_rtl(store, node);
                if layout_rtl.peek() != next_rtl {
                    layout_rtl.set(next_rtl);
                }
                let has_class = !matches!(untrack(|| class.get()), StyleSpec::Empty);
                if !has_class {
                    if observed_typo.peek().is_some() {
                        observed_typo.set(None);
                    }
                    return;
                }
                if let Some(t) = store.try_row::<Typography>(node) {
                    let (role_size_bits, role_weight, role_ls_bits) = untrack(|| {
                        let theme = use_theme();
                        let role = if monospace.get() {
                            theme.typography.code
                        } else {
                            theme.typography.ui
                        };
                        let ls = if role.tracking.is_finite() && role.size.is_finite() {
                            role.tracking * role.size
                        } else {
                            0.0
                        };
                        (role.size.to_bits(), role.weight, ls.to_bits())
                    });
                    let next_typo = Some(ObservedTypography {
                        font_size: t.font_size(),
                        font_weight: t.font_weight(),
                        letter_spacing: t.letter_spacing(),
                        role_size_bits,
                        role_weight,
                        role_ls_bits,
                    });
                    if observed_typo.peek() != next_typo {
                        observed_typo.set(next_typo);
                    }
                }
            };

        // Reactively observe direction and invalidate any cached class-derived Typography whenever
        // Locale, monospace, theme/TextScale font size, or nv_style typography overrides change
        // (avoiding pre-style Typography reads from overriding live role/nv_style values).
        let observe_reactive = table_effect(
            move || {
                let theme = use_theme();
                let is_mono = monospace.get();
                let role = if is_mono {
                    theme.typography.code
                } else {
                    theme.typography.ui
                };
                let st = nv_style.get();
                (
                    use_trait::<Locale>(),
                    is_mono,
                    role.size.to_bits(),
                    st.as_ref()
                        .and_then(|s| s.explicit_font_size().map(f32::to_bits)),
                    st.as_ref().and_then(|s| s.font_weight),
                    st.as_ref().and_then(|s| s.letter_spacing.map(f32::to_bits)),
                )
            },
            move |tx, node, _: &(Locale, bool, u32, Option<u32>, Option<u16>, Option<u32>)| {
                let next_rtl = resolve_node_rtl(tx.store(), node);
                if layout_rtl.peek() != next_rtl {
                    layout_rtl.set(next_rtl);
                }
                if observed_typo.peek().is_some() {
                    observed_typo.set(None);
                }
            },
        );

        let build_control = move || {
            #[cfg(feature = "overlays")]
            let tip = crate::components::use_tooltip_trigger();

            #[cfg(feature = "overlays")]
            let aria = AriaProps::new()
                .role(AriaRole::Text)
                .label(full_label)
                .hint(full_hint)
                .described_by(move || tip.and_then(|t| t.described_by.get()));
            #[cfg(not(feature = "overlays"))]
            let aria = AriaProps::new()
                .role(AriaRole::Text)
                .label(full_label)
                .hint(full_hint);

            let node = Node::new()
                .test_id(test_id)
                .data_slot("middle-truncate")
                .with(
                    InteractionProps::new()
                        .focusable(move || is_focusable.get())
                        .tab_index(move || is_focusable.get().then_some(0i16)),
                )
                .on_layout(move |ev_cx| {
                    sync_node_metrics(ev_cx.store(), ev_cx.current_target());
                })
                .on_resize(move |ev_cx| {
                    let w = ev_cx.event().width();
                    if w.is_finite() && w >= 0.0 && measured_width.peek() != Some(w) {
                        measured_width.set(Some(w));
                    }
                    sync_node_metrics(ev_cx.store(), ev_cx.current_target());
                })
                .with(with)
                .aria(aria)
                .class(class)
                .style(move || {
                    let theme = use_theme();
                    let role = if monospace.get() {
                        theme.typography.code
                    } else {
                        theme.typography.ui
                    };
                    let focus_ring = theme.border.focus;
                    let letter_spacing_px = if role.tracking.is_finite() && role.size.is_finite() {
                        role.tracking * role.size
                    } else {
                        0.0
                    };
                    let mut st = TypedStyle::row()
                        .align(FlexAlign::Center)
                        .min_width_px(0.0)
                        .white_space(WhiteSpace::NoWrap)
                        .user_select(UserSelect::Text)
                        .font_size(role.size)
                        .line_height_ratio(role.line_height)
                        .font_weight(role.weight)
                        .letter_spacing(letter_spacing_px)
                        .color(theme.text.primary)
                        .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0));
                    if monospace.get() {
                        st = st.font_family(FontStack::Mono.css());
                    }
                    st.merge_opt(nv_style.get().as_ref())
                })
                .with(observe_reactive)
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    let flags = ev.flags();
                    let has_copy_mod = flags.contains(EventFlags::MOD_META)
                        || flags.contains(EventFlags::MOD_CTRL);
                    if has_copy_mod
                        && ev.key().eq_ignore_ascii_case("c")
                        && !ev.is_composing()
                        && let Some(cb) = on_copy
                    {
                        cx.prevent_default();
                        cx.stop_propagation();
                        let _ = cb.try_call(text.get().into_owned());
                    }
                })
                .child(
                    Text(display_text)
                        .data_slot("middle-truncate-visual")
                        .aria(AriaProps::new().hidden(true)),
                );

            #[cfg(feature = "overlays")]
            {
                let focus_target_id = ctrl_id.clone();
                node.debug_id(ctrl_id)
                    .on_focus(move |_| {
                        crate::components::TooltipTriggerContext::notify_focus_target(
                            tip,
                            false,
                            Some(focus_target_id.clone()),
                        );
                    })
                    .on_blur(move |_| {
                        crate::components::TooltipTriggerContext::notify_blur(tip);
                    })
            }
            #[cfg(not(feature = "overlays"))]
            node
        };

        #[cfg(feature = "overlays")]
        {
            let tip_open = OptProp::Derived(Box::new(move || {
                if show_tooltip.get() && display_state.with(|s| s.1) {
                    None
                } else {
                    Some(false)
                }
            }));
            let tip_content = TextProp::Derived(Box::new(move || text.get()));
            AnyView::new(
                crate::components::Tooltip::builder()
                    .content(tip_content)
                    .open(tip_open)
                    .trigger(crate::components::TooltipTrigger::Control)
                    .children(AnyView::new(LazyChildren::new(build_control)))
                    .build(),
            )
        }
        #[cfg(not(feature = "overlays"))]
        {
            let _ = show_tooltip;
            AnyView::new(build_control())
        }
    })
}
