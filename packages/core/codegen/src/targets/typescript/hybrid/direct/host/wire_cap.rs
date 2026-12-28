//! Wire buffer capacity estimation and recursive-type sizing helpers for TypeScript event encoders.

use std::collections::BTreeSet;

use crate::naming::to_camel_case;
use crate::schema::hybrid::{
    HybridFileSpec, HybridParamSpec, HybridTaggedVariantFields, HybridTaggedVariantSpec, HybridType,
};
use crate::targets::direct_model::{fixed_wire_size, wire_min_bytes};
use crate::writer::CodeWriter;

use super::super::super::bin_emitter::ts_param_ident;

#[derive(Default)]
struct CapExpr {
    fixed: usize,
    dynamic: Vec<String>,
}

impl CapExpr {
    fn from_fixed(bytes: usize) -> Self {
        Self {
            fixed: bytes,
            dynamic: Vec::new(),
        }
    }

    fn add_fixed(&mut self, bytes: usize) {
        self.fixed = self.fixed.saturating_add(bytes);
    }

    fn add_dyn(&mut self, expr: String) {
        self.dynamic.push(expr);
    }

    fn is_zero(&self) -> bool {
        self.fixed == 0 && self.dynamic.is_empty()
    }

    fn into_expr(self) -> String {
        if self.dynamic.is_empty() {
            self.fixed.to_string()
        } else if self.fixed == 0 {
            self.dynamic.join(" + ")
        } else {
            format!("{} + {}", self.fixed, self.dynamic.join(" + "))
        }
    }
}

/// Finds a feedback vertex set of recursive `Struct`/`TaggedEnum` type names reachable from
/// `params` so each cycle is sized by a named local `size<TypeName>(_v: <TypeName>): number`
/// helper instead of falling back to an under-sized minimum.
pub(super) fn collect_cyclic_types(
    params: &[HybridParamSpec],
    spec: &HybridFileSpec,
) -> BTreeSet<String> {
    let mut stack = Vec::new();
    let mut done = BTreeSet::new();
    let mut cyclic = BTreeSet::new();
    for p in params {
        collect_cyclic_in_type(&p.ty, spec, &mut stack, &mut done, &mut cyclic);
    }
    cyclic
}

fn collect_cyclic_in_type(
    ty: &HybridType,
    spec: &HybridFileSpec,
    stack: &mut Vec<String>,
    done: &mut BTreeSet<String>,
    cyclic: &mut BTreeSet<String>,
) {
    match ty {
        HybridType::Box(inner) | HybridType::Optional(inner) | HybridType::Vec(inner) => {
            collect_cyclic_in_type(inner, spec, stack, done, cyclic);
        }
        HybridType::FixedArray { elem: inner, len } => {
            if *len > 0 {
                collect_cyclic_in_type(inner, spec, stack, done, cyclic);
            }
        }
        HybridType::Struct(name) => {
            if stack.iter().any(|n| n == name) {
                cyclic.insert(name.clone());
                return;
            }
            if done.contains(name) {
                return;
            }
            if let Some(s) = spec.find_struct(name)
                && !s.is_union
            {
                stack.push(name.clone());
                for f in &s.fields {
                    collect_cyclic_in_type(&f.ty, spec, stack, done, cyclic);
                }
                stack.pop();
            }
            done.insert(name.clone());
        }
        HybridType::TaggedEnum(name) => {
            if stack.iter().any(|n| n == name) {
                cyclic.insert(name.clone());
                return;
            }
            if done.contains(name) {
                return;
            }
            if let Some(te) = spec.find_tagged_enum(name) {
                stack.push(name.clone());
                for v in &te.variants {
                    match &v.fields {
                        HybridTaggedVariantFields::Unit => {}
                        HybridTaggedVariantFields::Tuple(tys) => {
                            for t in tys {
                                collect_cyclic_in_type(t, spec, stack, done, cyclic);
                            }
                        }
                        HybridTaggedVariantFields::Struct(fields) => {
                            for f in fields {
                                collect_cyclic_in_type(&f.ty, spec, stack, done, cyclic);
                            }
                        }
                    }
                }
                stack.pop();
            }
            done.insert(name.clone());
        }
        _ => {}
    }
}

