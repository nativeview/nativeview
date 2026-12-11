//! First-class `.class(...)`, `.group()`, `.is_group(...)`, and `.data_slot(...)` builders and
//! zero-closure / theme-cached [`StyleSpec`] mounting for [`Node`], [`LeafNode`], and [`TextView`].

use std::sync::Arc;

use nativeview_reactive::{create_effect_with_payload_in_scope, try_use_context, untrack, ScopeId};
use nativeview_store::NodeId;
use nativeview_style::{PackedStyle, StyleOverrideMask, StyleSpec, TypedStyle};
use nativeview_tables::tables::Interaction;

use crate::context::{with_mount_cx, MountCx};
use crate::prop::{IntoOptTextProp, IntoProp, IntoStyleSpecProp, OptProp, Prop};
use crate::theme::{
    ambient_theme_values, fallback_style_cache, resolve_env_for_scope, ThemeScope,
};

use super::fast_ops::{
    apply_fast_batch_cx, flush_reactive_fast_batch, FastOp, ReactiveFastBatch,
};
use super::{
    apply_reactive_style_cx, apply_reactive_style_opt, ElementCore, ElementStyle, LeafNode, Node,
    TextView,
};

enum AppliedClass {
    Packed(Arc<PackedStyle>),
    Typed(Box<TypedStyle>),
}

impl AppliedClass {
    #[inline]
    fn as_style(&self) -> &TypedStyle {
        match self {
            Self::Packed(p) => p.style(),
            Self::Typed(s) => s,
        }
    }
}

impl ElementCore {
    /// Attaches or merges a static or reactive [`StyleSpec`] onto this node's `.class(...)` slot.
    ///
    /// Multiple `.class(...)` calls compose left-to-right via O(1) bitmask merge (last-writer-wins).
    #[inline]
    pub(crate) fn set_class<M>(&mut self, spec: impl IntoStyleSpecProp<M>) {
        let next = spec.into_style_spec_prop();
        self.class = match self.class.take() {
            None => Some(next),
            Some(Prop::Static(a)) => match next {
                Prop::Static(b) => Some(Prop::Static(a.merge(b))),
                reactive_b => Some(Prop::Derived(Box::new(move || {
                    a.clone().merge(reactive_b.get())
                }))),
            },
            Some(reactive_a) => match next {
                Prop::Static(b) => Some(Prop::Derived(Box::new(move || {
                    reactive_a.get().merge(b.clone())
                }))),
                reactive_b => Some(Prop::Derived(Box::new(move || {
                    reactive_a.get().merge(reactive_b.get())
                }))),
            },
        };
    }

    /// Applies `.class(...)` and `.style(...)` together with full `StyleOverrideMask` respect:
    /// `.style(...)` merges on top of `.class(...)` (last-writer-wins), and standalone fast-lane
    /// modifiers override both via [`StyleOverrideMask`].
    pub(crate) fn mount_class_and_style(
        class: Option<Prop<StyleSpec>>,
        style: ElementStyle,
        reactive_batch: &mut ReactiveFastBatch,
        cx: &mut MountCx<'_>,
        node: NodeId,
        scope: ScopeId,
    ) {
        let class = match class {
            None | Some(Prop::Static(StyleSpec::Empty)) => None,
            other => other,
        };

        let Some(class_prop) = class else {
            mount_style_only(style, reactive_batch, cx, node, scope);
            return;
        };

        let has_style = !matches!(
            style,
            ElementStyle::None | ElementStyle::Optional(OptProp::Static(None))
        );

        flush_reactive_fast_batch(reactive_batch, node, scope);

        if !has_style {
            mount_class_only(class_prop, cx, node, scope);
            return;
        }

        // Both `.class(...)` and `.style(...)` are set.
        match (class_prop, style) {
            (Prop::Static(spec), ElementStyle::Required(Prop::Static(overlay)))
            | (Prop::Static(spec), ElementStyle::Optional(OptProp::Static(Some(overlay))))
                if !spec.is_theme_dependent() =>
            {
                let mut merged = spec.into_static_owned();
                merged.merge(&overlay);
                let overrides = cx.style_overrides(node).copied();
                merged.apply_to_tx_with_prev(None, &mut cx.tx, node, overrides.as_ref());
            }
            (class_prop, style_slot) => {
                mount_combined_reactive(class_prop, style_slot, node, scope);
            }
        }
    }
}

