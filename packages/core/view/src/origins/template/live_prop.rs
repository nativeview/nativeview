//! 10-level `LiveProp<T>` autoref specialization ladder and [`LiveScalar`] decode trait
//! (`origins` feature, zero added trait bounds on user `#[component]` parameters).

use core::marker::PhantomData;
use std::borrow::Cow;

use nativeview_abi::ColorRgba;
use nativeview_store::{Length, Rgba};
use nativeview_style::__macro_support::{
    AlignSelf, BlendMode, BorderStyle, BoxShadow, CursorKind, Dimension, Display, EdgeInsets,
    FlexAlign, FlexDirection, FlexJustify, FlexWrap, FontStyle, Isolation, LayoutDirection,
    MediaQuery, Overflow, PointerEvents, Position, TextAlign, TextOverflow, TextTransform,
    TextWrap, UserSelect, Visibility, WhiteSpace,
};
use nativeview_style::{
    BlurMaterial, ColorExpr, ColorRef, LengthExpr, PlatformKind, SafeAreaEdge, SemanticColor,
    SemanticRadius, SemanticShadow, SemanticTextSize, StyleSpec, TypedStyle, VariantCases,
};
use nativeview_style_live::{Code, Expr};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, AnimationPreset, ColorSchemeHint, OverflowAnchor,
    PointerCaptureMode,
};

use super::registry::{
    expr_from_code, expr_to_style_spec, expr_to_typed_style, parse_variant_case,
    unwrap_option_expr, validate_style_expr, wrap_children_fn,
};
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};
use crate::view::{AnyView, ChildrenFn};

/// Types constructible from a `nativeview-style-live` [`Expr`] scalar or value expression.
#[doc(hidden)]
pub trait LiveScalar: Sized + 'static {
    fn from_live_expr(expr: &Expr) -> Result<Self, String>;
}

macro_rules! impl_live_scalar {
    ($($ty:ty),* $(,)?) => {
        $(
            impl LiveScalar for $ty {
                #[inline]
                fn from_live_expr(expr: &Expr) -> Result<Self, String> {
                    expr.value::<Self>().map_err(|e| e.to_string())
                }
            }
        )*
    };
}

impl_live_scalar!(
    u8,
    u16,
    u32,
    u64,
    usize,
    i8,
    i16,
    i32,
    i64,
    isize,
    f32,
    String,
    ColorRgba,
    Rgba,
    Length,
    Dimension,
    EdgeInsets,
    Display,
    FlexDirection,
    FlexJustify,
    FlexAlign,
    FlexWrap,
    AlignSelf,
    Overflow,
    Position,
    Visibility,
    TextAlign,
    TextOverflow,
    TextTransform,
    TextWrap,
    WhiteSpace,
    FontStyle,
    CursorKind,
    PointerEvents,
    UserSelect,
    BorderStyle,
    BlendMode,
    Isolation,
    BoxShadow,
    AnchorPlacement,
    AnchorSizeMatch,
    AnimationPreset,
    ColorSchemeHint,
    OverflowAnchor,
    PointerCaptureMode,
    MediaQuery,
    SemanticColor,
    SemanticRadius,
    SemanticShadow,
    SemanticTextSize,
    BlurMaterial,
    ColorRef,
    ColorExpr,
    LengthExpr,
    SafeAreaEdge,
    PlatformKind,
    LayoutDirection,
);

impl LiveScalar for f64 {
    #[inline]
    fn from_live_expr(expr: &Expr) -> Result<Self, String> {
        expr.value::<f32>()
            .map(f64::from)
            .map_err(|e| e.to_string())
    }
}

impl LiveScalar for Cow<'static, str> {
    #[inline]
    fn from_live_expr(expr: &Expr) -> Result<Self, String> {
        expr.value::<String>()
            .map(Cow::Owned)
            .map_err(|e| e.to_string())
    }
}

/// Zero-sized autoref specialization carrier for decoding literal [`Expr`]s into concrete
/// `#[component]` parameter types with zero added trait bounds on user component signatures.
#[doc(hidden)]
pub struct LiveProp<T>(PhantomData<fn() -> T>);

