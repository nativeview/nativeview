//! Composable [`StyleSpec`] / [`StyleList`] / [`IntoStyleSpec`], pre-baked [`PackedStyle`],
//! [`SlotRecipe`] trait, bounded O(1) [`ThemeStyleCache`], and focus-ring helpers on
//! [`TypedStyle`].

mod cache;
mod packed;

use std::fmt;
use std::sync::Arc;

use nativeview_abi::xxh64;

use crate::payload::ConstPackedStyle;
use crate::tokens::{StyleEnv, ThemeValues};
use crate::TypedStyle;

pub use cache::{with_thread_style_cache, ClockStyleCache, ThemeStyleCache};
pub use packed::PackedStyle;

/// Shared thread-safe dynamic style resolver closure used by [`StyleSpec::Dynamic`].
pub type DynamicStyleFn = Arc<dyn Fn(&ThemeValues, &StyleEnv) -> TypedStyle + Send + Sync>;

type KeyedDynamicResolver = Box<dyn Fn(&ThemeValues, &StyleEnv) -> TypedStyle + Send + Sync>;

/// Cache-keyed dynamic style resolver produced when merging deterministic [`StyleSpec`] layers.
pub struct KeyedDynamicStyle {
    /// Deterministic 64-bit `xxh64` cache key combining the merged layers.
    pub id: u64,
    /// Pure resolver evaluated once per `(id, theme.epoch, env_hash)` in [`ThemeStyleCache`].
    resolve: KeyedDynamicResolver,
}

impl KeyedDynamicStyle {
    /// Resolves this keyed dynamic style for `(theme, env)`.
    #[inline]
    pub fn resolve(&self, theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
        (self.resolve)(theme, env)
    }
}

/// Unified style specification supporting static, owned, pre-packed, and theme-reactive styles.
#[derive(Clone)]
pub enum StyleSpec {
    /// No style properties set.
    Empty,
    /// Borrowed static [`TypedStyle`] with zero allocations.
    Static(&'static TypedStyle),
    /// Owned [`TypedStyle`] value (boxed so [`StyleSpec`] stays compact at 24 bytes).
    Owned(Box<TypedStyle>),
    /// Shared pre-baked [`PackedStyle`] (`Arc::ptr_eq` diff skip).
    Packed(Arc<PackedStyle>),
    /// Compile-time pre-validated flat [`ConstPackedStyle`] (`&'static [u32]` in `.rodata`,
    /// zero `OnceLock`, zero `Arc`, zero heap allocation on mount and switch, O(1) `ptr::eq` skip).
    ConstPacked(&'static ConstPackedStyle),
    /// Theme- and environment-dependent function pointer with stable `id` for [`ThemeStyleCache`].
    Themed {
        /// Deterministic 64-bit style expression identifier (`xxh64`).
        id: u64,
        /// Pure resolver evaluated once per `(id, theme.epoch, env_hash)`.
        resolve: fn(&ThemeValues, &StyleEnv) -> TypedStyle,
    },
    /// Store-native semantic-color-only style with stable `id`: resolves once at mount and binds
    /// `SemanticColorBindings` into `NodeStore::tokens` so theme flips update in O(1) with zero
    /// per-node reactive effects and zero per-node DOM mutations.
    Semantic {
        /// Deterministic 64-bit style expression identifier (`xxh64`).
        id: u64,
        /// Pure resolver used for mount-time fallback colors and direct `.resolve(theme, env)`.
        resolve: fn(&ThemeValues, &StyleEnv) -> TypedStyle,
    },
    /// Cache-keyed composed theme/environment resolver hitting [`ThemeStyleCache`] in O(1).
    DynamicKeyed(Arc<KeyedDynamicStyle>),
    /// Dynamically composed theme/environment resolver closure.
    Dynamic(DynamicStyleFn),
}

impl Default for StyleSpec {
    #[inline]
    fn default() -> Self {
        Self::Empty
    }
}

impl fmt::Debug for StyleSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("StyleSpec::Empty"),
            Self::Static(s) => f.debug_tuple("StyleSpec::Static").field(s).finish(),
            Self::Owned(s) => f.debug_tuple("StyleSpec::Owned").field(s).finish(),
            Self::Packed(p) => f.debug_tuple("StyleSpec::Packed").field(p).finish(),
            Self::ConstPacked(cp) => f.debug_tuple("StyleSpec::ConstPacked").field(cp).finish(),
            Self::Themed { id, .. } => f
                .debug_struct("StyleSpec::Themed")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::Semantic { id, .. } => f
                .debug_struct("StyleSpec::Semantic")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::DynamicKeyed(k) => f
                .debug_struct("StyleSpec::DynamicKeyed")
                .field("id", &k.id)
                .finish_non_exhaustive(),
            Self::Dynamic(_) => f.write_str("StyleSpec::Dynamic(<fn>)"),
        }
    }
}

