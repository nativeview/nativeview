//! Expression, operator, intrinsic, swizzle, and cast lowering for the shared C-like emitter.

use std::collections::HashMap;

use naga::proc::TypeResolution;
use naga::valid::FunctionInfo;
use naga::{
    BinaryOperator, Expression, Function, Handle, LocalVariable, MathFunction, RelationalFunction,
    Scalar, ScalarKind, SwizzleComponent, Type, TypeInner, UnaryOperator, VectorSize,
};

use crate::CompileError;
use crate::emit::clike::{ClikeContext, ClikeDialect, LoopControl};
use crate::reflect::PositionInput;

pub(crate) struct ExprWriter<'a, 'b, D: ClikeDialect> {
    pub(crate) ctx: &'a ClikeContext<'b, D>,
    pub(crate) func: &'a Function,
    pub(crate) func_info: &'a FunctionInfo,
    pub(crate) is_entry: bool,
    pub(crate) arg_names: Vec<String>,
    pub(crate) local_names: HashMap<Handle<LocalVariable>, String>,
    pub(crate) baked: HashMap<Handle<Expression>, String>,
    pub(crate) use_counts: HashMap<Handle<Expression>, u32>,
    pub(crate) loop_counter: usize,
    pub(crate) switch_counter: usize,
    pub(crate) loop_stack: Vec<LoopControl>,
    pub(crate) switch_depth: usize,
}

impl<D: ClikeDialect> ExprWriter<'_, '_, D> {
    pub(crate) fn should_bake(&self, handle: Handle<Expression>) -> bool {
        if self.baked.contains_key(&handle) {
            return false;
        }
        let inner = self.resolve_inner(handle);
        if matches!(
            inner,
            TypeInner::Pointer { .. } | TypeInner::ValuePointer { .. }
        ) {
            return false;
        }
        if !self.ctx.dialect.supports_array_constructors()
            && matches!(inner, TypeInner::Array { .. })
            && matches!(
                self.func.expressions[handle],
                Expression::Compose { .. } | Expression::ZeroValue(_) | Expression::Constant(_)
            )
        {
            return true;
        }
        match &self.func.expressions[handle] {
            Expression::Literal(_)
            | Expression::Constant(_)
            | Expression::ZeroValue(_)
            | Expression::FunctionArgument(_)
            | Expression::LocalVariable(_)
            | Expression::GlobalVariable(_)
            | Expression::CallResult(_) => false,
            Expression::Load { pointer } => !self.is_uniform_access(*pointer),
            _ => {
                self.func.named_expressions.contains_key(&handle)
                    || self.use_counts.get(&handle).copied().unwrap_or(0) > 1
            }
        }
    }

    fn is_uniform_access(&self, handle: Handle<Expression>) -> bool {
        let Some(ugv) = self.ctx.contract.uniform_global else {
            return false;
        };
        match &self.func.expressions[handle] {
            Expression::GlobalVariable(h) => *h == ugv,
            Expression::AccessIndex { base, .. } | Expression::Access { base, .. } => {
                self.is_uniform_access(*base)
            }
            _ => false,
        }
    }

    fn resolve_inner(&self, handle: Handle<Expression>) -> &TypeInner {
        match &self.func_info[handle].ty {
            TypeResolution::Handle(h) => &self.ctx.module.types[*h].inner,
            TypeResolution::Value(inner) => inner,
        }
    }

    fn is_position_expr(&self, handle: Handle<Expression>) -> bool {
        if !self.is_entry {
            return false;
        }
        match self.ctx.contract.position_input {
            PositionInput::None => false,
            PositionInput::DirectArg { arg_index } => {
                matches!(self.func.expressions[handle], Expression::FunctionArgument(a) if a == arg_index)
            }
            PositionInput::StructMember {
                arg_index,
                member_index,
                ..
            } => {
                matches!(
                    self.func.expressions[handle],
                    Expression::AccessIndex { base, index }
                    if index == member_index
                        && matches!(self.func.expressions[base], Expression::FunctionArgument(a) if a == arg_index)
                )
            }
        }
    }

