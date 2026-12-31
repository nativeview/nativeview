//! The values of a program.

use core::any::{type_name, Any, TypeId};
use std::borrow::Cow;
use std::sync::Arc;

use nativeview_style::__macro_support::*;
use nativeview_style::{
    BlurMaterial, ColorExpr, ColorRef, LengthExpr, PendingStylePatch, PlatformKind, SafeAreaEdge,
    SemanticColor, SemanticRadius, SemanticShadow, SemanticTextSize, TokenId, TypedStyle,
};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, AnimationPreset, ColorSchemeHint, OverflowAnchor, PointerCaptureMode,
};

use super::RunError;

/// What an argument can be made of.
pub(super) trait Arg: Sized {
    /// The name for messages.
    const KIND: &'static str;
    /// Gives `value` back when it is something else.
    fn of(value: Value) -> Result<Self, Value>;
}

pub(super) fn unexpected(expected: &str, found: &Value) -> RunError {
    RunError(format!("expected {expected}, found {}", found.kind()))
}

/// `value` as a `T`. The caller has a type parameter where a program has names, so the type is
/// looked up among those that a program knows.
pub(super) fn into_type<T: 'static>(value: Value) -> Result<T, RunError> {
    let mut out: Option<T> = None;
    make(TypeId::of::<T>(), value, &mut out).map_err(|other| unexpected(type_name::<T>(), &other))?;
    out.ok_or_else(|| RunError(format!("`{}` needs a build", type_name::<T>())))
}

/// `value` as `T`, or as `Option<T>`, when `wanted` is one of them.
fn make_as<T: Arg + 'static>(wanted: TypeId, value: &Value, out: &mut dyn Any) -> Option<Result<(), Value>> {
    if wanted == TypeId::of::<T>() {
        Some(T::of(value.clone()).map(|v| {
            if let Some(slot) = out.downcast_mut::<Option<T>>() {
                *slot = Some(v);
            }
        }))
    } else if wanted == TypeId::of::<Option<T>>() {
        Some(match value {
            Value::Option(_) => Option::<T>::of(value.clone()).map(|v| {
                if let Some(slot) = out.downcast_mut::<Option<Option<T>>>() {
                    *slot = Some(v);
                }
            }),
            // An input that can be left out also takes the bare value.
            _ => T::of(value.clone()).map(|v| {
                if let Some(slot) = out.downcast_mut::<Option<Option<T>>>() {
                    *slot = Some(Some(v));
                }
            }),
        })
    } else {
        None
    }
}

macro_rules! values {
    (small: $($small:ident)*; large: $($large:ident)*;) => {
        /// `value` as the type `wanted`.
        fn make(wanted: TypeId, value: Value, out: &mut dyn Any) -> Result<(), Value> {
            let ways: &[fn(TypeId, &Value, &mut dyn Any) -> Option<Result<(), Value>>] = &[
                make_as::<bool>, make_as::<f32>, make_as::<String>,
                make_as::<u8>, make_as::<u16>, make_as::<u32>, make_as::<u64>, make_as::<usize>,
                make_as::<i8>, make_as::<i16>, make_as::<i32>, make_as::<i64>, make_as::<isize>,
                $(make_as::<$small>,)* $(make_as::<$large>,)*
            ];
            ways.iter().find_map(|way| way(wanted, &value, out)).unwrap_or(Err(value))
        }

        /// A value of a program. A list of types and not `dyn Any`: what a program can name is
        /// known, and a type that is missing here is an error of the compiler.
        #[derive(Clone, Debug)]
        pub(super) enum Value {
            Unit,
            Bool(bool),
            Int(i64),
            Float(f32),
            Str(String),
            Option(Option<Box<Value>>),
            /// A list or a tuple.
            List(Vec<Value>),
            /// The theme and the environment stay outside. A program only passes them on.
            Theme,
            Env,
            Shadows(Arc<[BoxShadow]>),
            $($small($small),)*
            $($large(Box<$large>),)*
        }

        impl Value {
            /// Name of the type, under which its functions are listed.
            pub(super) fn kind(&self) -> &'static str {
                match self {
                    Self::Unit => "()",
                    Self::Bool(_) => "bool",
                    Self::Int(_) => "integer",
                    Self::Float(_) => "f32",
                    Self::Str(_) => "str",
                    Self::Option(_) => "Option",
                    Self::List(_) => "Vec",
                    Self::Theme => "ThemeValues",
                    Self::Env => "StyleEnv",
                    Self::Shadows(_) => "Arc",
                    $(Self::$small(_) => stringify!($small),)*
                    $(Self::$large(_) => stringify!($large),)*
                }
            }
        }

        $(
            impl From<$small> for Value {
                fn from(v: $small) -> Self { Self::$small(v) }
            }
            impl Arg for $small {
                const KIND: &'static str = stringify!($small);
                fn of(value: Value) -> Result<Self, Value> {
                    match value { Value::$small(v) => Ok(v), other => Err(other) }
                }
            }
        )*
        $(
            impl From<$large> for Value {
                fn from(v: $large) -> Self { Self::$large(Box::new(v)) }
            }
            impl Arg for $large {
                const KIND: &'static str = stringify!($large);
                fn of(value: Value) -> Result<Self, Value> {
                    match value { Value::$large(v) => Ok(*v), other => Err(other) }
                }
            }
        )*
    };
}