impl StyleSpec {
    /// Wraps an owned [`TypedStyle`] in [`StyleSpec::Owned`].
    #[inline]
    pub fn from_owned(style: TypedStyle) -> Self {
        Self::Owned(Box::new(style))
    }

    /// Constructs a cacheable theme- and environment-dependent [`StyleSpec::Themed`].
    #[inline]
    pub const fn themed(
        id: u64,
        resolve: fn(&ThemeValues, &StyleEnv) -> TypedStyle,
    ) -> Self {
        Self::Themed { id, resolve }
    }

    /// Constructs a store-native pure semantic-color [`StyleSpec::Semantic`].
    #[inline]
    pub const fn semantic(
        id: u64,
        resolve: fn(&ThemeValues, &StyleEnv) -> TypedStyle,
    ) -> Self {
        Self::Semantic { id, resolve }
    }

    /// Returns `true` when this spec is [`Self::Empty`].
    #[inline]
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Returns `true` when resolving this spec depends on [`ThemeValues`] or [`StyleEnv`].
    #[inline]
    pub const fn is_theme_dependent(&self) -> bool {
        match self {
            Self::Themed { .. }
            | Self::Semantic { .. }
            | Self::DynamicKeyed(_)
            | Self::Dynamic(_) => true,
            Self::ConstPacked(cp) => cp.has_semantic_colors(),
            Self::Empty | Self::Static(_) | Self::Owned(_) | Self::Packed(_) => false,
        }
    }

    /// Returns `true` when this spec's only theme dependency is store-native `SemanticColor`
    /// bindings (allowing zero-effect O(1) palette updates inside any `ScopedTheme`).
    #[inline]
    pub const fn is_pure_semantic(&self) -> bool {
        match self {
            Self::Semantic { .. } => true,
            Self::ConstPacked(cp) => cp.has_semantic_colors(),
            _ => false,
        }
    }

    /// Splits `self` into `(outer_chrome, inner_viewport)` for scroll containers that keep outer
    /// chrome (background, border, radius, shadow, outer sizing, margins) unmasked while fading
    /// and scrolling content inside an inner flex viewport. Moves padding, gaps, alignment
    /// (`justify-content`, `align-items`), and `flex-wrap` to `inner_viewport`, and copies
    /// explicit `LayoutDirection` to both so inner directional layout / gliding indicators match.
    pub fn split_scroll_chrome_and_viewport(self) -> (Self, Self) {
        if matches!(self, Self::Empty) {
            return (Self::Empty, Self::Empty);
        }
        let s1 = self.clone();
        let outer = Self::Dynamic(Arc::new(move |theme, env| {
            s1.resolve(theme, env).split_scroll_chrome_and_viewport().0
        }));
        let inner = Self::Dynamic(Arc::new(move |theme, env| {
            self.resolve(theme, env).split_scroll_chrome_and_viewport().1
        }));
        (outer, inner)
    }

    /// Resolves this spec into a concrete [`TypedStyle`] for `(theme, env)`.
    pub fn resolve(&self, theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
        match self {
            Self::Empty => TypedStyle::new(),
            Self::Static(s) => (*s).clone(),
            Self::Owned(s) => (**s).clone(),
            Self::Packed(p) => p.style().clone(),
            Self::ConstPacked(cp) => cp.to_typed_style(Some(&theme.colors)),
            Self::Themed { resolve, .. } | Self::Semantic { resolve, .. } => resolve(theme, env),
            Self::DynamicKeyed(k) => k.resolve(theme, env),
            Self::Dynamic(f) => f(theme, env),
        }
    }