pub(super) fn emit_ts_recursive_size_helper(
    out: &mut CodeWriter,
    indent: &str,
    type_name: &str,
    spec: &HybridFileSpec,
    cyclic: &BTreeSet<String>,
) {
    writeln!(
        out,
        "{indent}function size{type_name}(_v: {type_name}): number {{"
    );
    if let Some(s) = spec.find_struct(type_name) {
        let mut cap = CapExpr::default();
        if s.is_union {
            cap.add_fixed(wire_min_bytes(
                &HybridType::Struct(type_name.to_owned()),
                spec,
            ));
        } else {
            for f in &s.fields {
                let fexpr = format!("_v.{}", to_camel_case(&f.name));
                add_ts_wire_cap(&mut cap, &fexpr, &f.ty, spec, 0, cyclic);
            }
        }
        writeln!(out, "{indent}  return {};", cap.into_expr());
    } else if let Some(te) = spec.find_tagged_enum(type_name) {
        writeln!(out, "{indent}  switch (_v.tag) {{");
        for v in &te.variants {
            let vcap = tagged_variant_cap("_v", v, spec, 0, cyclic);
            writeln!(
                out,
                "{indent}    case '{}': return {};",
                v.name,
                vcap.into_expr()
            );
        }
        writeln!(out, "{indent}    default: return 1;");
        writeln!(out, "{indent}  }}");
    } else {
        writeln!(out, "{indent}  return 0;");
    }
    writeln!(out, "{indent}}}");
}

pub(super) fn ts_event_wire_cap_expr(
    params: &[HybridParamSpec],
    spec: &HybridFileSpec,
    cyclic: &BTreeSet<String>,
) -> Option<String> {
    let mut cap = CapExpr::default();
    for p in params {
        let field = format!("ev.{}", ts_param_ident(&p.name));
        add_ts_wire_cap(&mut cap, &field, &p.ty, spec, 0, cyclic);
    }
    (!cap.is_zero()).then(|| cap.into_expr())
}

fn ts_wire_cap(
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    depth: usize,
    cyclic: &BTreeSet<String>,
) -> CapExpr {
    let mut cap = CapExpr::default();
    add_ts_wire_cap(&mut cap, expr, ty, spec, depth, cyclic);
    cap
}

fn tagged_variant_cap(
    var: &str,
    v: &HybridTaggedVariantSpec,
    spec: &HybridFileSpec,
    depth: usize,
    cyclic: &BTreeSet<String>,
) -> CapExpr {
    let mut vcap = CapExpr::from_fixed(1);
    match &v.fields {
        HybridTaggedVariantFields::Unit => {}
        HybridTaggedVariantFields::Tuple(tys) if tys.len() == 1 => {
            add_ts_wire_cap(
                &mut vcap,
                &format!("{var}.value"),
                &tys[0],
                spec,
                depth + 1,
                cyclic,
            );
        }
        HybridTaggedVariantFields::Tuple(tys) => {
            for (i, t) in tys.iter().enumerate() {
                add_ts_wire_cap(
                    &mut vcap,
                    &format!("{var}.v{i}"),
                    t,
                    spec,
                    depth + 1,
                    cyclic,
                );
            }
        }
        HybridTaggedVariantFields::Struct(fields) => {
            for f in fields {
                add_ts_wire_cap(
                    &mut vcap,
                    &format!("{var}.{}", to_camel_case(&f.name)),
                    &f.ty,
                    spec,
                    depth + 1,
                    cyclic,
                );
            }
        }
    }
    vcap
}