values! {
    small:
        AlignSelf AnchorPlacement AnchorSizeMatch AnchoredFallbackQuery AnimationPreset AttrMatch
        BackfaceVisibility BlendMode BlurMaterial BorderCornerJoin BorderStyle BoxShadow CalcExpr
        CalcOp ColorExpr ColorRef ColorRgba ColorSchemeHint ContainerAtom ContainerQuery
        ContainerType Corner CornerCurve CornerKind CornerRadiusMode CornerShapeKind CursorKind
        Dimension Display EdgeInsets EdgeStripeSide
        FlexAlign FlexDirection FlexJustify FlexWrap FontNumeric FontStyle FontTag GradientStop
        GridAutoFlow GridLine GridSingleTrack GridTrack GridTrackPlacement GridTrackUnit
        HasChildPredicate InteractionState Isolation LayoutDirection Length LengthExpr LinearStop
        ListStylePosition ListStyleType MaskImage MaskMode MediaContrast MediaOrientation MediaPointer
        MediaQuery Overflow OverflowAnchor OverflowWrap OverscrollBehavior PlatformKind
        PointerCaptureMode PointerEvents Position RepeatCount Rgba SafeAreaEdge ScrollSnapAlign
        ScrollSnapAxis ScrollSnapStop ScrollSnapStrictness Scrollbars SemanticColor SemanticRadius
        SemanticShadow
        SemanticTextSize StructuralFlags TargetStateMatch TextAlign TextDecoration
        TextDecorationStyle TextOverflow TextTransform TextWrap TokenId TouchAction TransformStyle UserSelect
        VerticalAlign Visibility WhiteSpace;
    large: FilterList PendingStylePatch RulePredicate TypedStyle;
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Self::Float(v)
    }
}

impl From<(f32, f32)> for Value {
    fn from((a, b): (f32, f32)) -> Self {
        Self::List(vec![a.into(), b.into()])
    }
}

impl From<Cow<'static, str>> for Value {
    fn from(v: Cow<'static, str>) -> Self {
        Self::Str(v.into_owned())
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        Self::Option(v.map(|v| Box::new(v.into())))
    }
}

macro_rules! plain_args {
    ($($variant:ident($ty:ty) = $kind:literal;)*) => {$(
        impl Arg for $ty {
            const KIND: &'static str = $kind;
            fn of(value: Value) -> Result<Self, Value> {
                match value { Value::$variant(v) => Ok(v), other => Err(other) }
            }
        }
    )*};
}

plain_args! {
    Bool(bool) = "bool";
    Float(f32) = "f32";
    Str(String) = "str";
    Shadows(Arc<[BoxShadow]>) = "Arc<[BoxShadow]>";
}

macro_rules! integer_args {
    ($($ty:ident)*) => {$(
        impl Arg for $ty {
            const KIND: &'static str = stringify!($ty);
            fn of(value: Value) -> Result<Self, Value> {
                match value {
                    Value::Int(v) => v.try_into().map_err(|_| value),
                    other => Err(other),
                }
            }
        }
    )*};
}

integer_args! { u8 u16 u32 u64 usize i8 i16 i32 i64 isize }

impl Arg for Value {
    const KIND: &'static str = "value";
    fn of(value: Value) -> Result<Self, Value> {
        Ok(value)
    }
}

impl<T: Arg> Arg for Vec<T> {
    const KIND: &'static str = "list";
    fn of(value: Value) -> Result<Self, Value> {
        match value {
            Value::List(items) => items.into_iter().map(T::of).collect(),
            other => Err(other),
        }
    }
}

impl<T: Arg, const N: usize> Arg for [T; N] {
    const KIND: &'static str = "array";
    fn of(value: Value) -> Result<Self, Value> {
        Vec::<T>::of(value)?.try_into().map_err(|items: Vec<T>| Value::Int(items.len() as i64))
    }
}

impl<T: Arg> Arg for Option<T> {
    const KIND: &'static str = "Option";
    fn of(value: Value) -> Result<Self, Value> {
        match value {
            Value::Option(v) => v.map(|v| T::of(*v)).transpose(),
            other => Err(other),
        }
    }
}

/// Arguments of one call, taken in order.
pub(super) struct Args(std::vec::IntoIter<Value>);

impl Args {
    pub(super) fn new(values: Vec<Value>) -> Self {
        Self(values.into_iter())
    }

    pub(super) fn next<T: Arg>(&mut self) -> Result<T, RunError> {
        let value = self.0.next().ok_or_else(|| RunError(format!("expected {}, found nothing", T::KIND)))?;
        T::of(value).map_err(|other| unexpected(T::KIND, &other))
    }

    /// An error when an argument is left.
    pub(super) fn end(&mut self) -> Result<(), RunError> {
        match self.0.next() {
            None => Ok(()),
            Some(extra) => Err(unexpected("nothing more", &extra)),
        }
    }
}