    /// Resolves this spec into an `Arc<PackedStyle>`, caching [`Self::Themed`] and
    /// [`Self::Semantic`] results in `cache` keyed by `(id, theme.epoch, env.env_hash())` and
    /// reusing [`Self::Packed`] without cloning.
    pub fn resolve_cached(
        &self,
        cache: &ThemeStyleCache,
        theme: &ThemeValues,
        env: &StyleEnv,
    ) -> Arc<PackedStyle> {
        match self {
            Self::Packed(p) => Arc::clone(p),
            Self::ConstPacked(cp) => PackedStyle::new_arc(cp.to_typed_style(Some(&theme.colors))),
            Self::Themed { id, resolve } | Self::Semantic { id, resolve } => {
                cache.get_or_resolve(*id, theme, env, *resolve)
            }
            Self::DynamicKeyed(k) => {
                cache.get_or_resolve_with(k.id, theme, env, |t, e| k.resolve(t, e))
            }
            Self::Empty => packed::empty_packed_arc(),
            Self::Static(s) => PackedStyle::new_arc((*s).clone()),
            Self::Owned(s) => PackedStyle::new_arc((**s).clone()),
            Self::Dynamic(f) => PackedStyle::new_arc(f(theme, env)),
        }
    }

    /// Returns a stable deterministic cache key when this spec's resolved output is uniquely
    /// identified by `(id, theme.epoch, env_hash)`.
    #[inline]
    fn cache_id(&self) -> Option<u64> {
        const PTR_SEED: u64 = 0x9e37_79b9_7f4a_7c15;
        match self {
            Self::Empty => Some(0),
            Self::Themed { id, .. } | Self::Semantic { id, .. } => Some(*id),
            Self::DynamicKeyed(k) => Some(k.id),
            Self::ConstPacked(cp) => {
                Some(xxh64(&((*cp as *const ConstPackedStyle as usize as u64).to_le_bytes()), PTR_SEED))
            }
            Self::Static(s) => {
                Some(xxh64(&((*s as *const TypedStyle as usize as u64).to_le_bytes()), PTR_SEED ^ 1))
            }
            Self::Packed(p) => Some(xxh64(&p.cache_id().to_le_bytes(), PTR_SEED ^ 2)),
            Self::Owned(_) | Self::Dynamic(_) => None,
        }
    }

    /// Merges `other` on top of `self` (last-writer-wins per property).
    ///
    /// Static + static merges eagerly via O(1) bitmask [`TypedStyle::merge`] with zero dynamic
    /// closure allocation; merging two cache-keyed specs preserves a deterministic `xxh64` cache
    /// key (`StyleSpec::DynamicKeyed`) so [`ThemeStyleCache`] hits in O(1).
    pub fn merge(self, other: StyleSpec) -> StyleSpec {
        match (self, other) {
            (Self::Empty, rhs) => rhs,
            (lhs, Self::Empty) => lhs,
            (lhs, rhs) if !lhs.is_theme_dependent() && !rhs.is_theme_dependent() => {
                let mut base = lhs.into_static_owned();
                match &rhs {
                    Self::Static(s) => {
                        base.merge(s);
                    }
                    Self::Owned(s) => {
                        base.merge(s);
                    }
                    Self::Packed(p) => {
                        base.merge(p.style());
                    }
                    Self::ConstPacked(cp) => {
                        let decoded = cp.to_typed_style(None);
                        base.merge(&decoded);
                    }
                    Self::Empty
                    | Self::Themed { .. }
                    | Self::Semantic { .. }
                    | Self::DynamicKeyed(_)
                    | Self::Dynamic(_) => {}
                }
                Self::Owned(Box::new(base))
            }
            (lhs, rhs) => {
                if let (Some(id_a), Some(id_b)) = (lhs.cache_id(), rhs.cache_id()) {
                    let mut buf = [0u8; 16];
                    buf[..8].copy_from_slice(&id_a.to_le_bytes());
                    buf[8..].copy_from_slice(&id_b.to_le_bytes());
                    let id = xxh64(&buf, 0x517c_c1b7_2722_0a95);
                    return Self::DynamicKeyed(Arc::new(KeyedDynamicStyle {
                        id,
                        resolve: Box::new(move |theme, env| {
                            let mut base = lhs.resolve(theme, env);
                            let overlay = rhs.resolve(theme, env);
                            base.merge(&overlay);
                            base
                        }),
                    }));
                }
                Self::Dynamic(Arc::new(move |theme, env| {
                    let mut base = lhs.resolve(theme, env);
                    let overlay = rhs.resolve(theme, env);
                    base.merge(&overlay);
                    base
                }))
            }
        }
    }

