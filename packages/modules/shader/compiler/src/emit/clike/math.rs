//! Math, relational, and truncated float-modulo lowering for the shared C-like emitter.

use naga::{Expression, Handle, MathFunction, RelationalFunction, Scalar, TypeInner};

use crate::CompileError;
use crate::emit::clike::ClikeDialect;
use crate::emit::clike::expr::ExprWriter;

impl<D: ClikeDialect> ExprWriter<'_, '_, D> {
    pub(crate) fn write_float_modulo(&self, lhs: &str, rhs: &str) -> String {
        if self.ctx.dialect.supports_uint() {
            format!("(({lhs}) - ({rhs}) * trunc(({lhs}) / ({rhs})))")
        } else {
            format!(
                "(({lhs}) - ({rhs}) * (sign(({lhs}) / ({rhs})) * floor(abs(({lhs}) / ({rhs})))))"
            )
        }
    }

    pub(crate) fn write_relational(
        &self,
        fun: RelationalFunction,
        argument: Handle<Expression>,
    ) -> Result<String, CompileError> {
        let arg = self.write_expr(argument)?;
        let arg_ty = self.resolve_inner(argument);
        match fun {
            RelationalFunction::All => Ok(format!("all({arg})")),
            RelationalFunction::Any => Ok(format!("any({arg})")),
            RelationalFunction::IsNan => {
                if self.ctx.dialect.supports_isnan_isinf() {
                    Ok(format!("isnan({arg})"))
                } else if matches!(arg_ty, TypeInner::Vector { .. }) {
                    Ok(format!("notEqual({arg}, {arg})"))
                } else {
                    Ok(format!("(({arg}) != ({arg}))"))
                }
            }
            RelationalFunction::IsInf => {
                if self.ctx.dialect.supports_isnan_isinf() {
                    Ok(format!("isinf({arg})"))
                } else if let TypeInner::Vector { size, scalar } = arg_ty {
                    let vty = self
                        .ctx
                        .dialect
                        .vector_type(*size, *scalar)
                        .map_err(|m| self.ctx.err(m))?;
                    Ok(format!("greaterThan(abs({arg}), {vty}(3.4028234e38))"))
                } else {
                    Ok(format!("(abs({arg}) > 3.4028234e38)"))
                }
            }
        }
    }

