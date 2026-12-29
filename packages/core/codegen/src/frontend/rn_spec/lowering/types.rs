//! Type-expression and parameter lowering for React Native TypeScript/Flow specs.

use super::super::calls::strip_nullability;
use super::super::*;
use super::unqualified;

impl Parser {
    pub(in crate::frontend::rn_spec) fn resolve_params(
        &self,
        params: &[RawParam],
    ) -> Result<Vec<ParamSpec>, CodegenError> {
        let mut out = Vec::with_capacity(params.len());
        for p in params {
            let mut seen = HashSet::new();
            let param_type = self.resolve_type_expr(&p.ty, &mut seen)?;
            out.push(ParamSpec {
                name: p.name.clone(),
                param_type,
                optional: p.optional,
            });
        }
        Ok(out)
    }

    pub(in crate::frontend::rn_spec) fn resolve_type_expr(
        &self,
        expr: &TypeExpr,
        seen: &mut HashSet<String>,
    ) -> Result<PropType, CodegenError> {
        match expr {
            TypeExpr::Nullable(inner) => self.resolve_type_expr(inner, seen),
            TypeExpr::Array(item) => Ok(PropType::Array {
                item: Box::new(self.resolve_type_expr(item, seen)?),
            }),
            TypeExpr::Null | TypeExpr::Undefined | TypeExpr::Void => Ok(PropType::Void),
            TypeExpr::StringLit(s) => Ok(PropType::StringEnum {
                variants: vec![s.clone()],
            }),
            TypeExpr::IntLit(i) => Ok(PropType::IntEnum {
                variants: vec![*i as i32],
            }),
            TypeExpr::FloatLit(_) => Ok(PropType::Float),
            TypeExpr::BoolLit(_) => Ok(PropType::Bool),
            TypeExpr::Unknown => Ok(PropType::Mixed),
            TypeExpr::Function { params, .. } => Ok(PropType::Callback {
                params: self.resolve_params(params)?,
            }),
            TypeExpr::Object { members, .. } => {
                let mut fields = Vec::new();
                for m in members {
                    if let RawMember::Property {
                        name,
                        optional,
                        ty,
                        ..
                    } = m
                    {
                        let (inner, nullable) = strip_nullability(ty);
                        let field_type = self.resolve_type_expr(inner, seen)?;
                        fields.push(ObjectField {
                            name: name.clone(),
                            field_type,
                            optional: *optional,
                            nullable,
                        });
                    }
                }
                Ok(PropType::Object { fields })
            }
            TypeExpr::Union(items) => {
                let non_null: Vec<&TypeExpr> = items
                    .iter()
                    .filter(|t| !matches!(t, TypeExpr::Null | TypeExpr::Undefined | TypeExpr::Void))
                    .collect();
                if non_null.is_empty() {
                    return Ok(PropType::Void);
                }
                if non_null.len() == 1 {
                    return self.resolve_type_expr(non_null[0], seen);
                }
                if non_null.iter().all(|t| matches!(t, TypeExpr::StringLit(_))) {
                    let variants = non_null
                        .into_iter()
                        .filter_map(|t| match t {
                            TypeExpr::StringLit(s) => Some(s.clone()),
                            _ => None,
                        })
                        .collect();
                    return Ok(PropType::StringEnum { variants });
                }
                if non_null.iter().all(|t| matches!(t, TypeExpr::IntLit(_))) {
                    let variants = non_null
                        .into_iter()
                        .filter_map(|t| match t {
                            TypeExpr::IntLit(v) => Some(*v as i32),
                            _ => None,
                        })
                        .collect();
                    return Ok(PropType::IntEnum { variants });
                }
                Ok(PropType::Mixed)
            }
            TypeExpr::Intersection(parts) => {
                let mut combined = Vec::new();
                for p in parts {
                    if let PropType::Object { fields } = self.resolve_type_expr(p, seen)? {
                        combined.extend(fields);
                    }
                }
                if combined.is_empty() {
                    Ok(PropType::Mixed)
                } else {
                    Ok(PropType::Object { fields: combined })
                }
            }
            TypeExpr::Named { name, args } => {
                match unqualified(name) {
                    "boolean" | "Boolean" => Ok(PropType::Bool),
                    "Int32" => Ok(PropType::Int32),
                    "Float" => Ok(PropType::Float),
                    "Double" | "number" | "Number" => Ok(PropType::Double),
                    "string" | "String" | "Stringish" => Ok(PropType::String),
                    "ColorValue" | "ProcessedColorValue" => Ok(PropType::Color),
                    "ImageSource" => Ok(PropType::ImageSource),
                    "PointValue" => Ok(PropType::Point),
                    "EdgeInsetsValue" => Ok(PropType::EdgeInsets),
                    "DimensionValue" => Ok(PropType::Dimension),
                    "UnsafeMixed" | "Object" | "Record" | "Mixed" | "unknown" | "any" => {
                        Ok(PropType::Mixed)
                    }
                    "Readonly" | "$ReadOnly" | "Partial" | "WithDefault" => {
                        if let Some(first) = args.first() {
                            self.resolve_type_expr(first, seen)
                        } else {
                            Ok(PropType::Mixed)
                        }
                    }
                    "ReadonlyArray" | "$ReadOnlyArray" | "Array" => {
                        let item = if let Some(first) = args.first() {
                            self.resolve_type_expr(first, seen)?
                        } else {
                            PropType::Mixed
                        };
                        Ok(PropType::Array {
                            item: Box::new(item),
                        })
                    }
                    "Promise" => {
                        let inner = if let Some(first) = args.first() {
                            self.resolve_type_expr(first, seen)?
                        } else {
                            PropType::Void
                        };
                        Ok(PropType::Promise {
                            inner: Box::new(inner),
                        })
                    }
                    _ => {
                        if seen.contains(name) {
                            return Ok(PropType::Mixed);
                        }
                        if let Some(alias) = self.type_aliases.get(name) {
                            seen.insert(name.clone());
                            let resolved = self.resolve_type_expr(alias, seen)?;
                            seen.remove(name);
                            return Ok(resolved);
                        }
                        if let Some(iface) = self.interfaces.get(name) {
                            seen.insert(name.clone());
                            let mut fields = Vec::new();
                            for m in &iface.members {
                                if let RawMember::Property {
                                    name: fname,
                                    optional,
                                    ty,
                                    ..
                                } = m
                                {
                                    let (inner, nullable) = strip_nullability(ty);
                                    let field_type = self.resolve_type_expr(inner, seen)?;
                                    fields.push(ObjectField {
                                        name: fname.clone(),
                                        field_type,
                                        optional: *optional,
                                        nullable,
                                    });
                                }
                            }
                            seen.remove(name);
                            return Ok(PropType::Object { fields });
                        }
                        Ok(PropType::Mixed)
                    }
                }
            }
        }
    }
}