    /// Merges an iterator of [`StyleSpec`] values left-to-right.
    pub fn merge_all(specs: impl IntoIterator<Item = StyleSpec>) -> StyleSpec {
        specs
            .into_iter()
            .fold(StyleSpec::Empty, |acc, next| acc.merge(next))
    }

    /// Converts a non-themed [`StyleSpec`] into an owned [`TypedStyle`] (returning an empty style
    /// for `Empty`, `Themed`, or `Dynamic` variants).
    #[inline]
    pub fn into_static_owned(self) -> TypedStyle {
        match self {
            Self::Empty => TypedStyle::new(),
            Self::Static(s) => s.clone(),
            Self::Owned(s) => *s,
            Self::Packed(p) => p.style().clone(),
            Self::ConstPacked(cp) => cp.to_typed_style(None),
            Self::Themed { .. }
            | Self::Semantic { .. }
            | Self::DynamicKeyed(_)
            | Self::Dynamic(_) => TypedStyle::new(),
        }
    }
}

/// Composable ordered list of [`StyleSpec`] layers folded left-to-right via O(1) bitmask merge.
#[derive(Debug, Clone, Default)]
pub struct StyleList {
    spec: StyleSpec,
}

impl StyleList {
    /// Creates an empty [`StyleList`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            spec: StyleSpec::Empty,
        }
    }

    /// Appends `item` on top of this list (last-writer-wins).
    #[inline]
    pub fn push(mut self, item: impl IntoStyleSpec) -> Self {
        self.spec = self.spec.merge(item.into_style_spec());
        self
    }

    /// Conditionally appends `item()` when `condition` is `true`.
    #[inline]
    pub fn push_if<S: IntoStyleSpec>(self, condition: bool, item: impl FnOnce() -> S) -> Self {
        if condition {
            self.push(item())
        } else {
            self
        }
    }

    /// Returns `true` when no style layers have been added.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.spec.is_empty()
    }

    /// Returns `true` when any layer depends on [`ThemeValues`] or [`StyleEnv`].
    #[inline]
    pub const fn is_theme_dependent(&self) -> bool {
        self.spec.is_theme_dependent()
    }

    /// Consumes this list and returns its folded [`StyleSpec`].
    #[inline]
    pub fn into_spec(self) -> StyleSpec {
        self.spec
    }

    /// Resolves all merged layers for `(theme, env)`.
    #[inline]
    pub fn resolve(&self, theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
        self.spec.resolve(theme, env)
    }
}

impl From<StyleList> for StyleSpec {
    #[inline]
    fn from(list: StyleList) -> Self {
        list.spec
    }
}

impl FromIterator<StyleSpec> for StyleList {
    fn from_iter<T: IntoIterator<Item = StyleSpec>>(iter: T) -> Self {
        Self {
            spec: StyleSpec::merge_all(iter),
        }
    }
}

/// Conversion into [`StyleSpec`] enabling zero-string-parsing `cn(...)` composition across
/// [`TypedStyle`], [`StyleSpec`], [`Option`], and tuples up to 6 elements.
pub trait IntoStyleSpec {
    /// Converts `self` into a [`StyleSpec`].
    fn into_style_spec(self) -> StyleSpec;
}

impl IntoStyleSpec for StyleSpec {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        self
    }
}

impl IntoStyleSpec for StyleList {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        self.spec
    }
}

impl IntoStyleSpec for TypedStyle {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        StyleSpec::Owned(Box::new(self))
    }
}

impl IntoStyleSpec for &'static TypedStyle {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        StyleSpec::Static(self)
    }
}