fn add_ts_wire_cap(
    cap: &mut CapExpr,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    depth: usize,
    cyclic: &BTreeSet<String>,
) {
    if let Some(bytes) = fixed_wire_size(ty, spec) {
        cap.add_fixed(bytes);
        return;
    }
    match ty {
        HybridType::Void
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Result { .. }
        | HybridType::Handle(_) => {}
        HybridType::Box(inner) => add_ts_wire_cap(cap, expr, inner, spec, depth, cyclic),
        HybridType::Bytes => {
            cap.add_fixed(4);
            cap.add_dyn(format!("{expr}.byteLength"));
        }
        HybridType::String => {
            // Matches `WireWriter.putStr` (`wire.ts`): <= 64 UTF-16 units unconditionally calls
            // `ensure(4 + n * 3)`; longer strings encode directly into exact UTF-8 byte length.
            cap.add_fixed(4);
            cap.add_dyn(format!(
                "({expr}.length <= 64 ? {expr}.length * 3 : _nv.utf8ByteLen({expr}))"
            ));
        }
        HybridType::Optional(inner) => {
            cap.add_fixed(1);
            let inner_cap = ts_wire_cap(expr, inner, spec, depth + 1, cyclic);
            if !inner_cap.is_zero() {
                cap.add_dyn(format!(
                    "({expr} !== null && {expr} !== void 0 ? {} : 0)",
                    inner_cap.into_expr()
                ));
            }
        }
        HybridType::Vec(inner) => {
            cap.add_fixed(4);
            if let Some(elem_fixed) = fixed_wire_size(inner, spec) {
                if elem_fixed == 1 {
                    cap.add_dyn(format!("{expr}.length"));
                } else if elem_fixed > 1 {
                    cap.add_dyn(format!("{expr}.length * {elem_fixed}"));
                }
            } else {
                let el = format!("_el{depth}");
                let acc = format!("_acc{depth}");
                let elem_cap = ts_wire_cap(&el, inner, spec, depth + 1, cyclic);
                if !elem_cap.is_zero() {
                    cap.add_dyn(format!(
                        "{expr}.reduce<number>(({acc}, {el}) => {acc} + {}, 0)",
                        elem_cap.into_expr()
                    ));
                }
            }
        }
        HybridType::FixedArray { elem, len } => {
            if *len > 0 {
                let el = format!("_el{depth}");
                let acc = format!("_acc{depth}");
                let elem_cap = ts_wire_cap(&el, elem, spec, depth + 1, cyclic);
                if !elem_cap.is_zero() {
                    cap.add_dyn(format!(
                        "{expr}.reduce<number>(({acc}, {el}) => {acc} + {}, 0)",
                        elem_cap.into_expr()
                    ));
                }
            }
        }
        HybridType::Struct(name) => {
            if cyclic.contains(name) {
                cap.add_dyn(format!("size{name}({expr})"));
                return;
            }
            if let Some(s) = spec.find_struct(name) {
                if s.is_union {
                    cap.add_fixed(wire_min_bytes(ty, spec));
                    return;
                }
                for f in &s.fields {
                    let fexpr = format!("{expr}.{}", to_camel_case(&f.name));
                    add_ts_wire_cap(cap, &fexpr, &f.ty, spec, depth + 1, cyclic);
                }
            } else {
                cap.add_fixed(wire_min_bytes(ty, spec));
            }
        }
        HybridType::TaggedEnum(name) => {
            if cyclic.contains(name) {
                cap.add_dyn(format!("size{name}({expr})"));
                return;
            }
            if let Some(te) = spec.find_tagged_enum(name) {
                let var = format!("_te{depth}");
                let arms: Vec<(&str, CapExpr)> = te
                    .variants
                    .iter()
                    .map(|v| {
                        (
                            v.name.as_str(),
                            tagged_variant_cap(&var, v, spec, depth, cyclic),
                        )
                    })
                    .collect();

                let uniform_fixed = arms.first().and_then(|(_, first)| {
                    if first.dynamic.is_empty()
                        && arms
                            .iter()
                            .all(|(_, c)| c.dynamic.is_empty() && c.fixed == first.fixed)
                    {
                        Some(first.fixed)
                    } else {
                        None
                    }
                });
                if let Some(bytes) = uniform_fixed {
                    cap.add_fixed(bytes);
                } else {
                    let cases: Vec<String> = arms
                        .into_iter()
                        .map(|(vname, vcap)| {
                            format!("case '{vname}': return {};", vcap.into_expr())
                        })
                        .collect();
                    cap.add_dyn(format!(
                        "(({var}: {name}) => {{ switch ({var}.tag) {{ {} default: return 1; }} }})({expr})",
                        cases.join(" ")
                    ));
                }
            } else {
                cap.add_fixed(wire_min_bytes(ty, spec));
            }
        }
        HybridType::Value => {
            cap.add_fixed(4);
            cap.add_dyn(format!("_nv.dynamicValueByteLen({expr})"));
        }
        // Any remaining fixed scalar/enum variants are already handled above by `fixed_wire_size`.
        _ => cap.add_fixed(wire_min_bytes(ty, spec)),
    }
}
