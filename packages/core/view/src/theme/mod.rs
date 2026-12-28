//! Scoped reactive theme context ([`ThemeScope`], [`ScopedTheme`]) and token resolution hooks
//! ([`use_theme_values`], [`use_style_env`], [`use_token`], [`use_length_token`],
//! [`use_theme_style_cache`]).
//!
//! [`ScopedTheme`] provides a reactive [`ThemeValues`] table, a bounded per-scope
//! [`ThemeStyleCache`] (`Rc<RefCell<ThemeStyleCache>>`), and an optional [`StyleEnv`] override to
//! its descendant subtree with zero prop drilling. Nested [`ScopedTheme`] components layer partial
//! [`ThemeOverride`]s cleanly on top of the nearest ancestor scope without mutating outer or
//! sibling subtrees.

mod ambient;
mod fingerprint;

use core::panic::Location;
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::TraitScopeContext;
use nativeview_reactive::{
    LocalSignal, ReadSignal, create_child_scope, create_child_scope_at, create_effect_in_scope,
    create_effect_with_payload_in_scope, current_scope_id, in_scope, on_node_cleanup_in_scope,
    provide_context_in_scope, try_use_context, untrack,
};
use nativeview_store::TokenPaletteId;
use nativeview_style::{
    IntoColorExpr, LengthExpr, StyleEnv, ThemeOverride, ThemeStyleCache, ThemeValues,
};

use self::ambient::mount_ambient_theme_signal;
pub(crate) use self::ambient::{
    AmbientStyleEnvMemo, ambient_theme_values, provide_ambient_style_env_in_scope,
    synthesize_ambient_style_env,
};
use self::fingerprint::{
    ThemeEpochLedger, opt_style_env_bits_eq, style_env_bits_eq, theme_values_content_eq,
};

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::prop::{IntoOptProp, IntoProp, OptProp, Prop};
use crate::view::{AnyView, IntoAnyView, View};

thread_local! {
    static FALLBACK_STYLE_CACHE: Rc<RefCell<ThemeStyleCache>> =
        Rc::new(RefCell::new(ThemeStyleCache::new()));
}

#[derive(Clone, Copy)]
enum ScopedEnvSource {
    Always(LocalSignal<StyleEnv>),
    Optional(LocalSignal<Option<StyleEnv>>),
}

impl ScopedEnvSource {
    #[inline]
    fn get(self) -> Option<StyleEnv> {
        match self {
            Self::Always(sig) => Some(sig.get()),
            Self::Optional(sig) => sig.get(),
        }
    }
}

/// Reactive theme context provided by [`ScopedTheme`] to its descendant subtree.
///
/// Cloning is O(1) (`Copy` signal handles + `Rc::clone` on the shared [`ThemeStyleCache`]).
#[derive(Clone)]
pub struct ThemeScope {
    theme: LocalSignal<ThemeValues>,
    cache: Rc<RefCell<ThemeStyleCache>>,
    env: Option<ScopedEnvSource>,
    palette_id: Option<TokenPaletteId>,
}

impl ThemeScope {
    /// Returns the store-native [`TokenPaletteId`] backing this scope, if registered in `NodeStore`.
    #[inline]
    pub fn palette_id(&self) -> Option<TokenPaletteId> {
        self.palette_id
    }
    /// Returns the read-only reactive signal carrying this scope's resolved [`ThemeValues`].
    #[inline]
    pub fn theme_signal(&self) -> ReadSignal<ThemeValues> {
        self.theme.read_only()
    }

    /// Returns the optional read-only reactive signal carrying this scope's unconditional
    /// [`StyleEnv`] override (`None` when this scope inherits ambient traits or uses an optional
    /// reactive override that may evaluate to `None`).
    #[inline]
    pub fn env_signal(&self) -> Option<ReadSignal<StyleEnv>> {
        match self.env {
            Some(ScopedEnvSource::Always(sig)) => Some(sig.read_only()),
            _ => None,
        }
    }

    /// Borrows this scope's shared [`ThemeStyleCache`].
    #[inline]
    pub fn cache(&self) -> &Rc<RefCell<ThemeStyleCache>> {
        &self.cache
    }

    /// Subscribes to this scope's theme signal and clones the current [`ThemeValues`].
    #[track_caller]
    #[inline]
    pub fn theme(&self) -> ThemeValues {
        self.theme.get()
    }