impl IntoStyleSpec for PackedStyle {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        StyleSpec::Packed(Arc::new(self))
    }
}

impl IntoStyleSpec for Arc<PackedStyle> {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        StyleSpec::Packed(self)
    }
}

impl IntoStyleSpec for &'static ConstPackedStyle {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        StyleSpec::ConstPacked(self)
    }
}

impl<T: IntoStyleSpec> IntoStyleSpec for Option<T> {
    #[inline]
    fn into_style_spec(self) -> StyleSpec {
        match self {
            Some(v) => v.into_style_spec(),
            None => StyleSpec::Empty,
        }
    }
}

macro_rules! impl_into_style_spec_tuple {
    ($first:ident $(, $rest:ident)+) => {
        impl<$first: IntoStyleSpec, $($rest: IntoStyleSpec),+> IntoStyleSpec for ($first, $($rest),+) {
            #[inline]
            #[allow(non_snake_case)]
            fn into_style_spec(self) -> StyleSpec {
                let ($first, $($rest),+) = self;
                let mut acc = $first.into_style_spec();
                $(
                    acc = acc.merge($rest.into_style_spec());
                )+
                acc
            }
        }
    };
}

impl_into_style_spec_tuple!(A, B);
impl_into_style_spec_tuple!(A, B, C);
impl_into_style_spec_tuple!(A, B, C, D);
impl_into_style_spec_tuple!(A, B, C, D, E);
impl_into_style_spec_tuple!(A, B, C, D, E, F);

/// Composes any [`IntoStyleSpec`] value (including tuples and `Option`s) into one [`StyleSpec`]
/// via O(1) bitmask merges — zero string parsing, zero regexes.
#[inline]
pub fn cn(items: impl IntoStyleSpec) -> StyleSpec {
    items.into_style_spec()
}

pub use nativeview_abi::{impl_variant_cases, RepeatableInput, VariantCases};

impl RepeatableInput for StyleSpec {}
impl RepeatableInput for crate::TypedStyle {}
impl RepeatableInput for crate::ThemeOverride {}

/// Multi-part component slot recipe contract implemented by `recipe!`-generated skins.
pub trait SlotRecipe {
    /// Struct holding one [`StyleSpec`] per named component slot.
    type Slots;
    /// Variant selection parameters for this recipe.
    type Variants: Default;

    /// Optional static list of slot names (used for `data-slot` emission and debugging).
    const SLOT_NAMES: &'static [&'static str] = &[];

    /// Resolves all slot styles for `variants`.
    fn resolve_slots(&self, variants: &Self::Variants) -> Self::Slots;

    /// Resolves all slot styles using `Self::Variants::default()`.
    #[inline]
    fn default_slots(&self) -> Self::Slots {
        self.resolve_slots(&Self::Variants::default())
    }
}

/// Extension trait implemented by `recipe!`-generated structs enabling `extends BaseRecipe`
/// inheritance without repeating slot definitions.
pub trait SlotRecipeResolved: SlotRecipe + Default {
    /// Per-slot resolved [`TypedStyle`] struct (`<Name>Resolved`).
    type Resolved;

    /// Resolves base slot styles (without consumer overrides) into [`Self::Resolved`].
    fn resolve_base(
        &self,
        variants: &Self::Variants,
        theme: &ThemeValues,
        env: &StyleEnv,
    ) -> Self::Resolved;

    /// Merges consumer per-slot `overrides` onto `resolved` in-place.
    fn merge_resolved_overrides(
        resolved: &mut Self::Resolved,
        overrides: &Self::Slots,
        theme: &ThemeValues,
        env: &StyleEnv,
    );

    /// Merges consumer per-slot `overrides` onto `specs` in-place.
    fn merge_slot_overrides(specs: &mut Self::Slots, overrides: &Self::Slots);
}