impl<T> LiveProp<T> {
    /// Creates a ZST specialization carrier for `T`.
    #[inline]
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T> Default for LiveProp<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

macro_rules! define_live_prop_level {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[doc(hidden)]
        pub trait $name {
            type Inner;
            fn nv_live_check(&self, expr: &Expr) -> Result<(), String>;
            fn nv_live_parse(&self, expr: &Expr) -> Result<Self::Inner, String>;
            fn nv_live_children(&self, children: Option<AnyView>) -> Result<Self::Inner, String>;
            fn nv_accepts_children(&self) -> bool;
            fn nv_variant_cases(&self) -> Vec<&'static str> {
                Vec::new()
            }
            fn nv_check_code(&self, code: &Code) -> Result<(), String> {
                self.nv_live_check(expr_from_code(code)?)
            }
            fn nv_parse_code(&self, code: &Code) -> Result<Self::Inner, String> {
                self.nv_live_parse(expr_from_code(code)?)
            }
        }
    };
}

define_live_prop_level!(
    /// Level 10 (highest): direct [`VariantCases`] enum or `bool`.
    LivePropL10Variant
);
define_live_prop_level!(
    /// Level 9: `Prop<T>` and `OptProp<T>` where `T: VariantCases`.
    LivePropL9PropVariant
);
define_live_prop_level!(
    /// Level 8: `Option<T>` where `T: VariantCases`.
    LivePropL8OptVariant
);
define_live_prop_level!(
    /// Level 7: `TextProp` and `OptTextProp`.
    LivePropL7TextProp
);
define_live_prop_level!(
    /// Level 6: `StyleSpec` and `TypedStyle` (bare, `Prop`, `OptProp`, `Option`).
    LivePropL6Style
);
define_live_prop_level!(
    /// Level 5: `AnyView`, `Option<AnyView>`, `ChildrenFn`, `Option<ChildrenFn>`.
    LivePropL5Children
);
define_live_prop_level!(
    /// Level 4: `Prop<T>` and `OptProp<T>` where `T: LiveScalar`.
    LivePropL4PropScalar
);
define_live_prop_level!(
    /// Level 3: `Option<T>` where `T: LiveScalar`.
    LivePropL3OptScalar
);
define_live_prop_level!(
    /// Level 2: direct `T: LiveScalar`.
    LivePropL2Scalar
);
define_live_prop_level!(
    /// Level 1 (blanket fallback): zero added bounds on `T`.
    LivePropL1Fallback
);

impl<T: VariantCases> LivePropL10Variant for &&&&&&&&&LiveProp<T> {
    type Inner = T;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        parse_variant_case::<T>(expr).map(drop)
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<T, String> {
        parse_variant_case::<T>(expr)
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<T, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
    fn nv_variant_cases(&self) -> Vec<&'static str> {
        T::ALL.iter().map(|c| c.case_name()).collect()
    }
}

impl<T: VariantCases> LivePropL9PropVariant for &&&&&&&&LiveProp<Prop<T>> {
    type Inner = Prop<T>;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        parse_variant_case::<T>(expr).map(drop)
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<Prop<T>, String> {
        parse_variant_case::<T>(expr).map(Prop::Static)
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<Prop<T>, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
    fn nv_variant_cases(&self) -> Vec<&'static str> {
        T::ALL.iter().map(|c| c.case_name()).collect()
    }
}

impl<T: VariantCases> LivePropL9PropVariant for &&&&&&&&LiveProp<OptProp<T>> {
    type Inner = OptProp<T>;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        match unwrap_option_expr(expr)? {
            None => Ok(()),
            Some(inner) => parse_variant_case::<T>(inner).map(drop),
        }
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<OptProp<T>, String> {
        match unwrap_option_expr(expr)? {
            None => Ok(OptProp::Static(None)),
            Some(inner) => parse_variant_case::<T>(inner).map(|v| OptProp::Static(Some(v))),
        }
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<OptProp<T>, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
    fn nv_variant_cases(&self) -> Vec<&'static str> {
        T::ALL.iter().map(|c| c.case_name()).collect()
    }
}

impl<T: VariantCases> LivePropL8OptVariant for &&&&&&&LiveProp<Option<T>> {
    type Inner = Option<T>;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        match unwrap_option_expr(expr)? {
            None => Ok(()),
            Some(inner) => parse_variant_case::<T>(inner).map(drop),
        }
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<Option<T>, String> {
        match unwrap_option_expr(expr)? {
            None => Ok(None),
            Some(inner) => parse_variant_case::<T>(inner).map(Some),
        }
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<Option<T>, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
    fn nv_variant_cases(&self) -> Vec<&'static str> {
        T::ALL.iter().map(|c| c.case_name()).collect()
    }
}

