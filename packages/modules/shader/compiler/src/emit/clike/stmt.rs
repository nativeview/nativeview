//! Statement lowering (`Emit`, `Block`, `If`, `Call`, `Store`, `Return`, `Kill`, array
//! initialization) for the shared C-like emitter.

use std::fmt::Write as _;

use naga::proc::{IndexableLength, TypeResolution};
use naga::{Block, Expression, Handle, Statement, Type, TypeInner};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::emit::clike::expr::ExprWriter;
use crate::emit::clike::{ClikeDialect, ControlFrame};
use crate::reflect::FragmentOutput;

impl<D: ClikeDialect> ExprWriter<'_, '_, D> {
    pub(crate) fn emit_block(
        &mut self,
        block: &Block,
        indent_level: usize,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let indent = "    ".repeat(indent_level);
        for (idx, stmt) in block.iter().enumerate() {
            self.emit_statement(stmt, &block[..idx], indent_level, &indent, out)?;
        }
        Ok(())
    }

    fn emit_statement(
        &mut self,
        stmt: &Statement,
        prev_stmts: &[Statement],
        indent_level: usize,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        match stmt {
            Statement::Emit(range) => {
                for handle in range.clone() {
                    if self.should_bake(handle) {
                        let temp_name = format!("_nv_e{}", handle.index());
                        let res_ty = &self.func_info[handle].ty;
                        let is_predeclared = self.predeclared.contains(&handle);
                        if !self.ctx.dialect.supports_array_constructors()
                            && let TypeResolution::Handle(ty_h) = res_ty
                            && matches!(self.ctx.module.types[*ty_h].inner, TypeInner::Array { .. })
                        {
                            if !is_predeclared {
                                let decl = self.ctx.format_resolution_decl(res_ty, &temp_name)?;
                                let _ = writeln!(out, "{indent}{decl};");
                            }
                            self.emit_array_init(&temp_name, *ty_h, Some(handle), indent, out)?;
                        } else {
                            let expr_str = self.write_expr(handle)?;
                            if is_predeclared {
                                let _ = writeln!(out, "{indent}{temp_name} = {expr_str};");
                            } else {
                                let decl = self.ctx.format_resolution_decl(res_ty, &temp_name)?;
                                let _ = writeln!(out, "{indent}{decl} = {expr_str};");
                            }
                        }
                        self.baked.insert(handle, temp_name);
                    }
                }
            }
            Statement::Block(sub) => {
                let _ = writeln!(out, "{indent}{{");
                self.emit_block(sub, indent_level + 1, out)?;
                let _ = writeln!(out, "{indent}}}");
            }
            Statement::If {
                condition,
                accept,
                reject,
            } => {
                let cond = self.write_expr(*condition)?;
                let _ = writeln!(out, "{indent}if ({cond}) {{");
                self.emit_block(accept, indent_level + 1, out)?;
                if reject.is_empty() {
                    let _ = writeln!(out, "{indent}}}");
                } else {
                    let _ = writeln!(out, "{indent}}} else {{");
                    self.emit_block(reject, indent_level + 1, out)?;
                    let _ = writeln!(out, "{indent}}}");
                }
            }
            Statement::Switch { selector, cases } => {
                self.emit_switch(*selector, cases, indent_level, indent, out)?;
            }
            Statement::Loop {
                body,
                continuing,
                break_if,
            } => {
                self.emit_loop(
                    prev_stmts,
                    body,
                    continuing,
                    *break_if,
                    indent_level,
                    indent,
                    out,
                )?;
            }
            Statement::Break => match self.control_stack.last() {
                Some(ControlFrame::LoopWrapped { loop_id }) => {
                    let _ = writeln!(out, "{indent}_nv_brk{loop_id} = true;");
                    let _ = writeln!(out, "{indent}break;");
                }
                Some(
                    ControlFrame::LoopDirect { .. }
                    | ControlFrame::SwitchNative { .. }
                    | ControlFrame::SwitchLoop { .. },
                ) => {
                    let _ = writeln!(out, "{indent}break;");
                }
                None => {
                    return Err(self.ctx.err("`break` statement outside of loop or switch"));
                }
            },
            Statement::Continue => self.emit_continue(indent, out)?,
            Statement::Return { value } => {
                if self.is_entry {
                    let Some(val_h) = value else {
                        return Err(self.ctx.err("fragment entry point return missing value"));
                    };
                    let expr_str = self.format_entry_return_vec4(*val_h)?;
                    self.ctx.dialect.write_entry_return(out, indent, &expr_str);
                } else if let Some(val_h) = value {
                    let expr_str = self.write_expr(*val_h)?;
                    let _ = writeln!(out, "{indent}return {expr_str};");
                } else {
                    let _ = writeln!(out, "{indent}return;");
                }
            }
            Statement::Kill => {
                if self.ctx.dialect.language() == ShaderLanguage::Sksl {
                    let _ = writeln!(out, "{indent}return half4(0.0);");
                } else {
                    let _ = writeln!(out, "{indent}discard;");
                }
            }
            Statement::Store { pointer, value } => {
                let lhs = self.write_expr(*pointer)?;
                if !self.ctx.dialect.supports_array_constructors()
                    && let TypeResolution::Handle(ty_h) = &self.func_info[*value].ty
                    && matches!(self.ctx.module.types[*ty_h].inner, TypeInner::Array { .. })
                {
                    self.emit_array_init(&lhs, *ty_h, Some(*value), indent, out)?;
                } else {
                    let rhs = self.write_expr(*value)?;
                    let _ = writeln!(out, "{indent}{lhs} = {rhs};");
                }
            }
            Statement::Call {
                function,
                arguments,
                result,
            } => {
                let fname = self.ctx.func_name(*function);
                let mut args_str = String::new();
                for (i, &arg_h) in arguments.iter().enumerate() {
                    if i > 0 {
                        args_str.push_str(", ");
                    }
                    args_str.push_str(&self.write_expr(arg_h)?);
                }
                if let Some(res_h) = result {
                    let temp_name = format!("_nv_e{}", res_h.index());
                    if self.predeclared.contains(res_h) {
                        let _ = writeln!(out, "{indent}{temp_name} = {fname}({args_str});");
                    } else {
                        let decl = self
                            .ctx
                            .format_resolution_decl(&self.func_info[*res_h].ty, &temp_name)?;
                        let _ = writeln!(out, "{indent}{decl} = {fname}({args_str});");
                    }
                    self.baked.insert(*res_h, temp_name);
                } else {
                    let _ = writeln!(out, "{indent}{fname}({args_str});");
                }
            }
            other => {
                return Err(self
                    .ctx
                    .err(format!("unsupported statement in portable fragment shader: {other:?}")));
            }
        }
        Ok(())
    }

