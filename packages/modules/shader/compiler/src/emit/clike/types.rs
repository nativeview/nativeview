//! Type, declaration, zero-initializer, constant, and literal formatting for the C-like emitter.

use naga::proc::{IndexableLength, TypeResolution};
use naga::{Expression, Handle, Literal, Scalar, ScalarKind, Type, TypeInner, UnaryOperator};

use crate::CompileError;
use crate::emit::clike::{ClikeContext, ClikeDialect};

impl<D: ClikeDialect> ClikeContext<'_, D> {
    pub(crate) fn format_type_handle(&self, ty_h: Handle<Type>) -> Result<String, CompileError> {
        self.format_type_inner(&self.module.types[ty_h].inner, Some(ty_h))
    }

    pub(crate) fn format_type_resolution(
        &self,
        res: &TypeResolution,
    ) -> Result<String, CompileError> {
        match res {
            TypeResolution::Handle(h) => self.format_type_handle(*h),
            TypeResolution::Value(inner) => self.format_type_inner(inner, None),
        }
    }

    pub(crate) fn format_type_inner(
        &self,
        inner: &TypeInner,
        ty_h: Option<Handle<Type>>,
    ) -> Result<String, CompileError> {
        match inner {
            TypeInner::Scalar(s) => self
                .dialect
                .scalar_type(*s)
                .map(str::to_owned)
                .map_err(|m| self.err(m)),
            TypeInner::Vector { size, scalar } => self
                .dialect
                .vector_type(*size, *scalar)
                .map(str::to_owned)
                .map_err(|m| self.err(m)),
            TypeInner::Matrix {
                columns,
                rows,
                scalar,
            } => {
                if scalar.kind != ScalarKind::Float || scalar.width != 4 {
                    return Err(self.err(format!("unsupported matrix scalar {scalar:?}")));
                }
                self.dialect
                    .matrix_type(*columns, *rows)
                    .map(str::to_owned)
                    .map_err(|m| self.err(m))
            }
            TypeInner::Struct { .. } => {
                let Some(h) = ty_h else {
                    return Err(self.err("anonymous struct type without handle"));
                };
                Ok(self.type_name(h))
            }
            TypeInner::Array { base, size, .. } => {
                if matches!(self.module.types[*base].inner, TypeInner::Array { .. }) {
                    return Err(self.err(
                        "nested arrays (array of arrays) are not supported in SkSL / GLSL ES 3.00",
                    ));
                }
                let len = match size.resolve(self.module.to_ctx()) {
                    Ok(IndexableLength::Known(n)) => n,
                    _ => return Err(self.err("runtime-sized arrays are not supported")),
                };
                let elem = self.format_type_handle(*base)?;
                Ok(format!("{elem}[{len}]"))
            }
            other => Err(self.err(format!("unsupported type {other:?}"))),
        }
    }

    pub(crate) fn format_var_decl(
        &self,
        ty_h: Handle<Type>,
        name: &str,
    ) -> Result<String, CompileError> {
        self.format_inner_decl(&self.module.types[ty_h].inner, Some(ty_h), name)
    }

    pub(crate) fn format_resolution_decl(
        &self,
        res: &TypeResolution,
        name: &str,
    ) -> Result<String, CompileError> {
        match res {
            TypeResolution::Handle(h) => self.format_var_decl(*h, name),
            TypeResolution::Value(inner) => self.format_inner_decl(inner, None, name),
        }
    }

    fn format_inner_decl(
        &self,
        inner: &TypeInner,
        ty_h: Option<Handle<Type>>,
        name: &str,
    ) -> Result<String, CompileError> {
        if let TypeInner::Array { base, size, .. } = inner {
            if matches!(self.module.types[*base].inner, TypeInner::Array { .. }) {
                return Err(self.err(
                    "nested arrays (array of arrays) are not supported in SkSL / GLSL ES 3.00",
                ));
            }
            let len = match size.resolve(self.module.to_ctx()) {
                Ok(IndexableLength::Known(n)) => n,
                _ => return Err(self.err("runtime-sized arrays are not supported")),
            };
            let elem = self.format_type_handle(*base)?;
            return Ok(format!("{elem} {name}[{len}]"));
        }
        let ty_str = self.format_type_inner(inner, ty_h)?;
        Ok(format!("{ty_str} {name}"))
    }

    pub(crate) fn format_zero_value(&self, ty_h: Handle<Type>) -> Result<String, CompileError> {
        match &self.module.types[ty_h].inner {
            TypeInner::Scalar(s) => {
                // Validate scalar is supported by dialect (e.g. reject u32 in SkSL).
                self.dialect.scalar_type(*s).map_err(|m| self.err(m))?;
                Ok(format_zero_scalar(*s, self.dialect.supports_uint()))
            }
            TypeInner::Vector { size, scalar } => {
                let vty = self
                    .dialect
                    .vector_type(*size, *scalar)
                    .map_err(|m| self.err(m))?;
                let z = format_zero_scalar(*scalar, self.dialect.supports_uint());
                Ok(format!("{vty}({z})"))
            }
            TypeInner::Matrix {
                columns,
                rows,
                scalar,
            } => {
                if scalar.kind != ScalarKind::Float || scalar.width != 4 {
                    return Err(self.err(format!("unsupported matrix scalar {scalar:?}")));
                }
                let mty = self
                    .dialect
                    .matrix_type(*columns, *rows)
                    .map_err(|m| self.err(m))?;
                Ok(format!("{mty}(0.0)"))
            }
            TypeInner::Struct { members, .. } => {
                let sname = self.type_name(ty_h);
                let mut parts = Vec::with_capacity(members.len());
                for m in members {
                    parts.push(self.format_zero_value(m.ty)?);
                }
                Ok(format!("{sname}({})", parts.join(", ")))
            }
            TypeInner::Array { base, size, .. } => {
                if !self.dialect.supports_array_constructors() {
                    return Err(self.err(
                        "SkSL ES2 does not support inline array constructor expressions (such as structs containing arrays)",
                    ));
                }
                if matches!(self.module.types[*base].inner, TypeInner::Array { .. }) {
                    return Err(self.err(
                        "nested arrays (array of arrays) are not supported in SkSL / GLSL ES 3.00",
                    ));
                }
                let len = match size.resolve(self.module.to_ctx()) {
                    Ok(IndexableLength::Known(n)) => n as usize,
                    _ => return Err(self.err("runtime-sized arrays are not supported")),
                };
                let elem_ty = self.format_type_handle(*base)?;
                let elem_zero = self.format_zero_value(*base)?;
                let mut parts = Vec::with_capacity(len);
                for _ in 0..len {
                    parts.push(elem_zero.as_str());
                }
                Ok(format!("{elem_ty}[{len}]({})", parts.join(", ")))
            }
            other => Err(self.err(format!("cannot zero-initialize type {other:?}"))),
        }
    }

    pub(crate) fn format_global_const_expr(
        &self,
        handle: Handle<Expression>,
    ) -> Result<String, CompileError> {
        match &self.module.global_expressions[handle] {
            Expression::Literal(lit) => self.format_literal(*lit),
            Expression::Constant(c) => self.format_global_const_expr(self.module.constants[*c].init),
            Expression::ZeroValue(ty_h) => self.format_zero_value(*ty_h),
            Expression::Compose { ty, components } => {
                if !self.dialect.supports_array_constructors()
                    && matches!(self.module.types[*ty].inner, TypeInner::Array { .. })
                {
                    return Err(self.err(
                        "SkSL ES2 does not support inline constant array constructor expressions",
                    ));
                }
                let ty_str = self.format_type_handle(*ty)?;
                let mut parts = Vec::with_capacity(components.len());
                for &c in components {
                    parts.push(self.format_global_const_expr(c)?);
                }
                Ok(format!("{ty_str}({})", parts.join(", ")))
            }
            Expression::Splat { size, value } => {
                let val_str = self.format_global_const_expr(*value)?;
                let scalar = infer_const_scalar(self.module, *value)?;
                let vty = self
                    .dialect
                    .vector_type(*size, scalar)
                    .map_err(|m| self.err(m))?;
                Ok(format!("{vty}({val_str})"))
            }
            Expression::Unary { op, expr } => {
                if *op == UnaryOperator::BitwiseNot && !self.dialect.supports_bitwise() {
                    return Err(self.err("SkSL ES2 does not support bitwise operator `~`"));
                }
                let inner = self.format_global_const_expr(*expr)?;
                let sym = match op {
                    UnaryOperator::Negate => "-",
                    UnaryOperator::LogicalNot => "!",
                    UnaryOperator::BitwiseNot => "~",
                };
                Ok(format!("({sym}({inner}))"))
            }
            other => Err(self.err(format!("unsupported constant expression {other:?}"))),
        }
    }

    pub(crate) fn format_literal(&self, lit: Literal) -> Result<String, CompileError> {
        match lit {
            Literal::F32(v) => Ok(format_f32_literal(v)),
            Literal::I32(v) => Ok(format_i32_literal(v)),
            Literal::U32(v) => {
                if self.dialect.supports_uint() {
                    Ok(format!("{v}u"))
                } else {
                    Err(self.err(
                        "SkSL ES2 does not support unsigned 32-bit integer literals (u32); use i32",
                    ))
                }
            }
            Literal::Bool(b) => Ok(if b { "true" } else { "false" }.to_owned()),
            other => Err(self.err(format!("unsupported literal {other:?}"))),
        }
    }
}

