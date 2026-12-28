//! Thin [`View`] wrappers over [`nativeview_interop::traits::reactive::ReactiveTraitStore`]:
//! [`TraitProvider`], [`TraitScope`], [`TraitValueScope`], [`TraitSwitch`], and [`PlatformOnly`].

use core::marker::PhantomData;
use core::panic::Location;

use nativeview_interop::traits::reactive::{
    ReactiveTraitStore, TraitScopeContext, provide_root_trait_store_in_scope, use_trait,
};
use nativeview_interop::traits::{HostToolkit, PlatformOs, TraitKey, TraitOverrides};
use nativeview_reactive::{
    LocalSignal, create_child_scope, create_child_scope_at, create_effect_in_scope,
    current_scope_id, in_scope, provide_context_in_scope, try_use_context,
};

use crate::context::{ChildTarget, MountCx};
use crate::control::{Match, Show};
use crate::prop::{IntoProp, Prop};
use crate::theme::provide_ambient_style_env_in_scope;
use crate::view::{AnyView, ChildrenFn, View};

/// Provides a root [`ReactiveTraitStore`] to its descendant subtree.
pub struct TraitProvider<V> {
    store: ReactiveTraitStore,
    children: V,
    place: &'static Location<'static>,
}

impl<V: View> TraitProvider<V> {
    /// Creates a [`TraitProvider`] exposing `store` to `children`.
    #[track_caller]
    #[inline]
    pub fn new(store: ReactiveTraitStore, children: V) -> Self {
        Self {
            store,
            children,
            place: Location::caller(),
        }
    }
}

impl<V: View> View for TraitProvider<V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = create_child_scope_at(current_scope_id(), self.place) else {
            return;
        };
        provide_root_trait_store_in_scope(scope, self.store);
        provide_ambient_style_env_in_scope(scope);
        in_scope(scope, || {
            self.children.mount(cx, target);
        });
    }
}

/// Overrides one or more [`TraitKey`]s for its descendant subtree without mutating parent or
/// sibling scopes (SwiftUI `.environment` / Compose `CompositionLocalProvider`).
pub struct TraitScope<V> {
    overrides: Prop<TraitOverrides>,
    children: V,
    place: &'static Location<'static>,
}

impl<V: View> TraitScope<V> {
    /// Creates a [`TraitScope`] applying static or reactive `overrides` around `children`.
    #[track_caller]
    #[inline]
    pub fn new<M>(overrides: impl IntoProp<TraitOverrides, M>, children: V) -> Self {
        Self {
            overrides: overrides.into_prop(),
            children,
            place: Location::caller(),
        }
    }
}

impl<V: View> View for TraitScope<V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_ctx = try_use_context::<TraitScopeContext>().unwrap_or_default();
        // Run the reactive override computation inside `effect_scope` (which still sees `parent_ctx`,
        // NEVER its own `layer_sig`), then mount `children` in a child scope carrying the pushed layer.
        // That way derived overrides like `use_trait::<SafeAreaInsets>().consuming(edges)` re-evaluate
        // cleanly against parent changes (e.g., device rotation) without reading their own layer.
        let Some(effect_scope) = create_child_scope_at(current_scope_id(), self.place) else {
            return;
        };
        let layer_sig = match self.overrides {
            Prop::Static(ov) => LocalSignal::new_in_scope(effect_scope, ov),
            reactive_ov => {
                let initial = in_scope(effect_scope, || {
                    nativeview_reactive::untrack(|| reactive_ov.get())
                });
                let sig = LocalSignal::new_in_scope(effect_scope, initial);
                create_effect_in_scope(effect_scope, move || {
                    let next = reactive_ov.get();
                    if sig.with_untracked(|cur| *cur != next) {
                        let _ = sig.try_set(next);
                    }
                });
                sig
            }
        };
        let Some(child_scope) = create_child_scope(effect_scope) else {
            return;
        };
        provide_context_in_scope(child_scope, parent_ctx.with_layer(layer_sig));
        provide_ambient_style_env_in_scope(child_scope);
        in_scope(child_scope, || {
            self.children.mount(cx, target);
        });
    }
}

