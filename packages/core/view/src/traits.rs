//! Thin [`View`] wrappers over [`nativeview_interop::traits::reactive::ReactiveTraitStore`]:
//! [`TraitProvider`], [`TraitScope`], [`TraitValueScope`], [`TraitSwitch`], and [`PlatformOnly`].

use core::marker::PhantomData;
use core::panic::Location;

use nativeview_interop::traits::reactive::{
    ReactiveTraitStore, TraitScopeContext, provide_root_trait_store_in_scope, use_trait,
};
use nativeview_interop::traits::{HostToolkit, PlatformOs, TraitKey, TraitOverrides};
use nativeview_reactive::{
    LocalSignal, ScopeId, create_child_scope, create_child_scope_at, create_effect_in_scope,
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
        let parent = create_child_scope_at(current_scope_id(), self.place);
        let Some((parent, scope)) = parent.and_then(|parent| Some((parent, create_child_scope(parent)?))) else {
            return;
        };
        override_traits_in_scope(parent, scope, self.overrides);
        in_scope(scope, || {
            self.children.mount(cx, target);
        });
    }
}

/// What [`TraitScope`] does, for a `scope` that is there already and is a child of `parent`.
///
/// `overrides` runs in `parent`, where its own values are not. So it can follow what is around it, for example
/// `use_trait::<SafeAreaInsets>().consuming(edges)` when people turn the device.
pub fn override_traits_in_scope<M>(parent: ScopeId, scope: ScopeId, overrides: impl IntoProp<TraitOverrides, M>) {
    let around = in_scope(parent, try_use_context::<TraitScopeContext>).unwrap_or_default();
    let layer = match overrides.into_prop() {
        Prop::Static(overrides) => LocalSignal::new_in_scope(parent, overrides),
        overrides => {
            let first = in_scope(parent, || nativeview_reactive::untrack(|| overrides.get()));
            let layer = LocalSignal::new_in_scope(parent, first);
            create_effect_in_scope(parent, move || {
                let next = overrides.get();
                if layer.with_untracked(|last| *last != next) {
                    let _ = layer.try_set(next);
                }
            });
            layer
        }
    };
    provide_context_in_scope(scope, around.with_layer(layer));
    provide_ambient_style_env_in_scope(scope);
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

/// Returns `true` when rendering for a browser DOM: on `wasm32` targets, under an active
/// [`nativeview_style::scoped_runtime_platform_kind`] Web SSR guard, or inside a reactive tree
/// whose [`TraitStore`](nativeview_interop::traits::TraitStore) provides [`HostToolkit::WebDom`].
///
/// Use this single helper wherever a component emits browser-specific DOM structure (`<details>`,
/// `role="row"` wrappers, sticky scroll-edge layers) so native Web SSR and `wasm32` hydration stay
/// structurally identical without diverging on style-only Web previews.
#[inline]
pub fn is_web_dom_host() -> bool {
    nativeview_style::PlatformKind::runtime().is_web()
        || nativeview_reactive::untrack(|| use_trait::<HostToolkit>() == HostToolkit::WebDom)
}

#[cfg(test)]
mod web_dom_host_tests {
    use core::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_interop::traits::{HostToolkit, ReactiveTraitStore, TraitStore};
    use nativeview_style::{PlatformKind, StyleEnv, ThemeValues, scoped_runtime_platform_kind};

    use super::{TraitProvider, is_web_dom_host};
    use crate::{ReactiveSurface, ScopedTheme, ViewFn};

    fn eval_with(toolkit: HostToolkit, style_platform: PlatformKind) -> bool {
        let mut raw = TraitStore::new();
        raw.set::<HostToolkit>(toolkit);
        let traits = ReactiveTraitStore::new_root(raw);
        let seen = Rc::new(Cell::new(false));
        let seen_mount = Rc::clone(&seen);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let seen_inner = Rc::clone(&seen_mount);
            TraitProvider::new(
                traits,
                ScopedTheme::new(ThemeValues::light())
                    .env(StyleEnv {
                        platform: style_platform,
                        ..StyleEnv::default()
                    })
                    .children(ViewFn::new(move |_cx, _target| {
                        seen_inner.set(is_web_dom_host());
                    })),
            )
        });
        let _ = surface.render_nv02_slice(FrameId(1));
        seen.get()
    }

    #[test]
    fn is_web_dom_host_matches_web_dom_and_ssr_guard_only() {
        {
            let _native = scoped_runtime_platform_kind(PlatformKind::Macos);
            assert!(
                eval_with(HostToolkit::WebDom, PlatformKind::Macos),
                "HostToolkit::WebDom must be recognized during native Web SSR"
            );
            assert!(
                !eval_with(HostToolkit::Skia, PlatformKind::Web),
                "style-only Web preview on Skia must not emit Web-DOM structural wrappers"
            );
        }
        let _guard = scoped_runtime_platform_kind(PlatformKind::Web);
        assert!(
            is_web_dom_host(),
            "scoped_runtime_platform_kind(Web) SSR guard must enable Web-DOM host detection"
        );
    }
}
