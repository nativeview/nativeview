//! First-class `.class(...)`, `.group()`, `.is_group(...)`, and `.data_slot(...)` builders and
//! zero-closure / theme-cached / AOT [`StyleSpec`] mounting for [`Node`], [`LeafNode`], and [`TextView`].

mod dynamic;

use std::sync::Arc;

use crate::origins;
use nativeview_reactive::{create_effect_with_payload_in_scope, try_use_context, untrack, ScopeId};
use nativeview_abi::{ColorRgba, SEMANTIC_COLOR_COUNT};
use nativeview_store::NodeId;
use nativeview_style::{ConstPackedStyle, PackedStyle, StyleOverrideMask, StyleSpec, TypedStyle};
use nativeview_tables::tables::Interaction;

use crate::context::MountCx;
use crate::prop::{IntoOptTextProp, IntoProp, IntoStyleSpecProp, OptProp, Prop};
use crate::theme::{ambient_theme_values, style_cache, with_theme_and_env, ThemeScope};

use self::dynamic::{apply_dynamic_spec_effect, apply_packed_effect, AppliedClass};
use super::fast_ops::FastOp;
use super::{
    apply_reactive_style_opt, mount_once, mount_style_only, mount_typed_once, ElementCore, ElementStyle, ErasedClass, LeafNode,
    Node, TextView,
};

#[origins(callers)]
impl ElementCore {
    /// Attaches or merges a static or reactive [`StyleSpec`] onto this node's `.class(...)` slot.
    ///
    /// Multiple `.class(...)` calls compose left-to-right via O(1) bitmask merge (last-writer-wins).
    #[inline(always)]
    pub(crate) fn set_class<M>(&mut self, spec: impl IntoStyleSpecProp<M>) {
        self.set_class_prop(spec.into_style_spec_prop());
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn set_class_prop(&mut self, next: Prop<StyleSpec>) {
        let prev = self.class.take().map(|erased| {
            // SAFETY: `ElementCore::class` is only ever populated here with `Prop<StyleSpec>`.
            unsafe { erased.into_inner::<Prop<StyleSpec>>() }
        });
        let merged = match prev {
            None => next,
            Some(Prop::Static(a)) => match next {
                Prop::Static(b) => Prop::Static(a.merge(b)),
                reactive_b => Prop::Derived(Box::new(move || {
                    a.clone().merge(reactive_b.get())
                })),
            },
            Some(reactive_a) => match next {
                Prop::Static(b) => Prop::Derived(Box::new(move || {
                    reactive_a.get().merge(b.clone())
                })),
                reactive_b => Prop::Derived(Box::new(move || {
                    reactive_a.get().merge(reactive_b.get())
                })),
            },
        };
        self.class = Some(ErasedClass::from_boxed(merged));
        self.style_hook = Some(mount_class_and_style);
    }
}

/// Call-site-registered hook mounted only when `.class(...)` was called on a node.
///
/// Applies `.class(...)` and `.style(...)` together with full `StyleOverrideMask` respect:
/// `.style(...)` merges on top of `.class(...)` (last-writer-wins), and standalone fast-lane
/// modifiers override both via [`StyleOverrideMask`].
fn mount_class_and_style(
    class: Option<ErasedClass>,
    style: ElementStyle,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    let class = class.map(|erased| {
        // SAFETY: `ElementCore::class` is only ever populated by `set_class` with `Prop<StyleSpec>`.
        unsafe { erased.into_inner::<Prop<StyleSpec>>() }
    });
    let class = match class {
        None | Some(Prop::Static(StyleSpec::Empty)) => None,
        other => other,
    };

    let Some(class_prop) = class else {
        mount_style_only(None, style, cx, node, scope);
        return;
    };

    let has_style = !matches!(
        style,
        ElementStyle::None | ElementStyle::Optional(OptProp::Static(None))
    );

    if !has_style {
        mount_class_only(class_prop, cx, node, scope);
        return;
    }

    // Both `.class(...)` and `.style(...)` are set.
    match (class_prop, style) {
        (Prop::Static(spec), ElementStyle::Static(overlay))
        | (Prop::Static(spec), ElementStyle::Required(Prop::Static(overlay)))
        | (Prop::Static(spec), ElementStyle::Optional(OptProp::Static(Some(overlay))))
            if !spec.is_theme_dependent() =>
        {
            let mut merged = spec.into_static_owned();
            merged.merge(&overlay);
            mount_typed_once(cx, node, scope, merged);
        }
        (class_prop, style_slot) => {
            mount_combined_reactive(class_prop, style_slot, node, scope);
        }
    }
}

/// Applies a compile-time `tw!(...)` [`ConstPackedStyle`] directly to `node`, without an effect
/// unless its colors can change.
#[cfg_attr(target_arch = "wasm32", inline(never))]
fn mount_const_packed_style(
    cp: &'static ConstPackedStyle,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    if !cp.has_semantic_colors() {
        mount_const_with_palette(cp, None, cx, node, scope);
    } else {
        mount_const_packed_semantic(cp, cx, node, scope);
    }
}