    pub(crate) fn emit_array_init(
        &self,
        var_name: &str,
        ty_h: Handle<Type>,
        init: Option<Handle<Expression>>,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let TypeInner::Array { base, size, .. } = self.ctx.module.types[ty_h].inner else {
            return Err(self.ctx.err("expected array type for element initialization"));
        };
        if matches!(self.ctx.module.types[base].inner, TypeInner::Array { .. }) {
            return Err(self.ctx.err(
                "nested arrays (array of arrays) are not supported in SkSL / GLSL ES 3.00",
            ));
        }
        let len = match size.resolve(self.ctx.module.to_ctx()) {
            Ok(IndexableLength::Known(n)) => n as usize,
            _ => return Err(self.ctx.err("runtime-sized arrays are not supported")),
        };
        let Some(init_h) = init else {
            return self.emit_array_zero_elements(var_name, base, len, indent, out);
        };
        if let Some(baked_src) = self.baked.get(&init_h) {
            for i in 0..len {
                let _ = writeln!(out, "{indent}{var_name}[{i}] = ({baked_src})[{i}];");
            }
            return Ok(());
        }
        match &self.func.expressions[init_h] {
            Expression::ZeroValue(_) => {
                self.emit_array_zero_elements(var_name, base, len, indent, out)
            }
            Expression::Compose { components, .. } => {
                for (i, &c) in components.iter().enumerate() {
                    let val = self.write_expr(c)?;
                    let _ = writeln!(out, "{indent}{var_name}[{i}] = {val};");
                }
                Ok(())
            }
            Expression::Constant(c) => {
                let g_init = self.ctx.module.constants[*c].init;
                self.emit_global_const_array_init(var_name, base, len, g_init, indent, out)
            }
            _ => {
                let src = self.write_expr(init_h)?;
                for i in 0..len {
                    let _ = writeln!(out, "{indent}{var_name}[{i}] = ({src})[{i}];");
                }
                Ok(())
            }
        }
    }

    fn emit_array_zero_elements(
        &self,
        var_name: &str,
        base: Handle<Type>,
        len: usize,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let z = self.ctx.format_zero_value(base)?;
        for i in 0..len {
            let _ = writeln!(out, "{indent}{var_name}[{i}] = {z};");
        }
        Ok(())
    }

    fn emit_global_const_array_init(
        &self,
        var_name: &str,
        base: Handle<Type>,
        len: usize,
        g_init: Handle<Expression>,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        match &self.ctx.module.global_expressions[g_init] {
            Expression::ZeroValue(_) => {
                self.emit_array_zero_elements(var_name, base, len, indent, out)
            }
            Expression::Constant(inner) => self.emit_global_const_array_init(
                var_name,
                base,
                len,
                self.ctx.module.constants[*inner].init,
                indent,
                out,
            ),
            Expression::Compose { components, .. } => {
                for (i, &comp) in components.iter().enumerate() {
                    let val = self.ctx.format_global_const_expr(comp)?;
                    let _ = writeln!(out, "{indent}{var_name}[{i}] = {val};");
                }
                Ok(())
            }
            other => Err(self.ctx.err(format!(
                "unsupported constant array initializer in SkSL ES2: {other:?}"
            ))),
        }
    }

    fn format_entry_return_vec4(&self, val_h: Handle<Expression>) -> Result<String, CompileError> {
        match self.ctx.contract.output_kind {
            FragmentOutput::Direct => self.write_expr(val_h),
            FragmentOutput::StructMember {
                struct_ty,
                member_index,
            } => {
                if !self.baked.contains_key(&val_h)
                    && let Expression::Compose { ty, components } = &self.func.expressions[val_h]
                    && *ty == struct_ty
                    && let Some(&comp_h) = components.get(member_index as usize)
                {
                    return self.write_expr(comp_h);
                }
                let struct_expr = self.write_expr(val_h)?;
                let mname = self.ctx.member_name(struct_ty, member_index);
                Ok(format!("({struct_expr}).{mname}"))
            }
        }
    }
}