    /// Subscribes to this scope's theme signal and runs `f` with a shared reference without
    /// cloning [`ThemeValues`].
    #[track_caller]
    #[inline]
    pub fn with_theme<R>(&self, f: impl FnOnce(&ThemeValues) -> R) -> R {
        self.theme.with(f)
    }

    /// Subscribes to this scope's optional [`StyleEnv`] override, returning `None` when this
    /// scope inherits ambient environment traits.
    #[track_caller]
    #[inline]
    pub fn env(&self) -> Option<StyleEnv> {
        self.env.and_then(ScopedEnvSource::get)
    }
}

/// Returns the nearest enclosing [`ThemeScope`], if a [`ScopedTheme`] is mounted in an ancestor
/// scope.
#[track_caller]
#[inline]
pub fn use_theme_scope() -> Option<ThemeScope> {
    try_use_context::<ThemeScope>()
}

/// Returns the shared [`ThemeStyleCache`] for the nearest [`ScopedTheme`], falling back to a
/// bounded thread-local cache when called outside any [`ScopedTheme`].
#[track_caller]
#[inline]
pub fn use_theme_style_cache() -> Rc<RefCell<ThemeStyleCache>> {
    if let Some(scope) = try_use_context::<ThemeScope>() {
        Rc::clone(&scope.cache)
    } else {
        fallback_style_cache()
    }
}

/// Subscribes to the nearest [`ScopedTheme`]'s [`ThemeValues`], falling back to the built-in
/// light/dark/high-contrast presets driven by ambient [`ColorScheme`] and [`HighContrast`] traits
/// when no [`ScopedTheme`] is mounted.
#[track_caller]
#[inline]
pub fn use_theme_values() -> ThemeValues {
    if let Some(scope) = try_use_context::<ThemeScope>() {
        scope.theme.get()
    } else {
        ambient_theme_values()
    }
}

/// Reads the active [`StyleEnv`] from the nearest [`ScopedTheme`] `env` override, or synthesizes
/// one reactively from ambient platform, locale/RTL, safe-area, keyboard, DPR, text-scale,
/// density, reduced-motion, and pointer traits.
#[track_caller]
#[inline]
pub fn use_style_env() -> StyleEnv {
    let scope = try_use_context::<ThemeScope>();
    resolve_env_for_scope(scope.as_ref())
}

/// Subscribes to the nearest [`ScopedTheme`] (or ambient theme fallback) and resolves `color`
/// into a concrete [`ColorRgba`] with zero heap allocations.
///
/// Intended as the escape hatch for Canvas, SVG, Charts, and custom shaders that need resolved
/// theme token colors directly in Rust.
#[track_caller]
#[inline]
pub fn use_token(color: impl IntoColorExpr) -> ColorRgba {
    let expr = color.into_color_expr();
    if !expr.is_theme_dependent() {
        return expr.resolve(&ThemeValues::light());
    }
    with_active_theme(|theme| expr.resolve(theme))
}

/// Subscribes to the nearest [`ScopedTheme`] and/or active [`StyleEnv`] (reading only the sources
/// needed by `len`), resolving `len` into logical pixels with zero heap allocations.
#[track_caller]
#[inline]
pub fn use_length_token(len: LengthExpr) -> f32 {
    match len {
        LengthExpr::Px(v) | LengthExpr::Pct(v) => {
            let max = nativeview_abi::num::MAX_STYLE_SCALAR;
            if v.is_finite() {
                v.clamp(-max, max)
            } else {
                0.0
            }
        }
        LengthExpr::SafeArea(edge) => use_style_env().safe_inset(edge),
        LengthExpr::KeyboardBottom => use_style_env().sanitized_keyboard_bottom(),
        LengthExpr::Hairline => use_style_env().hairline_px(),
        LengthExpr::CalcAdd {
            base_safe,
            offset_px,
        } => {
            let env = use_style_env();
            let max = nativeview_abi::num::MAX_STYLE_SCALAR;
            let off = if offset_px.is_finite() {
                offset_px.clamp(-max, max)
            } else {
                0.0
            };
            (env.safe_inset(base_safe) + off).max(0.0)
        }
        LengthExpr::Radius(_) | LengthExpr::Custom { .. } => {
            let env = StyleEnv::default();
            with_active_theme(|theme| len.resolve_px(theme, &env))
        }
        LengthExpr::Rem(_) | LengthExpr::SpaceStep(_) | LengthExpr::TextSize(_) => {
            let env = use_style_env();
            with_active_theme(|theme| len.resolve_px(theme, &env))
        }
    }
}