/// Single-key convenience wrapper over [`TraitScope`] overriding trait `K` for `children`.
pub struct TraitValueScope<K: TraitKey, V> {
    value: Prop<K::Value>,
    children: V,
    place: &'static Location<'static>,
    _marker: PhantomData<K>,
}

impl<K: TraitKey, V: View> TraitValueScope<K, V> {
    /// Creates a [`TraitValueScope`] overriding trait `K` with `value` for `children`.
    #[track_caller]
    #[inline]
    pub fn new<M>(value: impl IntoProp<K::Value, M>, children: V) -> Self {
        Self {
            value: value.into_prop(),
            children,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }
}

impl<K: TraitKey, V: View> View for TraitValueScope<K, V>
where
    K::Value: Clone,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let overrides = match self.value {
            Prop::Static(v) => Prop::Static(TraitOverrides::single::<K>(v)),
            reactive_val => Prop::Derived(Box::new(move || {
                TraitOverrides::single::<K>(reactive_val.get())
            })),
        };
        TraitScope {
            overrides,
            children: self.children,
            place: self.place,
        }
        .mount(cx, target);
    }
}

/// Selects and mounts the first branch matching `use_trait::<K>()`, falling back to `fallback`.
pub struct TraitSwitch<K: TraitKey> {
    cases: Vec<(K::Value, ChildrenFn)>,
    fallback: Option<ChildrenFn>,
    place: &'static Location<'static>,
}

impl<K: TraitKey> TraitSwitch<K> {
    /// Creates a [`TraitSwitch`] matching `use_trait::<K>()` against `cases` with optional `fallback`.
    #[track_caller]
    #[inline]
    pub fn new(cases: Vec<(K::Value, ChildrenFn)>, fallback: Option<ChildrenFn>) -> Self {
        Self {
            cases,
            fallback,
            place: Location::caller(),
        }
    }
}

impl<K: TraitKey> View for TraitSwitch<K>
where
    K::Value: Clone + PartialEq,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let cases = self.cases;
        let fallback = self.fallback;
        Match::new(
            move || use_trait::<K>(),
            move |current| {
                for (expected, render) in &cases {
                    if expected == current {
                        return render.call();
                    }
                }
                fallback
                    .as_ref()
                    .map_or_else(AnyView::empty, ChildrenFn::call)
            },
        )
        .with_place(self.place)
        .mount(cx, target);
    }
}

/// Renders `children` only when active [`PlatformOs`] and/or [`HostToolkit`] match; otherwise
/// renders optional `fallback`.
pub struct PlatformOnly {
    os: Option<PlatformOs>,
    toolkit: Option<HostToolkit>,
    children: ChildrenFn,
    fallback: Option<ChildrenFn>,
    place: &'static Location<'static>,
}

impl PlatformOnly {
    /// Creates a [`PlatformOnly`] guard matching optional `os` and `toolkit` criteria.
    #[track_caller]
    #[inline]
    pub fn new(
        os: Option<PlatformOs>,
        toolkit: Option<HostToolkit>,
        children: ChildrenFn,
        fallback: Option<ChildrenFn>,
    ) -> Self {
        Self {
            os,
            toolkit,
            children,
            fallback,
            place: Location::caller(),
        }
    }
}

impl View for PlatformOnly {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let os = self.os;
        let toolkit = self.toolkit;
        let children = self.children;
        let fallback = self.fallback;
        Show::new(
            move || {
                let os_ok = os.is_none_or(|expected| use_trait::<PlatformOs>() == expected);
                let tk_ok = toolkit.is_none_or(|expected| use_trait::<HostToolkit>() == expected);
                os_ok && tk_ok
            },
            move || children.call(),
        )
        .with_place(self.place)
        .fallback(move || {
            fallback
                .as_ref()
                .map_or_else(AnyView::empty, ChildrenFn::call)
        })
        .mount(cx, target);
    }
}
