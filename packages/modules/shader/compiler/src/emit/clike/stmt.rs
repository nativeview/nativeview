//! Statement and control-flow lowering (`If`, `Switch`, bounded `Loop`, `Call`, `Store`, `Return`)
//! for the shared C-like emitter.

use std::collections::HashMap;
use std::fmt::Write as _;

use naga::proc::{IndexableLength, TypeResolution};
use naga::{Block, Expression, Function, Handle, Statement, SwitchValue, Type, TypeInner};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::emit::clike::expr::ExprWriter;
use crate::emit::clike::{ClikeDialect, LoopControl};
use crate::reflect::FragmentOutput;

impl<D: ClikeDialect> ExprWriter<'_, '_, D> {
    pub(crate) fn emit_block(
        &mut self,
        block: &Block,
        indent_level: usize,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let indent = "    ".repeat(indent_level);
        for stmt in block.iter() {
            self.emit_statement(stmt, indent_level, &indent, out)?;
        }
        Ok(())
    }

    fn emit_statement(
        &mut self,
        stmt: &Statement,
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
                        let decl = self.ctx.format_resolution_decl(res_ty, &temp_name)?;
                        if !self.ctx.dialect.supports_array_constructors()
                            && let TypeResolution::Handle(ty_h) = res_ty
                            && matches!(self.ctx.module.types[*ty_h].inner, TypeInner::Array { .. })
                        {
                            let _ = writeln!(out, "{indent}{decl};");
                            self.emit_array_init(&temp_name, *ty_h, Some(handle), indent, out)?;
                        } else {
                            let expr_str = self.write_expr(handle)?;
                            let _ = writeln!(out, "{indent}{decl} = {expr_str};");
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
                self.emit_loop(body, continuing, *break_if, indent_level, indent, out)?;
            }
            Statement::Break => {
                if self.switch_depth > 0 {
                    let _ = writeln!(out, "{indent}break;");
                } else if let Some(LoopControl::Wrapped { break_flag }) = self.loop_stack.last() {
                    let _ = writeln!(out, "{indent}_nv_brk{break_flag} = true;");
                    let _ = writeln!(out, "{indent}break;");
                } else {
                    let _ = writeln!(out, "{indent}break;");
                }
            }
            Statement::Continue => {
                if let Some(LoopControl::Wrapped { .. }) = self.loop_stack.last() {
                    let _ = writeln!(out, "{indent}break;");
                } else {
                    let _ = writeln!(out, "{indent}continue;");
                }
            }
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
                let rhs = self.write_expr(*value)?;
                let _ = writeln!(out, "{indent}{lhs} = {rhs};");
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
                    let decl = self
                        .ctx
                        .format_resolution_decl(&self.func_info[*res_h].ty, &temp_name)?;
                    let _ = writeln!(out, "{indent}{decl} = {fname}({args_str});");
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

    fn emit_loop(
        &mut self,
        body: &Block,
        continuing: &Block,
        break_if: Option<Handle<Expression>>,
        indent_level: usize,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let loop_id = self.loop_counter;
        self.loop_counter += 1;

        let has_cont_or_break_if = !continuing.is_empty() || break_if.is_some();
        let needs_wrap = has_cont_or_break_if && block_has_direct_continue(body);

        let _ = writeln!(
            out,
            "{indent}for (int _nv_l{loop_id} = 0; _nv_l{loop_id} < 4096; _nv_l{loop_id}++) {{"
        );
        let inner_indent = "    ".repeat(indent_level + 1);

        if needs_wrap {
            let _ = writeln!(out, "{inner_indent}bool _nv_brk{loop_id} = false;");
            let _ = writeln!(
                out,
                "{inner_indent}for (int _nv_once{loop_id} = 0; _nv_once{loop_id} < 1; _nv_once{loop_id}++) {{"
            );
            self.loop_stack
                .push(LoopControl::Wrapped { break_flag: loop_id });
            self.emit_block(body, indent_level + 2, out)?;
            self.loop_stack.pop();
            let _ = writeln!(out, "{inner_indent}}}");
            let _ = writeln!(out, "{inner_indent}if (_nv_brk{loop_id}) {{ break; }}");
            self.emit_block(continuing, indent_level + 1, out)?;
            if let Some(cond_h) = break_if {
                let cond = self.write_expr(cond_h)?;
                let _ = writeln!(out, "{inner_indent}if ({cond}) {{ break; }}");
            }
        } else {
            self.loop_stack.push(LoopControl::Direct);
            self.emit_block(body, indent_level + 1, out)?;
            self.loop_stack.pop();
            self.emit_block(continuing, indent_level + 1, out)?;
            if let Some(cond_h) = break_if {
                let cond = self.write_expr(cond_h)?;
                let _ = writeln!(out, "{inner_indent}if ({cond}) {{ break; }}");
            }
        }

        let _ = writeln!(out, "{indent}}}");
        Ok(())
    }

    fn emit_switch(
        &mut self,
        selector: Handle<Expression>,
        cases: &[naga::SwitchCase],
        indent_level: usize,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let sel = self.write_expr(selector)?;
        if self.ctx.dialect.supports_switch() {
            let _ = writeln!(out, "{indent}switch ({sel}) {{");
            self.switch_depth += 1;
            let case_indent = "    ".repeat(indent_level + 1);
            for case in cases {
                match case.value {
                    SwitchValue::I32(v) => {
                        let _ = writeln!(out, "{case_indent}case {v}:");
                    }
                    SwitchValue::U32(v) => {
                        let _ = writeln!(out, "{case_indent}case {v}u:");
                    }
                    SwitchValue::Default => {
                        let _ = writeln!(out, "{case_indent}default:");
                    }
                }
                if !(case.fall_through && case.body.is_empty()) {
                    let _ = writeln!(out, "{case_indent}{{");
                    self.emit_block(&case.body, indent_level + 2, out)?;
                    if !case.fall_through {
                        let body_indent = "    ".repeat(indent_level + 2);
                        let _ = writeln!(out, "{body_indent}break;");
                    }
                    let _ = writeln!(out, "{case_indent}}}");
                }
            }
            self.switch_depth -= 1;
            let _ = writeln!(out, "{indent}}}");
            return Ok(());
        }

        // SkSL ES2 lowering: lower `switch` into `if / else if / else`.
        let sw_id = self.switch_counter;
        self.switch_counter += 1;
        let sel_decl = self
            .ctx
            .format_resolution_decl(&self.func_info[selector].ty, &format!("_nv_sw{sw_id}"))?;
        let _ = writeln!(out, "{indent}{sel_decl} = {sel};");

        let mut groups: Vec<(Vec<SwitchValue>, &Block)> = Vec::new();
        let mut pending: Vec<SwitchValue> = Vec::new();
        for case in cases {
            pending.push(case.value);
            if !(case.fall_through && case.body.is_empty()) {
                groups.push((core::mem::take(&mut pending), &case.body));
            }
        }
        if !pending.is_empty()
            && let Some(last) = cases.last()
        {
            groups.push((pending, &last.body));
        }

        let any_break = groups.iter().any(|(_, b)| block_has_direct_break(b));
        let base_level = if any_break {
            let _ = writeln!(
                out,
                "{indent}for (int _nv_swl{sw_id} = 0; _nv_swl{sw_id} < 1; _nv_swl{sw_id}++) {{"
            );
            self.switch_depth += 1;
            indent_level + 1
        } else {
            indent_level
        };
        let b_indent = "    ".repeat(base_level);

        let mut default_body: Option<&Block> = None;
        let mut first_if = true;
        for (labels, body) in &groups {
            if labels.contains(&SwitchValue::Default) {
                let non_default: Vec<_> = labels
                    .iter()
                    .copied()
                    .filter(|v| *v != SwitchValue::Default)
                    .collect();
                if non_default.is_empty() {
                    default_body = Some(body);
                    continue;
                }
                default_body = Some(body);
            }
            let conds: Vec<String> = labels
                .iter()
                .filter_map(|v| match v {
                    SwitchValue::I32(n) => Some(format!("(_nv_sw{sw_id} == {n})")),
                    SwitchValue::U32(n) => Some(format!("(_nv_sw{sw_id} == {})", *n as i32)),
                    SwitchValue::Default => None,
                })
                .collect();
            if conds.is_empty() {
                continue;
            }
            let kw = if first_if { "if" } else { "} else if" };
            first_if = false;
            let _ = writeln!(out, "{b_indent}{kw} ({}) {{", conds.join(" || "));
            self.emit_block(body, base_level + 1, out)?;
        }
        if let Some(def) = default_body {
            if first_if {
                let _ = writeln!(out, "{b_indent}{{");
                self.emit_block(def, base_level + 1, out)?;
                let _ = writeln!(out, "{b_indent}}}");
            } else {
                let _ = writeln!(out, "{b_indent}}} else {{");
                self.emit_block(def, base_level + 1, out)?;
                let _ = writeln!(out, "{b_indent}}}");
            }
        } else if !first_if {
            let _ = writeln!(out, "{b_indent}}}");
        }

        if any_break {
            self.switch_depth -= 1;
            let _ = writeln!(out, "{indent}}}");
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
        let len = match size.resolve(self.ctx.module.to_ctx()) {
            Ok(IndexableLength::Known(n)) => n as usize,
            _ => return Err(self.ctx.err("runtime-sized arrays are not supported")),
        };
        let emit_zero = |out: &mut String| -> Result<(), CompileError> {
            let z = self.ctx.format_zero_value(base)?;
            for i in 0..len {
                let _ = writeln!(out, "{indent}{var_name}[{i}] = {z};");
            }
            Ok(())
        };
        let Some(init_h) = init else {
            return emit_zero(out);
        };
        match &self.func.expressions[init_h] {
            Expression::ZeroValue(_) => emit_zero(out),
            Expression::Compose { components, .. } => {
                for (i, &c) in components.iter().enumerate() {
                    let val = self.write_expr(c)?;
                    let _ = writeln!(out, "{indent}{var_name}[{i}] = {val};");
                }
                Ok(())
            }
            Expression::Constant(c) => {
                let g_init = self.ctx.module.constants[*c].init;
                match &self.ctx.module.global_expressions[g_init] {
                    Expression::ZeroValue(_) => emit_zero(out),
                    Expression::Compose { components, .. } => {
                        for (i, &comp) in components.iter().enumerate() {
                            let val = self.ctx.format_global_const_expr(comp)?;
                            let _ = writeln!(out, "{indent}{var_name}[{i}] = {val};");
                        }
                        Ok(())
                    }
                    _ => emit_zero(out),
                }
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

    fn format_entry_return_vec4(&self, val_h: Handle<Expression>) -> Result<String, CompileError> {
        match self.ctx.contract.output_kind {
            FragmentOutput::Direct => self.write_expr(val_h),
            FragmentOutput::StructMember {
                struct_ty,
                member_index,
            } => {
                if let Expression::Compose { ty, components } = &self.func.expressions[val_h]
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

fn block_has_direct_continue(block: &Block) -> bool {
    for stmt in block.iter() {
        match stmt {
            Statement::Continue => return true,
            Statement::Block(b) if block_has_direct_continue(b) => return true,
            Statement::If { accept, reject, .. }
                if block_has_direct_continue(accept) || block_has_direct_continue(reject) =>
            {
                return true;
            }
            Statement::Switch { cases, .. }
                if cases.iter().any(|c| block_has_direct_continue(&c.body)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn block_has_direct_break(block: &Block) -> bool {
    for stmt in block.iter() {
        match stmt {
            Statement::Break => return true,
            Statement::Block(b) if block_has_direct_break(b) => return true,
            Statement::If { accept, reject, .. }
                if block_has_direct_break(accept) || block_has_direct_break(reject) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

pub(super) fn count_expression_uses(func: &Function) -> HashMap<Handle<Expression>, u32> {
    let mut counts: HashMap<Handle<Expression>, u32> = HashMap::new();
    let mut bump = |h: Handle<Expression>| {
        *counts.entry(h).or_insert(0) += 1;
    };
    for (_, expr) in func.expressions.iter() {
        match expr {
            Expression::Compose { components, .. } => {
                for &c in components {
                    bump(c);
                }
            }
            Expression::Access { base, index } => {
                bump(*base);
                bump(*index);
            }
            Expression::AccessIndex { base, .. } => bump(*base),
            Expression::Splat { value, .. } => bump(*value),
            Expression::Swizzle { vector, .. } => bump(*vector),
            Expression::Load { pointer } => bump(*pointer),
            Expression::Unary { expr, .. } => bump(*expr),
            Expression::Binary { left, right, .. } => {
                bump(*left);
                bump(*right);
            }
            Expression::Select {
                condition,
                accept,
                reject,
            } => {
                bump(*condition);
                bump(*accept);
                bump(*reject);
            }
            Expression::Relational { argument, .. } => bump(*argument),
            Expression::Math {
                arg,
                arg1,
                arg2,
                arg3,
                ..
            } => {
                bump(*arg);
                if let Some(a) = arg1 {
                    bump(*a);
                }
                if let Some(a) = arg2 {
                    bump(*a);
                }
                if let Some(a) = arg3 {
                    bump(*a);
                }
            }
            Expression::As { expr, .. } | Expression::Bitcast { expr, .. } => bump(*expr),
            _ => {}
        }
    }
    count_stmt_uses(&func.body, &mut counts);
    counts
}

fn count_stmt_uses(block: &Block, counts: &mut HashMap<Handle<Expression>, u32>) {
    for stmt in block.iter() {
        match stmt {
            Statement::Block(b) => count_stmt_uses(b, counts),
            Statement::If {
                condition,
                accept,
                reject,
            } => {
                *counts.entry(*condition).or_insert(0) += 1;
                count_stmt_uses(accept, counts);
                count_stmt_uses(reject, counts);
            }
            Statement::Switch { selector, cases } => {
                *counts.entry(*selector).or_insert(0) += 1;
                for c in cases {
                    count_stmt_uses(&c.body, counts);
                }
            }
            Statement::Loop {
                body,
                continuing,
                break_if,
            } => {
                count_stmt_uses(body, counts);
                count_stmt_uses(continuing, counts);
                if let Some(b) = break_if {
                    *counts.entry(*b).or_insert(0) += 1;
                }
            }
            Statement::Return { value: Some(v) } => {
                *counts.entry(*v).or_insert(0) += 1;
            }
            Statement::Store { pointer, value } => {
                *counts.entry(*pointer).or_insert(0) += 1;
                *counts.entry(*value).or_insert(0) += 1;
            }
            Statement::Call { arguments, .. } => {
                for &a in arguments {
                    *counts.entry(a).or_insert(0) += 1;
                }
            }
            _ => {}
        }
    }
}