fn mount_style_only(
    style: ElementStyle,
    reactive_batch: &mut ReactiveFastBatch,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    match style {
        ElementStyle::None | ElementStyle::Optional(OptProp::Static(None)) => {}
        ElementStyle::Required(Prop::Static(style))
        | ElementStyle::Optional(OptProp::Static(Some(style))) => {
            let overrides = cx.style_overrides(node).copied();
            style.apply_to_tx_with_prev(None, &mut cx.tx, node, overrides.as_ref());
        }
        ElementStyle::Required(reactive_style) => {
            let mut prev: Option<TypedStyle> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            if reactive_batch.is_empty() {
                create_effect_with_payload_in_scope(scope, move |payload| {
                    reactive_style.with(|next| {
                        apply_reactive_style_opt(
                            payload,
                            node,
                            Some(next),
                            &mut prev,
                            &mut prev_overrides,
                        );
                    });
                });
            } else {
                let fast_ops = core::mem::take(reactive_batch);
                create_effect_with_payload_in_scope(scope, move |payload| {
                    let _ = with_mount_cx(payload, |cx| {
                        if !cx.tx.store().is_live(node) {
                            return;
                        }
                        apply_fast_batch_cx(&fast_ops, cx, node);
                        reactive_style.with(|next| {
                            apply_reactive_style_cx(
                                cx,
                                node,
                                Some(next),
                                &mut prev,
                                &mut prev_overrides,
                            );
                        });
                    });
                });
            }
        }
        ElementStyle::Optional(reactive_style) => {
            let mut prev: Option<TypedStyle> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            if reactive_batch.is_empty() {
                create_effect_with_payload_in_scope(scope, move |payload| {
                    reactive_style.with(|next| {
                        apply_reactive_style_opt(
                            payload,
                            node,
                            next,
                            &mut prev,
                            &mut prev_overrides,
                        );
                    });
                });
            } else {
                let fast_ops = core::mem::take(reactive_batch);
                create_effect_with_payload_in_scope(scope, move |payload| {
                    let _ = with_mount_cx(payload, |cx| {
                        if !cx.tx.store().is_live(node) {
                            return;
                        }
                        apply_fast_batch_cx(&fast_ops, cx, node);
                        reactive_style.with(|next| {
                            apply_reactive_style_cx(cx, node, next, &mut prev, &mut prev_overrides);
                        });
                    });
                });
            }
        }
    }
}

fn mount_class_only(class_prop: Prop<StyleSpec>, cx: &mut MountCx<'_>, node: NodeId, scope: ScopeId) {
    match class_prop {
        // Zero-closure fast path: static non-themed spec applied once during mount with zero
        // reactive effect subscription and zero ThemeStyleCache lookup.
        Prop::Static(spec) if !spec.is_theme_dependent() => {
            let overrides = cx.style_overrides(node).copied();
            apply_static_spec(&spec, &mut cx.tx, node, overrides.as_ref());
        }
        // Dynamically composed theme/env closure: apply directly as TypedStyle without borrowing
        // ThemeStyleCache or baking unused PackedStyle patches on every update.
        Prop::Static(StyleSpec::Dynamic(f)) => {
            let theme_scope = try_use_context::<ThemeScope>();
            let mut prev: Option<AppliedClass> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            create_effect_with_payload_in_scope(scope, move |payload| {
                let env = resolve_env_for_scope(theme_scope.as_ref());
                let resolved = if let Some(ref ts) = theme_scope {
                    ts.with_theme(|theme| f(theme, &env))
                } else {
                    let theme = ambient_theme_values();
                    f(&theme, &env)
                };
                apply_dynamic_typed(payload, node, &resolved, &mut prev, &mut prev_overrides);
            });
        }
        // Store-native pure semantic-color fast path: inside a `ScopedTheme`, resolve once at mount
        // (binding `SemanticColorBindings` into `NodeStore::tokens`) with ZERO per-node reactive
        // effects; subsequent theme flips update the store palette in O(1).
        Prop::Static(spec) if spec.is_pure_semantic() => {
            let theme_scope = try_use_context::<ThemeScope>();
            if let Some(ref ts) = theme_scope
                && ts.palette_id().is_some()
            {
                let next = untrack(|| resolve_themed_spec_packed(&spec, Some(ts)));
                let overrides = cx.style_overrides(node).copied();
                next.apply_to_tx_with_prev(None, &mut cx.tx, node, overrides.as_ref());
            } else {
                let mut prev: Option<Arc<PackedStyle>> = None;
                let mut prev_overrides: Option<StyleOverrideMask> = None;
                create_effect_with_payload_in_scope(scope, move |payload| {
                    let next = resolve_themed_spec_packed(&spec, theme_scope.as_ref());
                    apply_packed_effect(payload, node, next, &mut prev, &mut prev_overrides);
                });
            }
        }
        // Cached themed fast path: one lightweight effect subscribed to the lexical ThemeScope,
        // resolving through ThemeStyleCache to Arc<PackedStyle> with O(1) Arc::ptr_eq skip.
        Prop::Static(spec) => {
            let theme_scope = try_use_context::<ThemeScope>();
            let mut prev: Option<Arc<PackedStyle>> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            create_effect_with_payload_in_scope(scope, move |payload| {
                let next = resolve_themed_spec_packed(&spec, theme_scope.as_ref());
                apply_packed_effect(payload, node, next, &mut prev, &mut prev_overrides);
            });
        }
        // Reactive class closure/signal path.
        reactive_class => {
            let theme_scope = try_use_context::<ThemeScope>();
            let mut prev: Option<AppliedClass> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            create_effect_with_payload_in_scope(scope, move |payload| {
                reactive_class.with(|spec| {
                    apply_dynamic_spec_effect(
                        payload,
                        node,
                        spec,
                        theme_scope.as_ref(),
                        &mut prev,
                        &mut prev_overrides,
                    );
                });
            });
        }
    }
}