    pub(crate) fn write_expr(&self, handle: Handle<Expression>) -> Result<String, CompileError> {
        if let Some(name) = self.baked.get(&handle) {
            return Ok(name.clone());
        }
        if self.is_position_expr(handle) {
            let v4 = self
                .ctx
                .dialect
                .vector_type(VectorSize::Quad, Scalar::F32)
                .map_err(|m| self.ctx.err(m))?;
            let fc = self.ctx.dialect.frag_coord_ident();
            return Ok(format!("{v4}({fc}, 0.0, 1.0)"));
        }

        match &self.func.expressions[handle] {
            Expression::Literal(lit) => self.ctx.format_literal(*lit),
            Expression::Constant(c) => self
                .ctx
                .format_global_const_expr(self.ctx.module.constants[*c].init),
            Expression::ZeroValue(ty_h) => self.ctx.format_zero_value(*ty_h),
            Expression::Compose { ty, components } => {
                let ty_str = self.ctx.format_type_handle(*ty)?;
                let mut parts = Vec::with_capacity(components.len());
                for &c in components {
                    parts.push(self.write_expr(c)?);
                }
                Ok(format!("{ty_str}({})", parts.join(", ")))
            }
            Expression::Splat { size, value } => {
                let val = self.write_expr(*value)?;
                let scalar = match self.resolve_inner(*value) {
                    TypeInner::Scalar(s) => *s,
                    other => {
                        return Err(self
                            .ctx
                            .err(format!("splat operand is not a scalar: {other:?}")));
                    }
                };
                let vty = self
                    .ctx
                    .dialect
                    .vector_type(*size, scalar)
                    .map_err(|m| self.ctx.err(m))?;
                Ok(format!("{vty}({val})"))
            }
            Expression::Swizzle {
                size,
                vector,
                pattern,
            } => {
                if self.is_position_expr(*vector) {
                    let fc = self.ctx.dialect.frag_coord_ident();
                    let n = *size as usize;
                    if n == 2
                        && pattern[0] == SwizzleComponent::X
                        && pattern[1] == SwizzleComponent::Y
                    {
                        return Ok(fc.to_owned());
                    }
                    if pattern[..n]
                        .iter()
                        .all(|&c| matches!(c, SwizzleComponent::X | SwizzleComponent::Y))
                    {
                        let swiz = format_swizzle(*size, *pattern);
                        return Ok(format!("{fc}.{swiz}"));
                    }
                }
                let vec_str = self.write_expr(*vector)?;
                let swiz = format_swizzle(*size, *pattern);
                Ok(format!("({vec_str}).{swiz}"))
            }
            Expression::FunctionArgument(idx) => {
                if self.is_entry
                    && let PositionInput::StructMember {
                        arg_index,
                        struct_ty,
                        ..
                    } = self.ctx.contract.position_input
                    && *idx == arg_index
                {
                    let sname = self.ctx.type_name(struct_ty);
                    let v4 = self
                        .ctx
                        .dialect
                        .vector_type(VectorSize::Quad, Scalar::F32)
                        .map_err(|m| self.ctx.err(m))?;
                    let fc = self.ctx.dialect.frag_coord_ident();
                    return Ok(format!("{sname}({v4}({fc}, 0.0, 1.0))"));
                }
                self.arg_names
                    .get(*idx as usize)
                    .cloned()
                    .ok_or_else(|| self.ctx.err(format!("invalid argument index {idx}")))
            }
            Expression::LocalVariable(lv_h) => self
                .local_names
                .get(lv_h)
                .cloned()
                .ok_or_else(|| self.ctx.err(format!("missing local variable {lv_h:?}"))),
            Expression::GlobalVariable(gv_h) => {
                if self.ctx.contract.uniform_global == Some(*gv_h) {
                    let Some(struct_ty) = self.ctx.contract.uniform_struct_ty else {
                        return Err(self.ctx.err("uniform global missing struct type"));
                    };
                    let sname = self.ctx.type_name(struct_ty);
                    let args: Vec<String> = self
                        .ctx
                        .reflection
                        .fields
                        .iter()
                        .map(|f| self.ctx.dialect.uniform_field_expr(&f.name, f.kind))
                        .collect();
                    return Ok(format!("{sname}({})", args.join(", ")));
                }
                self.ctx
                    .global_names
                    .get(gv_h)
                    .cloned()
                    .ok_or_else(|| self.ctx.err(format!("missing global variable {gv_h:?}")))
            }
            Expression::Load { pointer } => self.write_expr(*pointer),
            Expression::Access { base, index } => {
                let b = self.write_expr(*base)?;
                let i = self.write_expr(*index)?;
                Ok(format!("({b})[{i}]"))
            }
            Expression::AccessIndex { base, index } => self.write_access_index(*base, *index),
            Expression::Unary { op, expr } => self.write_unary(*op, *expr),
            Expression::Binary { op, left, right } => self.write_binary(*op, *left, *right),
            Expression::Select {
                condition,
                accept,
                reject,
            } => self.write_select(*condition, *accept, *reject),
            Expression::Relational { fun, argument } => self.write_relational(*fun, *argument),
            Expression::Math {
                fun,
                arg,
                arg1,
                arg2,
                arg3,
            } => self.write_math(*fun, *arg, *arg1, *arg2, *arg3),
            Expression::As { expr, target } => self.write_cast(*expr, *target),
            Expression::CallResult(_) => Err(self
                .ctx
                .err("unbaked CallResult expression (missing Statement::Call)")),
            other => Err(self
                .ctx
                .err(format!("unsupported expression in portable fragment shader: {other:?}"))),
        }
    }