fn mount_const_with_palette(
    cp: &'static ConstPackedStyle,
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    mount_once(cx, node, scope, StyleSpec::ConstPacked(cp), |_, tx, overrides| {
        cp.apply_to_tx_with_palette(tx, node, palette, overrides);
    });
}

pub(crate) fn mount_class_only(class_prop: Prop<StyleSpec>, cx: &mut MountCx<'_>, node: NodeId, scope: ScopeId) {
    match class_prop {
        // True AOT `ConstPackedStyle`: zero-effect, zero-alloc direct `tx.apply_row_patch` on
        // mount (and palette-bound semantic colors inside `ScopedTheme`).
        Prop::Static(StyleSpec::ConstPacked(cp)) => {
            mount_const_packed_style(cp, cx, node, scope);
        }
        // Zero-closure fast path: static non-themed spec applied once during mount with zero
        // reactive effect subscription and zero ThemeStyleCache lookup.
        Prop::Static(spec) if !spec.is_theme_dependent() => {
            mount_once(cx, node, scope, spec, |spec, tx, overrides| {
                apply_static_spec(spec, tx, node, overrides);
            });
        }
        // Dynamically composed theme/env closure: apply directly as TypedStyle without borrowing
        // ThemeStyleCache or baking unused PackedStyle patches on every update.
        Prop::Static(spec @ StyleSpec::Dynamic(_)) => {
            mount_spec_effect(spec, node, scope, try_use_context::<ThemeScope>());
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
                mount_once(cx, node, scope, spec, |_, tx, overrides| {
                    next.apply_to_tx_with_prev(None, tx, node, overrides);
                });
            } else {
                mount_themed_effect(spec, node, scope, theme_scope);
            }
        }
        // Cached themed fast path: one lightweight effect subscribed to the lexical ThemeScope,
        // resolving through ThemeStyleCache to Arc<PackedStyle> with O(1) Arc::ptr_eq skip.
        Prop::Static(spec) => {
            mount_themed_effect(spec, node, scope, try_use_context::<ThemeScope>());
        }
        // Reactive class closure/signal path.
        reactive_class => {
            let theme_scope = try_use_context::<ThemeScope>();
            let mut prev: Option<AppliedClass> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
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
            #[cfg(feature = "devtools")]
            nativeview_reactive::devtools::bind_effect_node(_eid, node);
        }
    }
}

fn mount_themed_effect(
    spec: StyleSpec,
    node: NodeId,
    scope: ScopeId,
    theme_scope: Option<ThemeScope>,
) {
    let mut prev: Option<Arc<PackedStyle>> = None;
    let mut prev_overrides: Option<StyleOverrideMask> = None;
    create_effect_with_payload_in_scope(scope, move |payload| {
        #[cfg(feature = "origins")]
        let next = crate::origins::edited_now(&spec, theme_scope.as_ref())
            .map(PackedStyle::new_arc)
            .unwrap_or_else(|| resolve_themed_spec_packed(&spec, theme_scope.as_ref()));
        #[cfg(not(feature = "origins"))]
        let next = resolve_themed_spec_packed(&spec, theme_scope.as_ref());
        apply_packed_effect(payload, node, next, &mut prev, &mut prev_overrides);
    });
}

/// Applies `spec` again whenever the theme changes.
fn mount_spec_effect(
    spec: StyleSpec,
    node: NodeId,
    scope: ScopeId,
    theme_scope: Option<ThemeScope>,
) {
    let mut prev: Option<AppliedClass> = None;
    let mut prev_overrides: Option<StyleOverrideMask> = None;
    create_effect_with_payload_in_scope(scope, move |payload| {
        let theme_scope = theme_scope.as_ref();
        apply_dynamic_spec_effect(payload, node, &spec, theme_scope, &mut prev, &mut prev_overrides);
    });
}