fn mount_combined_reactive(
    class_prop: Prop<StyleSpec>,
    style_slot: ElementStyle,
    node: NodeId,
    scope: ScopeId,
) {
    let theme_scope = try_use_context::<ThemeScope>();
    let mut prev: Option<TypedStyle> = None;
    let mut prev_overrides: Option<StyleOverrideMask> = None;
    create_effect_with_payload_in_scope(scope, move |payload| {
        let mut base = class_prop.with(|spec| resolve_spec_typed(spec, theme_scope.as_ref()));
        match &style_slot {
            ElementStyle::None => {}
            ElementStyle::Required(prop) => prop.with(|overlay| {
                base.merge(overlay);
            }),
            ElementStyle::Optional(prop) => prop.with(|overlay| {
                if let Some(ov) = overlay {
                    base.merge(ov);
                }
            }),
        }
        apply_reactive_style_opt(payload, node, Some(&base), &mut prev, &mut prev_overrides);
    });
}

#[inline]
fn apply_static_spec(
    spec: &StyleSpec,
    tx: &mut nativeview_store::Transaction<'_>,
    node: NodeId,
    overrides: Option<&StyleOverrideMask>,
) {
    match spec {
        StyleSpec::Empty => {}
        StyleSpec::Packed(packed) => {
            if overrides.is_none() && packed.is_pure_patch() {
                packed.apply_to_tx(tx, node);
            } else {
                packed
                    .style()
                    .apply_to_tx_with_prev(None, tx, node, overrides);
            }
        }
        StyleSpec::Static(ts) => {
            ts.apply_to_tx_with_prev(None, tx, node, overrides);
        }
        StyleSpec::Owned(ts) => {
            ts.apply_to_tx_with_prev(None, tx, node, overrides);
        }
        StyleSpec::Themed { .. } | StyleSpec::Semantic { .. } | StyleSpec::Dynamic(_) => {}
    }
}

fn resolve_themed_spec_packed(
    spec: &StyleSpec,
    theme_scope: Option<&ThemeScope>,
) -> Arc<PackedStyle> {
    let env = resolve_env_for_scope(theme_scope);
    if let Some(ts) = theme_scope {
        ts.with_theme(|theme| {
            let cache = ts.cache().borrow();
            spec.resolve_cached(&cache, theme, &env)
        })
    } else {
        let theme = ambient_theme_values();
        let cache_rc = fallback_style_cache();
        let cache = cache_rc.borrow();
        spec.resolve_cached(&cache, &theme, &env)
    }
}

fn resolve_spec_typed(spec: &StyleSpec, theme_scope: Option<&ThemeScope>) -> TypedStyle {
    match spec {
        StyleSpec::Empty => TypedStyle::new(),
        StyleSpec::Static(s) => (*s).clone(),
        StyleSpec::Owned(s) => (**s).clone(),
        StyleSpec::Packed(p) => p.style().clone(),
        StyleSpec::Themed { .. } | StyleSpec::Semantic { .. } => {
            resolve_themed_spec_packed(spec, theme_scope).style().clone()
        }
        StyleSpec::Dynamic(f) => {
            let env = resolve_env_for_scope(theme_scope);
            if let Some(ts) = theme_scope {
                ts.with_theme(|theme| f(theme, &env))
            } else {
                let theme = ambient_theme_values();
                f(&theme, &env)
            }
        }
    }
}

fn apply_packed_effect(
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
        let overrides = cx.style_overrides(node).copied();
        if overrides == *prev_overrides {
            if PackedStyle::apply_arc_with_prev(
                &next,
                prev.as_ref(),
                &mut cx.tx,
                node,
                overrides.as_ref(),
            ) {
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
            next_overrides = overrides;
            applied = true;
        }
    });
    if applied {
        *prev = Some(next);
        *prev_overrides = next_overrides;
    }
}