impl LivePropL7TextProp for &&&&&&LiveProp<TextProp> {
    type Inner = TextProp;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        expr.value::<String>().map(drop).map_err(|e| e.to_string())
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<TextProp, String> {
        expr.value::<String>()
            .map(|s| TextProp::Static(Cow::Owned(s)))
            .map_err(|e| e.to_string())
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<TextProp, String> {
        Err("TextProp does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}

impl LivePropL7TextProp for &&&&&&LiveProp<OptTextProp> {
    type Inner = OptTextProp;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        match unwrap_option_expr(expr)? {
            None => Ok(()),
            Some(inner) => inner.value::<String>().map(drop).map_err(|e| e.to_string()),
        }
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<OptTextProp, String> {
        match unwrap_option_expr(expr)? {
            None => Ok(OptTextProp::Static(None)),
            Some(inner) => inner
                .value::<String>()
                .map(|s| OptTextProp::Static(Some(Cow::Owned(s))))
                .map_err(|e| e.to_string()),
        }
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<OptTextProp, String> {
        Err("OptTextProp does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}

macro_rules! impl_live_style_prop {
    ($ty:ty, opt: false, parse: $parse:expr) => {
        impl LivePropL6Style for &&&&&LiveProp<$ty> {
            type Inner = $ty;
            fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
                validate_style_expr(expr)
            }
            fn nv_live_parse(&self, expr: &Expr) -> Result<$ty, String> {
                ($parse)(expr)
            }
            fn nv_live_children(&self, _: Option<AnyView>) -> Result<$ty, String> {
                Err("style prop does not accept children".to_owned())
            }
            fn nv_accepts_children(&self) -> bool {
                false
            }
        }
    };
    ($ty:ty, opt: true, none: $none:expr, some: $some:expr) => {
        impl LivePropL6Style for &&&&&LiveProp<$ty> {
            type Inner = $ty;
            fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
                match unwrap_option_expr(expr)? {
                    None => Ok(()),
                    Some(inner) => validate_style_expr(inner),
                }
            }
            fn nv_live_parse(&self, expr: &Expr) -> Result<$ty, String> {
                match unwrap_option_expr(expr)? {
                    None => Ok($none),
                    Some(inner) => ($some)(inner),
                }
            }
            fn nv_live_children(&self, _: Option<AnyView>) -> Result<$ty, String> {
                Err("style prop does not accept children".to_owned())
            }
            fn nv_accepts_children(&self) -> bool {
                false
            }
        }
    };
}

impl_live_style_prop!(StyleSpec, opt: false, parse: expr_to_style_spec);
impl_live_style_prop!(Prop<StyleSpec>, opt: false, parse: |e| expr_to_style_spec(e).map(Prop::Static));
impl_live_style_prop!(
    OptProp<StyleSpec>,
    opt: true,
    none: OptProp::Static(None),
    some: |e| expr_to_style_spec(e).map(|s| OptProp::Static(Some(s)))
);
impl_live_style_prop!(
    Option<StyleSpec>,
    opt: true,
    none: None,
    some: |e| expr_to_style_spec(e).map(Some)
);
impl_live_style_prop!(TypedStyle, opt: false, parse: expr_to_typed_style);
impl_live_style_prop!(Prop<TypedStyle>, opt: false, parse: |e| expr_to_typed_style(e).map(Prop::Static));
impl_live_style_prop!(
    OptProp<TypedStyle>,
    opt: true,
    none: OptProp::Static(None),
    some: |e| expr_to_typed_style(e).map(|s| OptProp::Static(Some(s)))
);
impl_live_style_prop!(
    Option<TypedStyle>,
    opt: true,
    none: None,
    some: |e| expr_to_typed_style(e).map(Some)
);

impl LivePropL5Children for &&&&LiveProp<AnyView> {
    type Inner = AnyView;
    fn nv_live_check(&self, _: &Expr) -> Result<(), String> {
        Err("AnyView prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_parse(&self, _: &Expr) -> Result<AnyView, String> {
        Err("AnyView prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_children(&self, children: Option<AnyView>) -> Result<AnyView, String> {
        Ok(children.unwrap_or_else(AnyView::empty))
    }
    fn nv_accepts_children(&self) -> bool {
        true
    }
}

impl LivePropL5Children for &&&&LiveProp<Option<AnyView>> {
    type Inner = Option<AnyView>;
    fn nv_live_check(&self, _: &Expr) -> Result<(), String> {
        Err("Option<AnyView> prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_parse(&self, _: &Expr) -> Result<Option<AnyView>, String> {
        Err("Option<AnyView> prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_children(&self, children: Option<AnyView>) -> Result<Option<AnyView>, String> {
        Ok(children)
    }
    fn nv_accepts_children(&self) -> bool {
        true
    }
}

impl LivePropL5Children for &&&&LiveProp<ChildrenFn> {
    type Inner = ChildrenFn;
    fn nv_live_check(&self, _: &Expr) -> Result<(), String> {
        Err("ChildrenFn prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_parse(&self, _: &Expr) -> Result<ChildrenFn, String> {
        Err("ChildrenFn prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_children(&self, children: Option<AnyView>) -> Result<ChildrenFn, String> {
        Ok(wrap_children_fn(children))
    }
    fn nv_accepts_children(&self) -> bool {
        true
    }
}

impl LivePropL5Children for &&&&LiveProp<Option<ChildrenFn>> {
    type Inner = Option<ChildrenFn>;
    fn nv_live_check(&self, _: &Expr) -> Result<(), String> {
        Err("Option<ChildrenFn> prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_parse(&self, _: &Expr) -> Result<Option<ChildrenFn>, String> {
        Err("Option<ChildrenFn> prop cannot be built from a literal expression".to_owned())
    }
    fn nv_live_children(&self, children: Option<AnyView>) -> Result<Option<ChildrenFn>, String> {
        Ok(children.map(|c| wrap_children_fn(Some(c))))
    }
    fn nv_accepts_children(&self) -> bool {
        true
    }
}

impl<T: LiveScalar> LivePropL4PropScalar for &&&LiveProp<Prop<T>> {
    type Inner = Prop<T>;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        T::from_live_expr(expr).map(drop)
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<Prop<T>, String> {
        T::from_live_expr(expr).map(Prop::Static)
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<Prop<T>, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}

impl<T: LiveScalar> LivePropL4PropScalar for &&&LiveProp<OptProp<T>> {
    type Inner = OptProp<T>;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        match unwrap_option_expr(expr)? {
            None => Ok(()),
            Some(inner) => T::from_live_expr(inner).map(drop),
        }
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<OptProp<T>, String> {
        match unwrap_option_expr(expr)? {
            None => Ok(OptProp::Static(None)),
            Some(inner) => T::from_live_expr(inner).map(|v| OptProp::Static(Some(v))),
        }
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<OptProp<T>, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}

impl<T: LiveScalar> LivePropL3OptScalar for &&LiveProp<Option<T>> {
    type Inner = Option<T>;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        match unwrap_option_expr(expr)? {
            None => Ok(()),
            Some(inner) => T::from_live_expr(inner).map(drop),
        }
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<Option<T>, String> {
        match unwrap_option_expr(expr)? {
            None => Ok(None),
            Some(inner) => T::from_live_expr(inner).map(Some),
        }
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<Option<T>, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}

impl<T: LiveScalar> LivePropL2Scalar for &LiveProp<T> {
    type Inner = T;
    fn nv_live_check(&self, expr: &Expr) -> Result<(), String> {
        T::from_live_expr(expr).map(drop)
    }
    fn nv_live_parse(&self, expr: &Expr) -> Result<T, String> {
        T::from_live_expr(expr)
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<T, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}

impl<T> LivePropL1Fallback for LiveProp<T> {
    type Inner = T;
    fn nv_live_check(&self, _: &Expr) -> Result<(), String> {
        Err("cannot be built from a literal".to_owned())
    }
    fn nv_live_parse(&self, _: &Expr) -> Result<T, String> {
        Err("cannot be built from a literal".to_owned())
    }
    fn nv_live_children(&self, _: Option<AnyView>) -> Result<T, String> {
        Err("prop does not accept children".to_owned())
    }
    fn nv_accepts_children(&self) -> bool {
        false
    }
}
