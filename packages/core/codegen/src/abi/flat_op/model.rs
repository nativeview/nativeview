//! Validation and view-model construction for [`FlatOpStreamModel`].

use std::collections::{BTreeMap, BTreeSet};

use nativeview_codec::{FlatOpFieldType, FlatOpStreamDesc};
use nativeview_hash::Key64;

use super::{
    FlatOpArg, FlatOpArgKind, FlatOpModel, FlatOpPointSliceField, FlatOpScalarField,
    FlatOpScopeModel, FlatOpSliceLimit, FlatOpStep, FlatOpStrSliceField, FlatOpStreamModel,
    ScalarKind, ScopeRole,
};
use crate::abi::model::U64Split;
use crate::abi::spell;
use crate::error::CodegenError;

/// Upper bound on wire element/op/depth/string byte counts so `count * 8` and `(bytes + 3) & ~3`
/// always fit signed 32-bit `int` across Java, Dart, Swift (`arm64_32`), C++, and TypeScript
/// without overflow.
const MAX_SAFE_COUNT: u32 = 0x0FFF_FFFF;

/// Reserved words across C++, Swift, Java, Dart, and TypeScript that cannot be op or field names.
const RESERVED_NAMES: &[&str] = &[
    "abstract", "as", "assert", "async", "auto", "await", "bool", "boolean", "break", "byte",
    "case", "catch", "char", "class", "const", "continue", "debugger", "default", "defer",
    "deinit", "delete", "do", "double", "else", "enum", "export", "extends", "extension",
    "extern", "fallthrough", "false", "final", "finally", "float", "for", "func", "function",
    "goto", "guard", "if", "implements", "import", "in", "init", "inline", "inout", "instanceof",
    "int", "interface", "internal", "is", "let", "long", "mutating", "namespace", "native", "new",
    "nil", "noexcept", "none", "null", "nullptr", "operator", "override", "package", "private",
    "protected", "protocol", "public", "register", "repeat", "rethrow", "rethrows", "return",
    "self", "short", "signed", "sizeof", "static", "struct", "subscript", "super", "switch",
    "synchronized", "template", "this", "throw", "throws", "transient", "true", "try",
    "typealias", "typedef", "typename", "typeof", "union", "unsigned", "using", "var", "virtual",
    "void", "volatile", "where", "while", "with", "yield",
];