fn apply_dynamic_spec_effect(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    spec: &StyleSpec,
    theme_scope: Option<&ThemeScope>,
    prev: &mut Option<AppliedClass>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    match spec {
        StyleSpec::Packed(p) => {
            apply_dynamic_packed(payload, node, Arc::clone(p), prev, prev_overrides);
        }
        StyleSpec::Themed { .. } | StyleSpec::Semantic { .. } => {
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
                    old.as_style()
                        .clear_diff_from(None, &mut cx.tx, node, overrides.as_ref());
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
        if prev.is_none() && overrides.is_none() && next.is_pure_patch() {
            next.apply_to_tx(&mut cx.tx, node);
            next_overrides = overrides;
            applied = true;
            return;
        }
        if let Some(ref old) = *prev {
            old.as_style()
                .clear_diff_from(Some(next.style()), &mut cx.tx, node, overrides.as_ref());
        }
        next.style().apply_to_tx_with_prev_and_overrides(
            prev.as_ref().map(AppliedClass::as_style),
            prev_overrides.as_ref(),
            &mut cx.tx,
            node,
            overrides.as_ref(),
        );
        next_overrides = overrides;
        applied = true;
    });
    if applied {
        *prev = Some(AppliedClass::Packed(next));
        *prev_overrides = next_overrides;
    }
}

fn apply_dynamic_typed(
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
        let overrides = cx.style_overrides(node).copied();
        if let Some(ref old) = *prev {
            old.as_style()
                .clear_diff_from(Some(next), &mut cx.tx, node, overrides.as_ref());
        }
        next.apply_to_tx_with_prev_and_overrides(
            prev.as_ref().map(AppliedClass::as_style),
            prev_overrides.as_ref(),
            &mut cx.tx,
            node,
            overrides.as_ref(),
        );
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

macro_rules! impl_class_builders {
    ($Ty:ty) => {
        impl $Ty {
            /// Applies a static, composed, themed, or reactive [`StyleSpec`] to this node.
            ///
            /// Accepts `StyleSpec` (including `tw!(...)`), `TypedStyle`, `PackedStyle`,
            /// `StyleList`, tuples up to 6 items, `Option`, reactive handles, and `Fn() -> S`
            /// closures. Static non-themed specs apply once at mount with zero effects; themed
            /// specs resolve once per `(id, theme.epoch, env.env_hash())` through the nearest
            /// [`ScopedTheme`](crate::ScopedTheme)'s [`ThemeStyleCache`](nativeview_style::ThemeStyleCache).
            ///
            /// Composes cleanly with `.style(...)` (`.style(...)` merges on top of `.class(...)`)
            /// and standalone fast-lane overrides (`.bg(...)`, `.opacity(...)`, etc.).
            #[inline]
            pub fn class<M>(mut self, spec: impl IntoStyleSpecProp<M>) -> Self {
                self.core.set_class(spec);
                self
            }

            /// Sets the node's diagnostic slot name (`DebugId::slot`, emitted as `data-slot` on
            /// Web DOM and exposed to inspectors). Alias for [`Self::slot`].
            #[inline]
            pub fn data_slot<M>(self, slot: impl IntoOptTextProp<M>) -> Self {
                self.slot(slot)
            }
        }
    };
}

impl_class_builders!(Node);
impl_class_builders!(LeafNode);
impl_class_builders!(TextView);

impl Node {
    /// Marks this container as a `group` ancestor (`Interaction::is_group = true`) so descendants
    /// with `group-hover:`, `group-focus:`, `group-active:`, `group-open:`, or `group-disabled:`
    /// state rules react to this node's interaction state with zero re-renders.
    #[inline]
    pub fn group(mut self) -> Self {
        self.core.override_mask.mark_is_group();
        self.core
            .push_fast(FastOp::Bool(Prop::Static(true), |tx, n, v| {
                tx.edit::<Interaction>(n).is_group(v);
            }));
        self
    }

    /// Sets whether this container acts as a `group` ancestor (`Interaction::is_group`), accepting
    /// static or reactive booleans (usable in `view! { Node(is_group: true) { ... } }`).
    #[inline]
    pub fn is_group<M>(mut self, enabled: impl IntoProp<bool, M>) -> Self {
        self.core.override_mask.mark_is_group();
        self.core
            .push_fast(FastOp::Bool(enabled.into_prop(), |tx, n, v| {
                tx.edit::<Interaction>(n).is_group(v);
            }));
        self
    }
}