    fn write_access_index(
        &self,
        base: Handle<Expression>,
        index: u32,
    ) -> Result<String, CompileError> {
        if let Some(ugv) = self.ctx.contract.uniform_global
            && matches!(self.func.expressions[base], Expression::GlobalVariable(h) if h == ugv)
        {
            let field = self.ctx.reflection.fields.get(index as usize).ok_or_else(|| {
                self.ctx
                    .err(format!("uniform member index {index} out of bounds"))
            })?;
            return Ok(self.ctx.dialect.uniform_field_expr(&field.name, field.kind));
        }

        if self.is_position_expr(base) {
            let fc = self.ctx.dialect.frag_coord_ident();
            return match index {
                0 => Ok(format!("{fc}.x")),
                1 => Ok(format!("{fc}.y")),
                2 => Ok("0.0".to_owned()),
                3 => Ok("1.0".to_owned()),
                _ => Err(self.ctx.err(format!("invalid position index {index}"))),
            };
        }

        let base_str = self.write_expr(base)?;
        match unwrap_pointer_ty(self.ctx.module, &self.func_info[base].ty) {
            BaseKind::Struct(ty_h) => {
                let mname = self.ctx.member_name(ty_h, index);
                Ok(format!("({base_str}).{mname}"))
            }
            BaseKind::Vector => {
                let comp = match index {
                    0 => 'x',
                    1 => 'y',
                    2 => 'z',
                    3 => 'w',
                    _ => return Err(self.ctx.err(format!("vector index {index} out of range"))),
                };
                Ok(format!("({base_str}).{comp}"))
            }
            BaseKind::Indexable => Ok(format!("({base_str})[{index}]")),
        }
    }

    fn write_unary(
        &self,
        op: UnaryOperator,
        expr: Handle<Expression>,
    ) -> Result<String, CompileError> {
        let inner = self.write_expr(expr)?;
        match op {
            UnaryOperator::Negate => Ok(format!("(-({inner}))")),
            UnaryOperator::BitwiseNot => Ok(format!("(~({inner}))")),
            UnaryOperator::LogicalNot => {
                if matches!(self.resolve_inner(expr), TypeInner::Vector { .. }) {
                    Ok(format!("not({inner})"))
                } else {
                    Ok(format!("(!({inner}))"))
                }
            }
        }
    }

    fn write_binary(
        &self,
        op: BinaryOperator,
        left: Handle<Expression>,
        right: Handle<Expression>,
    ) -> Result<String, CompileError> {
        let lhs = self.write_expr(left)?;
        let rhs = self.write_expr(right)?;
        let left_inner = self.resolve_inner(left);
        let is_vec = matches!(left_inner, TypeInner::Vector { .. });
        let is_float = matches!(
            left_inner,
            TypeInner::Scalar(Scalar {
                kind: ScalarKind::Float,
                ..
            }) | TypeInner::Vector {
                scalar: Scalar {
                    kind: ScalarKind::Float,
                    ..
                },
                ..
            }
        );

        if op == BinaryOperator::Modulo && is_float {
            return Ok(format!("mod({lhs}, {rhs})"));
        }

        if is_vec {
            match op {
                BinaryOperator::Equal => return Ok(format!("equal({lhs}, {rhs})")),
                BinaryOperator::NotEqual => return Ok(format!("notEqual({lhs}, {rhs})")),
                BinaryOperator::Less => return Ok(format!("lessThan({lhs}, {rhs})")),
                BinaryOperator::LessEqual => return Ok(format!("lessThanEqual({lhs}, {rhs})")),
                BinaryOperator::Greater => return Ok(format!("greaterThan({lhs}, {rhs})")),
                BinaryOperator::GreaterEqual => {
                    return Ok(format!("greaterThanEqual({lhs}, {rhs})"));
                }
                _ => {}
            }
        }

        let sym = match op {
            BinaryOperator::Add => "+",
            BinaryOperator::Subtract => "-",
            BinaryOperator::Multiply => "*",
            BinaryOperator::Divide => "/",
            BinaryOperator::Modulo => "%",
            BinaryOperator::Equal => "==",
            BinaryOperator::NotEqual => "!=",
            BinaryOperator::Less => "<",
            BinaryOperator::LessEqual => "<=",
            BinaryOperator::Greater => ">",
            BinaryOperator::GreaterEqual => ">=",
            BinaryOperator::And => "&",
            BinaryOperator::ExclusiveOr => "^",
            BinaryOperator::InclusiveOr => "|",
            BinaryOperator::LogicalAnd => "&&",
            BinaryOperator::LogicalOr => "||",
            BinaryOperator::ShiftLeft => "<<",
            BinaryOperator::ShiftRight => ">>",
        };
        Ok(format!("(({lhs}) {sym} ({rhs}))"))
    }