/// Subtree theme provider supporting full [`ThemeValues`] replacement, partial [`ThemeOverride`]
/// layering on top of the nearest ancestor [`ScopedTheme`], and optional [`StyleEnv`] emulation.
///
/// Works with direct construction (`ScopedTheme::new(theme).children(...)`), builder chaining
/// (`ScopedTheme::builder().override_with(...).env(...).children(...)`), and `view!` syntax
/// (`view! { ScopedTheme(theme: ..., override_with: ..., env: ...) { ... } }`).
pub struct ScopedTheme {
    theme: Option<Prop<ThemeValues>>,
    override_with: OptProp<ThemeOverride>,
    env: OptProp<StyleEnv>,
    theme_id: Option<Cow<'static, str>>,
    children: AnyView,
    place: &'static Location<'static>,
}

impl Default for ScopedTheme {
    #[track_caller]
    #[inline]
    fn default() -> Self {
        Self::builder()
    }
}

impl ScopedTheme {
    /// Creates a [`ScopedTheme`] with an explicit static or reactive [`ThemeValues`] base.
    #[track_caller]
    #[must_use]
    #[inline]
    pub fn new<M>(theme: impl IntoProp<ThemeValues, M>) -> Self {
        Self::builder().theme(theme)
    }

    /// Creates a [`ScopedTheme`] layering a partial [`ThemeOverride`] on top of the nearest
    /// ancestor [`ScopedTheme`] (or ambient theme fallback).
    #[track_caller]
    #[must_use]
    #[inline]
    pub fn with_override<M>(override_with: impl IntoOptProp<ThemeOverride, M>) -> Self {
        Self::builder().override_with(override_with)
    }

    /// Creates a [`ScopedTheme`] overriding only the active [`StyleEnv`] for its subtree.
    #[track_caller]
    #[must_use]
    #[inline]
    pub fn with_env<M>(env: impl IntoOptProp<StyleEnv, M>) -> Self {
        Self::builder().env(env)
    }

    /// Builder entrypoint used by the `view!` macro (`ScopedTheme(...) { ... }`).
    #[track_caller]
    #[must_use]
    #[inline]
    pub fn builder() -> Self {
        Self {
            theme: None,
            override_with: OptProp::default(),
            env: OptProp::default(),
            theme_id: None,
            children: AnyView::empty(),
            place: Location::caller(),
        }
    }

    /// Finalizes [`Self::builder`].
    #[must_use]
    #[inline]
    pub fn build(self) -> Self {
        self
    }

    /// Sets an explicit static or reactive [`ThemeValues`] base for this subtree.
    #[must_use]
    #[inline]
    pub fn theme<M>(mut self, theme: impl IntoProp<ThemeValues, M>) -> Self {
        self.theme = Some(theme.into_prop());
        self
    }

    /// Layers a static or reactive partial [`ThemeOverride`] on top of this scope's base theme
    /// (or nearest parent [`ScopedTheme`] when `.theme(...)` is omitted).
    #[must_use]
    #[inline]
    pub fn override_with<M>(mut self, override_with: impl IntoOptProp<ThemeOverride, M>) -> Self {
        self.override_with = override_with.into_opt_prop();
        self
    }

    /// Overrides the active [`StyleEnv`] for this subtree (useful for cross-platform, RTL, or
    /// safe-area previews and tests).
    #[must_use]
    #[inline]
    pub fn env<M>(mut self, env: impl IntoOptProp<StyleEnv, M>) -> Self {
        self.env = env.into_opt_prop();
        self
    }

    /// Sets an optional sanitized `data-nv-theme` identifier for nested scoped themes on Web.
    #[must_use]
    #[inline]
    pub fn theme_id(mut self, id: impl Into<Cow<'static, str>>) -> Self {
        self.theme_id = Some(id.into());
        self
    }

    /// Sets the child view mounted inside this theme scope.
    #[must_use]
    #[inline]
    #[crate::origins(callers)]
    pub fn children(mut self, children: impl IntoAnyView) -> Self {
        self.children = children.into_any_view();
        self
    }

    /// Ergonomic alias for [`Self::children`] accepting any single [`View`].
    #[must_use]
    #[inline]
    #[crate::origins(callers)]
    pub fn child<V: View + 'static>(self, child: V) -> Self {
        self.children(AnyView::new(child))
    }
}