fn mount_const_packed_semantic(
    cp: &'static ConstPackedStyle,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    let theme_scope = try_use_context::<ThemeScope>();
    if let Some(ref ts) = theme_scope {
        if let Some(pid) = ts.palette_id() {
            // Check lexical ThemeScope first: on frame 1 of a nested `ScopedTheme`, the scope's
            // anchor is bound to `pid` right after children mount, so passing the inner scope's
            // palette directly ensures frame-1 concrete RGBA matches the nested scope while still
            // registering TokenTable bindings with zero reactive effects.
            let scoped_colors = cx
                .tx
                .store()
                .tokens()
                .palette(pid)
                .map(|p| p.colors)
                .unwrap_or_else(|| untrack(|| ts.with_theme(|t| t.colors)));
            mount_const_with_palette(cp, Some(&scoped_colors), cx, node, scope);
            return;
        }
        mount_spec_effect(StyleSpec::ConstPacked(cp), node, scope, theme_scope);
    } else if cx.tx.store().resolve_node_palette(node).is_some() {
        mount_const_with_palette(cp, None, cx, node, scope);
    } else {
        let theme = ambient_theme_values();
        mount_const_with_palette(cp, Some(&theme.colors), cx, node, scope);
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
            ElementStyle::Static(overlay) => {
                base.merge(overlay);
            }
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
        StyleSpec::ConstPacked(cp) => {
            cp.apply_to_tx_with_palette(tx, node, None, overrides);
        }
        StyleSpec::Packed(packed) => {
            if overrides.is_none() && packed.is_pure_patch() {
                packed.apply_to_tx(tx, node);
            } else {
                packed.style().apply_initial_to_tx(tx, node, overrides);
            }
        }
        StyleSpec::Static(ts) => {
            ts.apply_initial_to_tx(tx, node, overrides);
        }
        StyleSpec::Owned(ts) => {
            ts.apply_initial_to_tx(tx, node, overrides);
        }
        StyleSpec::Themed { .. }
        | StyleSpec::Semantic { .. }
        | StyleSpec::DynamicKeyed(_)
        | StyleSpec::Dynamic(_) => {}
    }
}

pub(super) fn resolve_themed_spec_packed(
    spec: &StyleSpec,
    theme_scope: Option<&ThemeScope>,
) -> Arc<PackedStyle> {
    let cache = style_cache(theme_scope);
    with_theme_and_env(theme_scope, |theme, env| spec.resolve_cached(&cache.borrow(), theme, env))
}

fn resolve_spec_typed(spec: &StyleSpec, theme_scope: Option<&ThemeScope>) -> TypedStyle {
    match spec {
        StyleSpec::Empty => TypedStyle::new(),
        StyleSpec::Static(s) => (*s).clone(),
        StyleSpec::Owned(s) => (**s).clone(),
        StyleSpec::Packed(p) => p.style().clone(),
        StyleSpec::ConstPacked(cp) => {
            if !cp.has_semantic_colors() {
                cp.to_typed_style(None)
            } else if let Some(ts) = theme_scope {
                ts.with_theme(|theme| cp.to_typed_style(Some(&theme.colors)))
            } else {
                let theme = ambient_theme_values();
                cp.to_typed_style(Some(&theme.colors))
            }
        }
        StyleSpec::Themed { .. }
        | StyleSpec::Semantic { .. }
        | StyleSpec::DynamicKeyed(_) => {
            resolve_themed_spec_packed(spec, theme_scope).style().clone()
        }
        StyleSpec::Dynamic(f) => with_theme_and_env(theme_scope, |theme, env| f(theme, env)),
    }
}

macro_rules! impl_class_builders {
    ($Ty:ty) => {
        #[origins(callers)]
        impl $Ty {
            /// Applies a static, composed, themed, or reactive [`StyleSpec`] to this node.
            ///
            /// Accepts `StyleSpec` (including `tw!(...)`), `TypedStyle`, `PackedStyle`,
            /// `&'static ConstPackedStyle`, `StyleList`, tuples up to 6 items, `Option`, reactive
            /// handles, and `Fn() -> S` closures. Static non-themed and pure semantic `ConstPacked`
            /// specs apply once at mount with zero effects and zero heap allocations.
            #[inline(always)]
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

#[origins(callers)]
impl Node {
    /// Marks this container as a `group` ancestor (`Interaction::is_group = true`) so descendants
    /// with `group-hover:`, `group-focus:`, `group-active:`, `group-open:`, or `group-disabled:`
    /// state rules react to this node's interaction state with zero re-renders.
    #[inline]
    pub fn group(mut self) -> Self {
        self.core.override_mask.mark_is_group();
        self.core
            .push_fast(FastOp::static_copy(true, |tx, n, v| {
                tx.edit::<Interaction>(n).is_group(v);
            }));
        self
    }

    /// Sets whether this container acts as a `group` ancestor (`Interaction::is_group`), accepting
    /// static or reactive booleans (usable in `view! { Node(is_group: true) { ... } }`).
    #[inline]
    pub fn is_group<M>(mut self, enabled: impl IntoProp<bool, M>) -> Self {
        self.core.override_mask.mark_is_group();
        self.core.push_fast(enabled.into_fast_op(|tx, n, v| {
            tx.edit::<Interaction>(n).is_group(v);
        }));
        self
    }
}