pub(crate) fn format_i32_literal(v: i32) -> String {
    if v == i32::MIN {
        "(-2147483647 - 1)".to_owned()
    } else {
        format!("{v}")
    }
}

fn format_zero_scalar(scalar: Scalar, supports_uint: bool) -> String {
    match scalar.kind {
        ScalarKind::Float => "0.0".to_owned(),
        ScalarKind::Sint => "0".to_owned(),
        ScalarKind::Uint => {
            if supports_uint {
                "0u".to_owned()
            } else {
                "0".to_owned()
            }
        }
        ScalarKind::Bool => "false".to_owned(),
        ScalarKind::AbstractInt | ScalarKind::AbstractFloat => "0".to_owned(),
    }
}

fn format_f32_literal(v: f32) -> String {
    if !v.is_finite() {
        return "0.0".to_owned();
    }
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_owned()
        } else {
            "0.0".to_owned()
        };
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn infer_const_scalar(
    module: &naga::Module,
    handle: Handle<Expression>,
) -> Result<Scalar, CompileError> {
    match &module.global_expressions[handle] {
        Expression::Literal(lit) => Ok(match lit {
            Literal::F32(_) => Scalar::F32,
            Literal::I32(_) => Scalar::I32,
            Literal::U32(_) => Scalar::U32,
            Literal::Bool(_) => Scalar::BOOL,
            _ => Scalar::F32,
        }),
        Expression::Constant(c) => infer_const_scalar(module, module.constants[*c].init),
        Expression::Unary { expr, .. } => infer_const_scalar(module, *expr),
        Expression::ZeroValue(ty_h) => match module.types[*ty_h].inner {
            TypeInner::Scalar(s) => Ok(s),
            _ => Ok(Scalar::F32),
        },
        _ => Ok(Scalar::F32),
    }
}