impl View for ScopedTheme {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = try_use_context::<ThemeScope>();
        let Some(effect_scope) = create_child_scope_at(current_scope_id(), self.place) else {
            return;
        };

        let cache = Rc::new(RefCell::new(ThemeStyleCache::new()));

        let owns_palette = !(self.theme.is_none()
            && matches!(self.override_with, OptProp::Static(None))
            && parent_scope.is_some());
        let is_static_palette = matches!(
            (&self.theme, &self.override_with),
            (Some(Prop::Static(_)), OptProp::Static(_))
        );

        let theme_sig = match (self.theme, self.override_with) {
            // Inherit parent theme directly with zero extra effects when neither theme nor override
            // is specified (e.g. `ScopedTheme(env: ...)`).
            (None, OptProp::Static(None)) => {
                if let Some(ref parent) = parent_scope {
                    parent.theme
                } else {
                    mount_ambient_theme_signal(effect_scope)
                }
            }
            // Fully static base + static optional override: resolve once with zero effects.
            (Some(Prop::Static(base)), OptProp::Static(ov)) => {
                let resolved = match ov {
                    Some(ref o) => base.with_override(o),
                    None => base,
                };
                LocalSignal::new_in_scope(effect_scope, resolved)
            }
            // Reactive base, reactive override, or partial override layered onto a parent scope.
            (theme_opt, override_prop) => {
                let parent_theme = parent_scope.as_ref().map(|p| p.theme);
                let mut initial = in_scope(effect_scope, || {
                    untrack(|| {
                        resolve_scoped_theme(parent_theme, theme_opt.as_ref(), &override_prop)
                    })
                });
                let ledger = RefCell::new(ThemeEpochLedger::new());
                ledger.borrow_mut().reconcile(&mut initial, &cache.borrow());
                let sig = LocalSignal::new_in_scope(effect_scope, initial);
                let cache_for_effect = Rc::clone(&cache);
                create_effect_in_scope(effect_scope, move || {
                    let mut next =
                        resolve_scoped_theme(parent_theme, theme_opt.as_ref(), &override_prop);
                    if sig.with_untracked(|cur| !theme_values_content_eq(cur, &next)) {
                        ledger
                            .borrow_mut()
                            .reconcile(&mut next, &cache_for_effect.borrow());
                        let _ = sig.try_set(next);
                    }
                });
                sig
            }
        };

        let env_sig = match self.env {
            OptProp::Static(None) => parent_scope.as_ref().and_then(|p| p.env),
            OptProp::Static(Some(env_val)) => Some(ScopedEnvSource::Always(
                LocalSignal::new_in_scope(effect_scope, env_val),
            )),
            OptProp::SignalSome(src) => {
                let initial = in_scope(effect_scope, || untrack(|| src.get()));
                let sig = LocalSignal::new_in_scope(effect_scope, initial);
                create_effect_in_scope(effect_scope, move || {
                    let next = src.get();
                    if sig.with_untracked(|cur| !style_env_bits_eq(cur, &next)) {
                        let _ = sig.try_set(next);
                    }
                });
                Some(ScopedEnvSource::Always(sig))
            }
            reactive_env => {
                let parent_env = parent_scope.as_ref().and_then(|p| p.env);
                let initial = in_scope(effect_scope, || {
                    untrack(|| resolve_scoped_env_opt(parent_env, &reactive_env))
                });
                let sig = LocalSignal::new_in_scope(effect_scope, initial);
                create_effect_in_scope(effect_scope, move || {
                    let next = resolve_scoped_env_opt(parent_env, &reactive_env);
                    if sig.with_untracked(|cur| !opt_style_env_bits_eq(*cur, next)) {
                        let _ = sig.try_set(next);
                    }
                });
                Some(ScopedEnvSource::Optional(sig))
            }
        };