    fn write_select(
        &self,
        condition: Handle<Expression>,
        accept: Handle<Expression>,
        reject: Handle<Expression>,
    ) -> Result<String, CompileError> {
        let c = self.write_expr(condition)?;
        let t = self.write_expr(accept)?;
        let f = self.write_expr(reject)?;
        if let TypeInner::Vector { size, .. } = self.resolve_inner(condition) {
            let res_ty = self.ctx.format_type_resolution(&self.func_info[accept].ty)?;
            let comps = &["x", "y", "z", "w"][..(*size as usize)];
            let lanes: Vec<String> = comps
                .iter()
                .map(|ch| format!("(({c}).{ch} ? ({t}).{ch} : ({f}).{ch})"))
                .collect();
            return Ok(format!("{res_ty}({})", lanes.join(", ")));
        }
        Ok(format!("(({c}) ? ({t}) : ({f}))"))
    }

    fn write_relational(
        &self,
        fun: RelationalFunction,
        argument: Handle<Expression>,
    ) -> Result<String, CompileError> {
        let arg = self.write_expr(argument)?;
        match fun {
            RelationalFunction::All => Ok(format!("all({arg})")),
            RelationalFunction::Any => Ok(format!("any({arg})")),
            RelationalFunction::IsNan => {
                if self.ctx.dialect.supports_isnan_isinf() {
                    Ok(format!("isnan({arg})"))
                } else {
                    Ok(format!("(({arg}) != ({arg}))"))
                }
            }
            RelationalFunction::IsInf => {
                if self.ctx.dialect.supports_isnan_isinf() {
                    Ok(format!("isinf({arg})"))
                } else {
                    Ok(format!("(abs({arg}) > 3.4028234e38)"))
                }
            }
        }
    }

    fn write_math(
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
            MathFunction::Ldexp => {
                let b = a1.ok_or_else(|| self.ctx.err("ldexp missing arg1"))?;
                return Ok(format!("(({a0}) * exp2(float({b})))"));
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

    fn write_cast(
        &self,
        expr: Handle<Expression>,
        target: Scalar,
    ) -> Result<String, CompileError> {
        let inner = self.write_expr(expr)?;
        let ty = match self.resolve_inner(expr) {
            TypeInner::Scalar(_) => self
                .ctx
                .dialect
                .scalar_type(target)
                .map_err(|m| self.ctx.err(m))?,
            TypeInner::Vector { size, .. } => self
                .ctx
                .dialect
                .vector_type(*size, target)
                .map_err(|m| self.ctx.err(m))?,
            TypeInner::Matrix { columns, rows, .. } => {
                if target.kind != ScalarKind::Float || target.width != 4 {
                    return Err(self
                        .ctx
                        .err(format!("unsupported matrix cast target {target:?}")));
                }
                self.ctx.dialect.matrix_type(*columns, *rows)
            }
            other => {
                return Err(self
                    .ctx
                    .err(format!("unsupported cast source type {other:?}")));
            }
        };
        Ok(format!("{ty}({inner})"))
    }
}

enum BaseKind {
    Struct(Handle<Type>),
    Vector,
    Indexable,
}

fn unwrap_pointer_ty(module: &naga::Module, res: &TypeResolution) -> BaseKind {
    match res {
        TypeResolution::Handle(h) => match &module.types[*h].inner {
            TypeInner::Struct { .. } => BaseKind::Struct(*h),
            TypeInner::Vector { .. } => BaseKind::Vector,
            TypeInner::Pointer { base, .. } => match &module.types[*base].inner {
                TypeInner::Struct { .. } => BaseKind::Struct(*base),
                TypeInner::Vector { .. } => BaseKind::Vector,
                _ => BaseKind::Indexable,
            },
            TypeInner::ValuePointer { size: Some(_), .. } => BaseKind::Vector,
            _ => BaseKind::Indexable,
        },
        TypeResolution::Value(inner) => match inner {
            TypeInner::Vector { .. } | TypeInner::ValuePointer { size: Some(_), .. } => {
                BaseKind::Vector
            }
            TypeInner::Pointer { base, .. } => match &module.types[*base].inner {
                TypeInner::Struct { .. } => BaseKind::Struct(*base),
                TypeInner::Vector { .. } => BaseKind::Vector,
                _ => BaseKind::Indexable,
            },
            _ => BaseKind::Indexable,
        },
    }
}

fn format_swizzle(size: VectorSize, pattern: [SwizzleComponent; 4]) -> String {
    let mut s = String::with_capacity(size as usize);
    for &c in &pattern[..(size as usize)] {
        s.push(match c {
            SwizzleComponent::X => 'x',
            SwizzleComponent::Y => 'y',
            SwizzleComponent::Z => 'z',
            SwizzleComponent::W => 'w',
        });
    }
    s
}