    pub(crate) fn write_math(
        &self,
        fun: MathFunction,
        arg: Handle<Expression>,
        arg1: Option<Handle<Expression>>,
        arg2: Option<Handle<Expression>>,
        arg3: Option<Handle<Expression>>,
    ) -> Result<String, CompileError> {
        let a0 = self.write_expr(arg)?;
        let a1 = arg1.map(|h| self.write_expr(h)).transpose()?;
        let a2 = arg2.map(|h| self.write_expr(h)).transpose()?;
        let _a3 = arg3.map(|h| self.write_expr(h)).transpose()?;

        match fun {
            MathFunction::Saturate => return Ok(format!("clamp({a0}, 0.0, 1.0)")),
            MathFunction::Fma => {
                let b = a1.ok_or_else(|| self.ctx.err("fma missing arg1"))?;
                let c = a2.ok_or_else(|| self.ctx.err("fma missing arg2"))?;
                return Ok(format!("(({a0}) * ({b}) + ({c}))"));
            }
            MathFunction::Atan2 => {
                let b = a1.ok_or_else(|| self.ctx.err("atan2 missing arg1"))?;
                return Ok(format!("atan({a0}, {b})"));
            }
            MathFunction::Round if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("floor(({a0}) + 0.5)"));
            }
            MathFunction::Trunc if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("(sign({a0}) * floor(abs({a0})))"));
            }
            MathFunction::Sinh if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("(0.5 * (exp({a0}) - exp(-({a0}))))"));
            }
            MathFunction::Cosh if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("(0.5 * (exp({a0}) + exp(-({a0}))))"));
            }
            MathFunction::Tanh if !self.ctx.dialect.supports_uint() => {
                return Ok(format!(
                    "((exp(2.0 * clamp({a0}, -10.0, 10.0)) - 1.0) / (exp(2.0 * clamp({a0}, -10.0, 10.0)) + 1.0))"
                ));
            }
            MathFunction::Asinh if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("log(({a0}) + sqrt(({a0}) * ({a0}) + 1.0))"));
            }
            MathFunction::Acosh if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("log(({a0}) + sqrt(({a0}) * ({a0}) - 1.0))"));
            }
            MathFunction::Atanh if !self.ctx.dialect.supports_uint() => {
                return Ok(format!("(0.5 * log((1.0 + ({a0})) / (1.0 - ({a0}))))"));
            }
            MathFunction::Ldexp => {
                let b_h = arg1.ok_or_else(|| self.ctx.err("ldexp missing arg1"))?;
                let b = a1.ok_or_else(|| self.ctx.err("ldexp missing arg1"))?;
                let cast_ty = match self.resolve_inner(b_h) {
                    TypeInner::Vector { size, .. } => self
                        .ctx
                        .dialect
                        .vector_type(*size, Scalar::F32)
                        .map_err(|m| self.ctx.err(m))?,
                    _ => self
                        .ctx
                        .dialect
                        .scalar_type(Scalar::F32)
                        .map_err(|m| self.ctx.err(m))?,
                };
                return Ok(format!("(({a0}) * exp2({cast_ty}({b})))"));
            }
            MathFunction::Transpose | MathFunction::Determinant
                if !self.ctx.dialect.supports_es3_matrix_ops() =>
            {
                return Err(self.ctx.err(format!(
                    "SkSL ES2 does not support matrix builtin {fun:?}"
                )));
            }
            _ => {}
        }

        let name = match fun {
            MathFunction::Abs => "abs",
            MathFunction::Min => "min",
            MathFunction::Max => "max",
            MathFunction::Clamp => "clamp",
            MathFunction::Cos => "cos",
            MathFunction::Cosh => "cosh",
            MathFunction::Sin => "sin",
            MathFunction::Sinh => "sinh",
            MathFunction::Tan => "tan",
            MathFunction::Tanh => "tanh",
            MathFunction::Acos => "acos",
            MathFunction::Asin => "asin",
            MathFunction::Atan => "atan",
            MathFunction::Asinh => "asinh",
            MathFunction::Acosh => "acosh",
            MathFunction::Atanh => "atanh",
            MathFunction::Radians => "radians",
            MathFunction::Degrees => "degrees",
            MathFunction::Ceil => "ceil",
            MathFunction::Floor => "floor",
            MathFunction::Round => "round",
            MathFunction::Fract => "fract",
            MathFunction::Trunc => "trunc",
            MathFunction::Exp => "exp",
            MathFunction::Exp2 => "exp2",
            MathFunction::Log => "log",
            MathFunction::Log2 => "log2",
            MathFunction::Pow => "pow",
            MathFunction::Dot => "dot",
            MathFunction::Cross => "cross",
            MathFunction::Distance => "distance",
            MathFunction::Length => "length",
            MathFunction::Normalize => "normalize",
            MathFunction::FaceForward => "faceforward",
            MathFunction::Reflect => "reflect",
            MathFunction::Refract => "refract",
            MathFunction::Sign => "sign",
            MathFunction::Mix => "mix",
            MathFunction::Step => "step",
            MathFunction::SmoothStep => "smoothstep",
            MathFunction::Sqrt => "sqrt",
            MathFunction::InverseSqrt => "inversesqrt",
            MathFunction::Inverse => "inverse",
            MathFunction::Transpose => "transpose",
            MathFunction::Determinant => "determinant",
            other => {
                return Err(self
                    .ctx
                    .err(format!("unsupported math builtin {other:?}")));
            }
        };

        let mut args = vec![a0];
        if let Some(b) = a1 {
            args.push(b);
        }
        if let Some(c) = a2 {
            args.push(c);
        }
        Ok(format!("{name}({})", args.join(", ")))
    }
}