        let palette_id = if !owns_palette {
            parent_scope.as_ref().and_then(|p| p.palette_id)
        } else {
            let initial_colors =
                in_scope(effect_scope, || untrack(|| theme_sig.with(|t| t.colors)));
            let pid = if let Some(ref parent) = parent_scope {
                let p = cx.tx.alloc_scoped_token_palette(
                    parent.palette_id,
                    self.theme_id.as_deref(),
                    initial_colors,
                );
                on_node_cleanup_in_scope(effect_scope, effect_scope, move |payload, _| {
                    let _ = with_mount_cx(payload, |cx| {
                        cx.tx.remove_token_palette(p);
                    });
                });
                p
            } else {
                cx.tx.set_root_token_palette(initial_colors)
            };
            if !is_static_palette {
                let mut initialized = false;
                let mut prev_epoch = 0u64;
                create_effect_with_payload_in_scope(effect_scope, move |payload| {
                    let (colors, epoch) = theme_sig.with(|t| (t.colors, t.epoch));
                    let _ = with_mount_cx(payload, |cx| {
                        let changed = cx.tx.update_token_palette(pid, colors);
                        if initialized && (changed || epoch != prev_epoch) {
                            cx.tx.suppress_transitions();
                        }
                        prev_epoch = epoch;
                        initialized = true;
                    });
                });
            }
            Some(pid)
        };

        let Some(child_scope) = create_child_scope(effect_scope) else {
            return;
        };
        if try_use_context::<AmbientStyleEnvMemo>().is_none()
            && try_use_context::<TraitScopeContext>().is_some()
        {
            provide_ambient_style_env_in_scope(child_scope);
        }
        provide_context_in_scope(
            child_scope,
            ThemeScope {
                theme: theme_sig,
                cache,
                env: env_sig,
                palette_id,
            },
        );
        if owns_palette
            && parent_scope.is_some()
            && let Some(pid) = palette_id
        {
            target.with_token_palette(pid, |sub| {
                in_scope(child_scope, || {
                    self.children.mount(cx, sub);
                });
            });
        } else {
            in_scope(child_scope, || {
                self.children.mount(cx, target);
            });
        }
    }
}

#[inline]
fn fallback_style_cache() -> Rc<RefCell<ThemeStyleCache>> {
    FALLBACK_STYLE_CACHE.with(Rc::clone)
}

/// Where the styles for the themes of `scope` are kept.
#[inline]
pub(crate) fn style_cache(scope: Option<&ThemeScope>) -> Rc<RefCell<ThemeStyleCache>> {
    scope.map_or_else(fallback_style_cache, |scope| Rc::clone(scope.cache()))
}

#[inline]
pub(crate) fn with_active_theme<R>(f: impl FnOnce(&ThemeValues) -> R) -> R {
    if let Some(scope) = try_use_context::<ThemeScope>() {
        scope.with_theme(f)
    } else {
        let fallback = ambient_theme_values();
        f(&fallback)
    }
}

/// Runs `f` with the theme and the environment that apply in `scope`.
#[inline]
pub(crate) fn with_theme_and_env<R>(
    scope: Option<&ThemeScope>,
    f: impl FnOnce(&ThemeValues, &StyleEnv) -> R,
) -> R {
    let env = resolve_env_for_scope(scope);
    match scope {
        Some(scope) => scope.with_theme(|theme| f(theme, &env)),
        None => f(&ambient_theme_values(), &env),
    }
}

#[inline]
fn resolve_env_for_scope(scope: Option<&ThemeScope>) -> StyleEnv {
    if let Some(env) = scope.and_then(|s| s.env).and_then(ScopedEnvSource::get) {
        env
    } else {
        synthesize_ambient_style_env()
    }
}

fn resolve_scoped_theme(
    parent_theme: Option<LocalSignal<ThemeValues>>,
    theme_opt: Option<&Prop<ThemeValues>>,
    override_prop: &OptProp<ThemeOverride>,
) -> ThemeValues {
    override_prop.with(|ov| match (theme_opt, parent_theme) {
        (Some(theme_prop), _) => theme_prop.with(|base| match ov {
            Some(o) => base.with_override(o),
            None => base.clone(),
        }),
        (None, Some(parent_sig)) => parent_sig.with(|base| match ov {
            Some(o) => base.with_override(o),
            None => base.clone(),
        }),
        (None, None) => {
            let base = ambient_theme_values();
            match ov {
                Some(o) => base.with_override(o),
                None => base,
            }
        }
    })
}

fn resolve_scoped_env_opt(
    parent_env: Option<ScopedEnvSource>,
    env_prop: &OptProp<StyleEnv>,
) -> Option<StyleEnv> {
    env_prop.with(|opt| match opt {
        Some(e) => Some(*e),
        None => parent_env.and_then(ScopedEnvSource::get),
    })
}
