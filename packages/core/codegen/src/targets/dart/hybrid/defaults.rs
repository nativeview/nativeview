//! Default-value classification and expression helpers for Dart hybrid codegen.

use std::collections::BTreeSet;

use crate::naming::{dart_ident, escape_dart_single_quoted_string};
use crate::schema::hybrid::{
    DefaultLiteral, HybridDefaultValue, HybridFileSpec, HybridStructSpec, HybridType,
};

use super::type_helpers::dart_type;

/// Matches Swift/Kotlin defaultability: every scalar, string, bytes, enum, optional, vec,
/// value, fixed array of defaultables, and struct of defaultables has a default; tagged enums,
/// serializable handles, and recursive `Box<Self>` cycles remain required.
pub(super) fn dart_type_has_default(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    dart_type_has_default_inner(ty, spec, &mut BTreeSet::new())
}

fn dart_type_has_default_inner<'a>(
    ty: &'a HybridType,
    spec: &'a HybridFileSpec,
    visited: &mut BTreeSet<&'a str>,
) -> bool {
    match ty {
        HybridType::TaggedEnum(_) => false,
        HybridType::Handle(name) => !spec.is_serializable_handle(name),
        HybridType::Box(inner) | HybridType::FixedArray { elem: inner, .. } => {
            dart_type_has_default_inner(inner, spec, visited)
        }
        HybridType::Struct(name) => {
            if !visited.insert(name.as_str()) {
                return false;
            }
            let ok = spec.find_struct(name).is_some_and(|s| {
                s.fields
                    .iter()
                    .all(|f| dart_type_has_default_inner(&f.ty, spec, visited))
            });
            visited.remove(name.as_str());
            ok
        }
        _ => true,
    }
}

/// Whether a Dart struct's generated constructor can be `const`: true when every field that
/// receives a default has a compile-time `const` default expression (required fields need no
/// default and remain compatible with `const`).
pub(super) fn dart_struct_is_const(s: &HybridStructSpec, spec: &HybridFileSpec) -> bool {
    let mut visited = BTreeSet::new();
    visited.insert(s.name.as_str());
    dart_struct_is_const_inner(s, spec, &mut visited)
}

fn dart_struct_is_const_inner<'a>(
    s: &'a HybridStructSpec,
    spec: &'a HybridFileSpec,
    visited: &mut BTreeSet<&'a str>,
) -> bool {
    s.fields.iter().all(|f| {
        !dart_type_has_default(&f.ty, spec) || dart_is_const_expr_inner(&f.ty, None, spec, visited)
    })
}

pub(super) fn dart_is_const_expr(
    ty: &HybridType,
    def: Option<&HybridDefaultValue>,
    spec: &HybridFileSpec,
) -> bool {
    dart_is_const_expr_inner(ty, def, spec, &mut BTreeSet::new())
}

fn dart_is_const_expr_inner<'a>(
    ty: &'a HybridType,
    def: Option<&HybridDefaultValue>,
    spec: &'a HybridFileSpec,
    visited: &mut BTreeSet<&'a str>,
) -> bool {
    if matches!(ty, HybridType::Optional(_)) {
        return match def {
            None | Some(HybridDefaultValue::None) => true,
            Some(_) => matches!(
                ty,
                HybridType::Optional(inner) if dart_is_const_expr_inner(inner, def, spec, visited)
            ),
        };
    }
    match ty {
        HybridType::Bool
        | HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::F32
        | HybridType::F64
        | HybridType::String
        | HybridType::Enum(_)
        | HybridType::Vec(_) => true,
        HybridType::FixedArray { elem, len } => {
            *len <= 64 && dart_is_const_expr_inner(elem, None, spec, visited)
        }
        HybridType::Box(inner) => dart_is_const_expr_inner(inner, None, spec, visited),
        HybridType::Struct(name) => {
            if !dart_type_has_default(ty, spec) || !visited.insert(name.as_str()) {
                return false;
            }
            let ok = spec
                .find_struct(name)
                .is_some_and(|s| dart_struct_is_const_inner(s, spec, visited));
            visited.remove(name.as_str());
            ok
        }
        _ => false,
    }
}

pub(super) fn dart_default_value(
    ty: &HybridType,
    def: Option<&HybridDefaultValue>,
    spec: &HybridFileSpec,
) -> String {
    dart_default_value_ctx(ty, def, spec, false)
}

fn dart_default_value_ctx(
    ty: &HybridType,
    def: Option<&HybridDefaultValue>,
    spec: &HybridFileSpec,
    in_const: bool,
) -> String {
    if let Some(d) = def {
        if let HybridType::Optional(inner) = ty {
            return match d {
                HybridDefaultValue::None => "null".to_string(),
                other => dart_default_value_ctx(inner, Some(other), spec, in_const),
            };
        }
        return match d.literal(ty) {
            DefaultLiteral::Scalar(lit) => lit,
            DefaultLiteral::String(s) => format!("'{}'", escape_dart_single_quoted_string(s)),
            DefaultLiteral::EnumVariant { enum_name, variant } => {
                format!("{enum_name}.{}", dart_ident(variant))
            }
            DefaultLiteral::None => "null".to_string(),
        };
    }

    match ty {
        HybridType::Bool => "false".to_string(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64 => "0".to_string(),
        HybridType::F32 | HybridType::F64 => "0.0".to_string(),
        HybridType::String => "''".to_string(),
        HybridType::Bytes => "Uint8List(0)".to_string(),
        HybridType::Optional(_) => "null".to_string(),
        HybridType::Vec(inner) => {
            let kw = if in_const { "" } else { "const " };
            format!("{kw}<{}>[]", dart_type(inner))
        }
        HybridType::FixedArray { elem, len } => {
            if *len <= 64 && dart_is_const_expr(elem, None, spec) {
                let elem_def = dart_default_value_ctx(elem, None, spec, true);
                let items: Vec<&str> = std::iter::repeat_n(elem_def.as_str(), *len).collect();
                let kw = if in_const { "" } else { "const " };
                format!("{kw}<{}>[{}]", dart_type(elem), items.join(", "))
            } else {
                format!(
                    "List<{}>.generate({len}, (_) => {})",
                    dart_type(elem),
                    dart_default_value_ctx(elem, None, spec, false),
                )
            }
        }
        HybridType::Struct(name) => {
            let is_const = spec
                .find_struct(name)
                .is_some_and(|s| dart_type_has_default(ty, spec) && dart_struct_is_const(s, spec));
            if is_const && !in_const {
                format!("const {name}()")
            } else {
                format!("{name}()")
            }
        }
        HybridType::Enum(name) => {
            if let Some(first) = spec.find_enum(name).and_then(|e| e.variants.first()) {
                format!("{name}.{}", dart_ident(&first.name))
            } else {
                format!("{name}.fromRaw(0)")
            }
        }
        HybridType::Value => "DynamicValue.nullValue".to_string(),
        HybridType::Handle(name) => format!("{name}(0)"),
        HybridType::Box(inner) => dart_default_value_ctx(inner, None, spec, in_const),
        HybridType::ConstPtr(_) | HybridType::MutPtr(_) => "ffi.nullptr".to_string(),
        HybridType::Void | HybridType::TaggedEnum(_) | HybridType::Result { .. } => {
            "null".to_string()
        }
    }
}