impl<'a> FlatOpStreamModel<'a> {
    /// Validates `desc` up-front so every target language compiles cleanly without runtime escapes.
    pub(super) fn new(desc: &'a FlatOpStreamDesc) -> Result<Self, CodegenError> {
        let err = |msg: String| {
            CodegenError::validation(format!("flat op stream `{}`: {msg}", desc.name))
        };

        if !is_pascal_ident(desc.name) {
            return Err(err("name must match `[A-Z][A-Za-z0-9]*`".into()));
        }
        if desc.kind_name.is_empty() || !desc.kind_name.split('.').all(is_snake_ident) {
            return Err(err(format!(
                "kind_name `{}` must be dot-separated `[a-z][a-z0-9_]*` segments",
                desc.kind_name
            )));
        }
        if !is_screaming_ident(desc.max_ops_const_name) {
            return Err(err(format!(
                "max_ops_const_name `{}` must match `[A-Z][A-Z0-9_]*`",
                desc.max_ops_const_name
            )));
        }
        if desc.max_ops == 0 || desc.max_ops > MAX_SAFE_COUNT {
            return Err(err(format!(
                "max_ops {} must be in 1..={MAX_SAFE_COUNT}",
                desc.max_ops
            )));
        }
        if desc.ops.is_empty() {
            return Err(err("must declare at least one operation".into()));
        }

        let mut header = Vec::with_capacity(desc.header.len());
        let mut seen_header = BTreeSet::new();
        let mut has_color = false;
        for (idx, field) in desc.header.iter().enumerate() {
            let camel = spell::camel(field.name);
            if !is_snake_ident(field.name)
                || RESERVED_NAMES.contains(&field.name)
                || RESERVED_NAMES.contains(&camel.as_str())
                || field.name == "op_count"
            {
                return Err(err(format!(
                    "header field `{}` must match `[a-z][a-z0-9_]*` and avoid reserved names",
                    field.name
                )));
            }
            if !seen_header.insert(camel.clone()) {
                return Err(err(format!("duplicate or colliding header field `{}`", field.name)));
            }
            let Some(kind) = ScalarKind::of(field.ty) else {
                return Err(err(format!(
                    "header field `{}` must be a one-word scalar (no Point2Slice or StrSlice)",
                    field.name
                )));
            };
            has_color |= kind.is_color();
            header.push(FlatOpScalarField {
                name: field.name,
                camel,
                byte_offset: 4 + idx * 4,
                arg_index: idx,
                kind,
            });
        }
        let header_bytes = 4 + header.len() * 4;

        let mut seen_op_names = BTreeSet::new();
        let mut seen_opcodes = BTreeSet::new();
        let mut slice_limit_map: BTreeMap<&'a str, u32> = BTreeMap::new();
        let mut slice_limits = Vec::new();
        let mut ops = Vec::with_capacity(desc.ops.len());
        let mut has_point_slice = false;
        let mut has_str_slice = false;

        let stream_snake = spell::snake(desc.name);
        if RESERVED_NAMES.contains(&stream_snake.as_str()) {
            return Err(err(format!(
                "stream name `{}` collides with a reserved keyword",
                desc.name
            )));
        }

        for op in desc.ops {
            if !is_pascal_ident(op.name) {
                return Err(err(format!("op `{}` must match `[A-Z][A-Za-z0-9]*`", op.name)));
            }
            let op_snake = spell::snake(op.name);
            let op_camel = spell::camel(op.name);
            if RESERVED_NAMES.contains(&op_snake.as_str())
                || RESERVED_NAMES.contains(&op_camel.as_str())
            {
                return Err(err(format!(
                    "op `{}` collides with a reserved keyword",
                    op.name
                )));
            }
            if !seen_op_names.insert(op.name) {
                return Err(err(format!("duplicate op name `{}`", op.name)));
            }
            if op.opcode == 0 || op.opcode > i32::MAX as u32 {
                return Err(err(format!(
                    "op `{}` opcode {} must be in 1..={}",
                    op.name,
                    op.opcode,
                    i32::MAX
                )));
            }
            if !seen_opcodes.insert(op.opcode) {
                return Err(err(format!("duplicate opcode {} on `{}`", op.opcode, op.name)));
            }

            let mut seen_fields = BTreeSet::new();
            let mut scalars = Vec::new();
            let mut str_slices = Vec::new();
            let mut point_slice = None;
            let mut non_point_args = Vec::new();
            let mut steps = Vec::with_capacity(op.fields.len());

            for (idx, field) in op.fields.iter().enumerate() {
                if !is_snake_ident(field.name) {
                    return Err(err(format!(
                        "op `{}` field `{}` must match `[a-z][a-z0-9_]*`",
                        op.name, field.name
                    )));
                }
                let camel = spell::camel(field.name);
                if RESERVED_NAMES.contains(&field.name)
                    || RESERVED_NAMES.contains(&camel.as_str())
                {
                    return Err(err(format!(
                        "op `{}` field `{}` collides with a reserved keyword",
                        op.name, field.name
                    )));
                }
                if !seen_fields.insert(camel.clone()) {
                    return Err(err(format!(
                        "op `{}` has duplicate or colliding field `{}`",
                        op.name, field.name
                    )));
                }
                let byte_offset = idx * 4;
                if let Some(kind) = ScalarKind::of(field.ty) {
                    let arg_index = non_point_args.len();
                    has_color |= kind.is_color();
                    let scalar = FlatOpScalarField {
                        name: field.name,
                        camel: camel.clone(),
                        byte_offset,
                        arg_index,
                        kind,
                    };
                    non_point_args.push(FlatOpArg {
                        camel,
                        arg_index,
                        kind: FlatOpArgKind::Scalar(kind),
                    });
                    steps.push(FlatOpStep::Scalar(scalar.clone()));
                    scalars.push(scalar);
                    continue;
                }
                match field.ty {
                    FlatOpFieldType::StrSlice { max_bytes } => {
                        if max_bytes == 0 || max_bytes > MAX_SAFE_COUNT {
                            return Err(err(format!(
                                "op `{}` StrSlice field `{}` max_bytes {max_bytes} must be in 1..={MAX_SAFE_COUNT}",
                                op.name, field.name
                            )));
                        }
                        let arg_index = non_point_args.len();
                        has_str_slice = true;
                        let s = FlatOpStrSliceField {
                            name: field.name,
                            camel: camel.clone(),
                            arg_index,
                            max_bytes,
                        };
                        non_point_args.push(FlatOpArg {
                            camel,
                            arg_index,
                            kind: FlatOpArgKind::Str,
                        });
                        steps.push(FlatOpStep::StrSlice(s.clone()));
                        str_slices.push(s);
                    }
                    FlatOpFieldType::Point2Slice {
                        max_len,
                        max_const_name,
                        coord_constraint,
                    } => {
                        if idx + 1 != op.fields.len() {
                            return Err(err(format!(
                                "op `{}` Point2Slice field `{}` must be the final field",
                                op.name, field.name
                            )));
                        }
                        if !is_screaming_ident(max_const_name) {
                            return Err(err(format!(
                                "op `{}` max_const_name `{max_const_name}` must match `[A-Z][A-Z0-9_]*`",
                                op.name
                            )));
                        }
                        if max_len == 0 || max_len > MAX_SAFE_COUNT {
                            return Err(err(format!(
                                "op `{}` max_len {max_len} must be in 1..={MAX_SAFE_COUNT}",
                                op.name
                            )));
                        }
                        if max_const_name == desc.max_ops_const_name {
                            return Err(err(format!(
                                "slice limit `{max_const_name}` collides with max_ops_const_name"
                            )));
                        }
                        match slice_limit_map.get(max_const_name) {
                            Some(&prev) if prev != max_len => {
                                return Err(err(format!(
                                    "slice limit `{max_const_name}` defined with conflicting max_len ({prev} vs {max_len})"
                                )));
                            }
                            None => {
                                slice_limit_map.insert(max_const_name, max_len);
                                slice_limits.push(FlatOpSliceLimit {
                                    screaming: max_const_name,
                                    pascal: screaming_to_pascal(max_const_name),
                                    camel: spell::camel(max_const_name),
                                    max_len,
                                });
                            }
                            Some(_) => {}
                        }
                        has_point_slice = true;
                        let ps = FlatOpPointSliceField {
                            name: field.name,
                            camel,
                            count_byte_offset: byte_offset,
                            max_const_screaming: max_const_name,
                            max_const_pascal: screaming_to_pascal(max_const_name),
                            max_const_camel: spell::camel(max_const_name),
                            coord_kind: ScalarKind::F32(coord_constraint),
                        };
                        steps.push(FlatOpStep::Point2Slice(ps.clone()));
                        point_slice = Some(ps);
                    }
                    FlatOpFieldType::U32
                    | FlatOpFieldType::ColorRgba
                    | FlatOpFieldType::F32(_) => {
                        unreachable!("scalar variants handled above")
                    }
                }
            }

            if point_slice.is_some() && seen_fields.contains("count") {
                return Err(err(format!(
                    "op `{}` with Point2Slice cannot declare a field named `count` (collides with Start callback `count` parameter)",
                    op.name
                )));
            }

            let fixed_bytes = op.fields.len() * 4;
            let scope_role = match desc.scope {
                Some(s) if op.opcode == s.push_opcode => ScopeRole::Push,
                Some(s) if op.opcode == s.pop_opcode => ScopeRole::Pop,
                _ => ScopeRole::None,
            };

            ops.push(FlatOpModel {
                name: op.name,
                snake: op_snake,
                camel: op_camel,
                screaming: spell::screaming(op.name),
                opcode: op.opcode,
                scope_role,
                scalars,
                str_slices,
                point_slice,
                non_point_args,
                steps,
                fixed_bytes,
            });
        }

        let scope = match desc.scope {
            None => None,
            Some(s) => {
                if !is_screaming_ident(s.limit_name) {
                    return Err(err(format!(
                        "scope limit_name `{}` must match `[A-Z][A-Z0-9_]*`",
                        s.limit_name
                    )));
                }
                if s.max_depth == 0 || s.max_depth > MAX_SAFE_COUNT {
                    return Err(err(format!(
                        "scope max_depth {} must be in 1..={MAX_SAFE_COUNT}",
                        s.max_depth
                    )));
                }
                if s.limit_name == desc.max_ops_const_name
                    || slice_limit_map.contains_key(s.limit_name)
                {
                    return Err(err(format!(
                        "scope limit_name `{}` collides with another limit constant",
                        s.limit_name
                    )));
                }
                if s.push_opcode == s.pop_opcode {
                    return Err(err("scope push_opcode and pop_opcode must differ".into()));
                }
                let push_op = ops
                    .iter()
                    .find(|o| o.opcode == s.push_opcode)
                    .ok_or_else(|| err(format!("scope push_opcode {} not declared", s.push_opcode)))?;
                if push_op.has_point_slice() {
                    return Err(err(format!(
                        "scope push op `{}` cannot contain a Point2Slice",
                        push_op.name
                    )));
                }
                let pop_op = ops
                    .iter()
                    .find(|o| o.opcode == s.pop_opcode)
                    .ok_or_else(|| err(format!("scope pop_opcode {} not declared", s.pop_opcode)))?;
                if pop_op.fixed_bytes != 0 || pop_op.has_point_slice() || pop_op.has_str_slice() {
                    return Err(err(format!(
                        "scope pop op `{}` must have zero fields so unwind can invoke it without arguments",
                        pop_op.name
                    )));
                }
                Some(FlatOpScopeModel {
                    limit_screaming: s.limit_name,
                    limit_pascal: screaming_to_pascal(s.limit_name),
                    limit_camel: spell::camel(s.limit_name),
                    max_depth: s.max_depth,
                    pop_pascal: pop_op.name,
                    pop_snake: pop_op.snake.clone(),
                })
            }
        };

        Ok(Self {
            name: desc.name,
            snake: stream_snake,
            screaming: spell::screaming(desc.name),
            kind_name: desc.kind_name,
            kind: U64Split::new(Key64::of(desc.kind_name).0),
            max_ops_screaming: desc.max_ops_const_name,
            max_ops_pascal: screaming_to_pascal(desc.max_ops_const_name),
            max_ops_camel: spell::camel(desc.max_ops_const_name),
            max_ops: desc.max_ops,
            slice_limits,
            header,
            header_bytes,
            has_point_slice,
            has_str_slice,
            has_color,
            scope,
            ops,
        })
    }
}

fn screaming_to_pascal(s: &str) -> String {
    let mut out = spell::camel(s);
    if let Some(first) = out.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    out
}

fn is_pascal_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

fn is_snake_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_screaming_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}
