//! Reactive `.class(...)` effect updaters supporting zero-alloc [`ConstPackedStyle`] toggles,
//! `Arc<PackedStyle>` `ptr::eq` skips, and exact mixed transitions (`Const <-> Packed <-> Typed`).

use std::sync::Arc;

use nativeview_store::NodeId;
use nativeview_style::{ConstPackedStyle, PackedStyle, StyleOverrideMask, StyleSpec, TypedStyle};

use crate::context::with_mount_cx;
use crate::theme::{ambient_theme_values, resolve_env_for_scope, ThemeScope};

use super::resolve_themed_spec_packed;

pub(super) enum AppliedClass {
    Const(&'static ConstPackedStyle),
    Packed(Arc<PackedStyle>),
    Typed(Box<TypedStyle>),
}

impl AppliedClass {
    #[inline]
    fn as_style(&self) -> Option<&TypedStyle> {
        match self {
            Self::Const(_) => None,
            Self::Packed(p) => Some(p.style()),
            Self::Typed(s) => Some(s),
        }
    }

    fn clear_diff_against_typed(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut nativeview_store::Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        match self {
            Self::Const(cp) => cp.clear_diff_against_typed(next, tx, node, overrides),
            Self::Packed(p) => p.style().clear_diff_from(next, tx, node, overrides),
            Self::Typed(s) => s.clear_diff_from(next, tx, node, overrides),
        }
    }
}

pub(super) fn apply_packed_effect(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    next: Arc<PackedStyle>,
    prev: &mut Option<Arc<PackedStyle>>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    let mut applied = false;
    let mut next_overrides = None;
    let _ = with_mount_cx(payload, |cx| {
        if !cx.tx.store().is_live(node) {
            return;
        }
        let had_scroll = cx.tx.store().has::<nativeview_tables::tables::Scroll>(node);
        let overrides = cx.style_overrides(node).copied();
        if overrides == *prev_overrides {
            if PackedStyle::apply_arc_with_prev(
                &next,
                prev.as_ref(),
                &mut cx.tx,
                node,
                overrides.as_ref(),
            ) {
                super::super::resync_scroll_if_attached(cx, node, had_scroll);
                next_overrides = overrides;
                applied = true;
            }
        } else {
            if let Some(ref old) = *prev {
                old.style()
                    .clear_diff_from(Some(next.style()), &mut cx.tx, node, overrides.as_ref());
            }
            next.style().apply_to_tx_with_prev_and_overrides(
                prev.as_ref().map(|p| p.style()),
                prev_overrides.as_ref(),
                &mut cx.tx,
                node,
                overrides.as_ref(),
            );
            super::super::resync_scroll_if_attached(cx, node, had_scroll);
            next_overrides = overrides;
            applied = true;
        }
    });
    if applied {
        *prev = Some(next);
        *prev_overrides = next_overrides;
    }
}

pub(super) fn apply_dynamic_spec_effect(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    spec: &StyleSpec,
    theme_scope: Option<&ThemeScope>,
    prev: &mut Option<AppliedClass>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    match spec {
        StyleSpec::ConstPacked(cp) => {
            apply_dynamic_const_packed(payload, node, cp, theme_scope, prev, prev_overrides);
        }
        StyleSpec::Packed(p) => {
            apply_dynamic_packed(payload, node, Arc::clone(p), prev, prev_overrides);
        }
        StyleSpec::Themed { .. }
        | StyleSpec::Semantic { .. }
        | StyleSpec::DynamicKeyed(_) => {
            let next = resolve_themed_spec_packed(spec, theme_scope);
            apply_dynamic_packed(payload, node, next, prev, prev_overrides);
        }
        StyleSpec::Empty => {
            let mut applied = false;
            let mut next_overrides = None;
            let _ = with_mount_cx(payload, |cx| {
                if !cx.tx.store().is_live(node) {
                    return;
                }
                let overrides = cx.style_overrides(node).copied();
                if let Some(ref old) = *prev {
                    old.clear_diff_against_typed(None, &mut cx.tx, node, overrides.as_ref());
                    next_overrides = overrides;
                    applied = true;
                }
            });
            if applied {
                *prev = None;
                *prev_overrides = next_overrides;
            }
        }
        StyleSpec::Static(ts) => {
            apply_dynamic_typed(payload, node, ts, prev, prev_overrides);
        }
        StyleSpec::Owned(ts) => {
            apply_dynamic_typed(payload, node, ts, prev, prev_overrides);
        }
        StyleSpec::Dynamic(f) => {
            let env = resolve_env_for_scope(theme_scope);
            let resolved = if let Some(ts) = theme_scope {
                ts.with_theme(|theme| f(theme, &env))
            } else {
                let theme = ambient_theme_values();
                f(&theme, &env)
            };
            apply_dynamic_typed(payload, node, &resolved, prev, prev_overrides);
        }
    }
}

fn apply_dynamic_const_packed(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    next: &'static ConstPackedStyle,
    theme_scope: Option<&ThemeScope>,
    prev: &mut Option<AppliedClass>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    let mut applied = false;
    let mut next_overrides = None;
    let _ = with_mount_cx(payload, |cx| {
        if !cx.tx.store().is_live(node) {
            return;
        }
        let overrides = cx.style_overrides(node).copied();
        let fallback_pal = if next.has_semantic_colors() {
            if let Some(ts) = theme_scope {
                if let Some(pid) = ts.palette_id() {
                    if cx.tx.store().resolve_node_palette(node).map(|p| p.id) == Some(pid) {
                        None
                    } else {
                        Some(
                            cx.tx
                                .store()
                                .tokens()
                                .palette(pid)
                                .map(|p| p.colors)
                                .unwrap_or_else(|| {
                                    nativeview_reactive::untrack(|| ts.with_theme(|t| t.colors))
                                }),
                        )
                    }
                } else {
                    Some(ts.with_theme(|t| t.colors))
                }
            } else if cx.tx.store().resolve_node_palette(node).is_some() {
                None
            } else {
                Some(ambient_theme_values().colors)
            }
        } else {
            None
        };
        let had_scroll = cx.tx.store().has::<nativeview_tables::tables::Scroll>(node);
        match *prev {
            None => {
                next.apply_to_tx_with_palette(
                    &mut cx.tx,
                    node,
                    fallback_pal.as_ref(),
                    overrides.as_ref(),
                );
                super::super::resync_scroll_if_attached(cx, node, had_scroll);
                next_overrides = overrides;
                applied = true;
            }
            Some(AppliedClass::Const(old_cp)) => {
                if next.apply_with_prev(
                    Some(old_cp),
                    prev_overrides.as_ref(),
                    &mut cx.tx,
                    node,
                    fallback_pal.as_ref(),
                    overrides.as_ref(),
                ) {
                    super::super::resync_scroll_if_attached(cx, node, had_scroll);
                    next_overrides = overrides;
                    applied = true;
                }
            }
            Some(ref old_other) => {
                let decoded_next = next.to_typed_style(fallback_pal.as_ref());
                old_other.clear_diff_against_typed(
                    Some(&decoded_next),
                    &mut cx.tx,
                    node,
                    overrides.as_ref(),
                );
                next.apply_to_tx_with_palette(
                    &mut cx.tx,
                    node,
                    fallback_pal.as_ref(),
                    overrides.as_ref(),
                );
                super::super::resync_scroll_if_attached(cx, node, had_scroll);
                next_overrides = overrides;
                applied = true;
            }
        }
    });
    if applied {
        *prev = Some(AppliedClass::Const(next));
        *prev_overrides = next_overrides;
    }
}

fn apply_dynamic_packed(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    next: Arc<PackedStyle>,
    prev: &mut Option<AppliedClass>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    let mut applied = false;
    let mut next_overrides = None;
    let _ = with_mount_cx(payload, |cx| {
        if !cx.tx.store().is_live(node) {
            return;
        }
        let overrides = cx.style_overrides(node).copied();
        if overrides == *prev_overrides
            && let Some(AppliedClass::Packed(ref old_arc)) = *prev
            && Arc::ptr_eq(old_arc, &next)
        {
            return;
        }
        let had_scroll = cx.tx.store().has::<nativeview_tables::tables::Scroll>(node);
        if prev.is_none() && overrides.is_none() && next.is_pure_patch() {
            next.apply_to_tx(&mut cx.tx, node);
            super::super::resync_scroll_if_attached(cx, node, had_scroll);
            next_overrides = overrides;
            applied = true;
            return;
        }
        if let Some(ref old) = *prev {
            old.clear_diff_against_typed(Some(next.style()), &mut cx.tx, node, overrides.as_ref());
        }
        next.style().apply_to_tx_with_prev_and_overrides(
            prev.as_ref().and_then(AppliedClass::as_style),
            prev_overrides.as_ref(),
            &mut cx.tx,
            node,
            overrides.as_ref(),
        );
        super::super::resync_scroll_if_attached(cx, node, had_scroll);
        next_overrides = overrides;
        applied = true;
    });
    if applied {
        *prev = Some(AppliedClass::Packed(next));
        *prev_overrides = next_overrides;
    }
}

pub(super) fn apply_dynamic_typed(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    next: &TypedStyle,
    prev: &mut Option<AppliedClass>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    let mut applied = false;
    let mut next_overrides = None;
    let _ = with_mount_cx(payload, |cx| {
        if !cx.tx.store().is_live(node) {
            return;
        }
        let had_scroll = cx.tx.store().has::<nativeview_tables::tables::Scroll>(node);
        let overrides = cx.style_overrides(node).copied();
        if let Some(ref old) = *prev {
            old.clear_diff_against_typed(Some(next), &mut cx.tx, node, overrides.as_ref());
        }
        next.apply_to_tx_with_prev_and_overrides(
            prev.as_ref().and_then(AppliedClass::as_style),
            prev_overrides.as_ref(),
            &mut cx.tx,
            node,
            overrides.as_ref(),
        );
        super::super::resync_scroll_if_attached(cx, node, had_scroll);
        next_overrides = overrides;
        applied = true;
    });
    if applied {
        match prev {
            Some(AppliedClass::Typed(boxed)) => (**boxed).clone_from(next),
            slot => *slot = Some(AppliedClass::Typed(Box::new(next.clone()))),
        }
        *prev_overrides = next_overrides;
    }
}