impl TypedStyle {
    /// Splits `self` into `(outer_chrome, inner_viewport)` for scroll containers with an unmasked
    /// outer frame and masked inner flex viewport: moves padding (physical & logical), gaps
    /// (`gap`, `row_gap`, `column_gap`), `justify_content`, `align_items`, and `flex_wrap` to
    /// `inner_viewport`, and mirrors `direction` onto both.
    #[must_use]
    pub fn split_scroll_chrome_and_viewport(&self) -> (Self, Self) {
        use crate::mask::{
            E_CALC_EXPRS, E_COL_GAP, E_COL_GAP_CALC, E_DIRECTION, E_PAD_INLINE_ANY,
            E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_ROW_GAP, E_ROW_GAP_CALC,
            L_ALIGN_ITEMS, L_GAP, L_JUSTIFY, L_PAD_ALL, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT,
            L_PAD_TOP,
        };
        const MOVE_LM: u32 = L_PAD_ALL | L_GAP | L_JUSTIFY | L_ALIGN_ITEMS;
        const MOVE_EM: u32 =
            E_PAD_INLINE_ANY | E_PAD_PHYS_X | E_ROW_GAP | E_COL_GAP | E_ROW_GAP_CALC | E_COL_GAP_CALC;

        let mut outer = self.clone();
        let mut inner = Self::new();
        let lm = self.layout_mask.bits();
        if (lm & MOVE_LM) != 0 {
            if lm & L_PAD_TOP != 0 { inner.layout.padding.top = self.layout.padding.top; }
            if lm & L_PAD_RIGHT != 0 { inner.layout.padding.right = self.layout.padding.right; }
            if lm & L_PAD_BOTTOM != 0 { inner.layout.padding.bottom = self.layout.padding.bottom; }
            if lm & L_PAD_LEFT != 0 { inner.layout.padding.left = self.layout.padding.left; }
            if lm & L_GAP != 0 { inner.layout.gap = self.layout.gap; }
            if lm & L_JUSTIFY != 0 { inner.layout.justify_content = self.layout.justify_content; }
            if lm & L_ALIGN_ITEMS != 0 { inner.layout.align_items = self.layout.align_items; }
            inner.layout_mask |= lm & MOVE_LM;
            outer.layout_mask &= !MOVE_LM;
            outer.layout.padding = nativeview_abi::EdgeInsets::all(0.0);
            outer.layout.gap = 0.0;
        }
        if let Some(wrap) = outer.flex_wrap.take() {
            inner.flex_wrap = Some(wrap);
        }
        let em = self.layout_ext_mask.bits();
        let copy_dir = (em & E_DIRECTION) != 0;
        if ((em & MOVE_EM) != 0 || copy_dir)
            && let Some(ext) = self.layout_ext()
        {
            if copy_dir && let Some(dir) = ext.direction {
                inner = inner.direction(dir);
            }
            if (em & MOVE_EM) != 0 {
                let iext = inner.ext_mut();
                if em & E_PAD_INLINE_START != 0 { iext.padding_inline.start = ext.padding_inline.start; }
                if em & E_PAD_INLINE_END != 0 { iext.padding_inline.end = ext.padding_inline.end; }
                if em & E_PAD_PHYS_X != 0 { iext.padding_phys_x = ext.padding_phys_x; }
                if let Some(g) = ext.grid.as_deref() {
                    if em & (E_ROW_GAP | E_ROW_GAP_CALC) != 0 { iext.grid_mut().row_gap = g.row_gap; }
                    if em & (E_COL_GAP | E_COL_GAP_CALC) != 0 { iext.grid_mut().column_gap = g.column_gap; }
                }
                inner.layout_ext_mask |= em & MOVE_EM;
                outer.layout_ext_mask &= !MOVE_EM;
                if let Some(oext) = outer.extra.as_mut().and_then(|e| Arc::make_mut(e).layout_ext.as_mut()) {
                    let o = Arc::make_mut(oext);
                    o.padding_inline = Default::default();
                    o.padding_phys_x = (0.0, 0.0);
                    if let Some(og) = o.grid.as_mut() {
                        og.row_gap = None;
                        og.column_gap = None;
                    }
                }
            }
        }
        if ((lm & MOVE_LM) != 0 || (em & MOVE_EM) != 0)
            && (em & E_CALC_EXPRS) != 0
            && let Some(calcs) = self.extra.as_deref().and_then(|e| e.calc_exprs.as_ref())
        {
            inner.extra_mut().calc_exprs = Some(calcs.clone());
            inner.layout_ext_mask |= E_CALC_EXPRS;
        }
        (outer, inner)
    }
}
