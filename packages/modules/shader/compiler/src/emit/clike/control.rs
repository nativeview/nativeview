//! Loop and switch control-flow lowering (`ControlFrame` stack, `_nv_contN` propagation across
//! nested switches, and hoisted loop-body temps for `continuing`/`break_if`).

use std::collections::HashSet;
use std::fmt::Write as _;

use naga::{Block, Expression, Function, Handle, Statement, SwitchValue};

use crate::CompileError;
use crate::emit::clike::expr::ExprWriter;
use crate::emit::clike::loop_bound::infer_static_loop_bound;
use crate::emit::clike::types::format_i32_literal;
use crate::emit::clike::usage::{for_each_expr_child, for_each_stmt_expr};
use crate::emit::clike::{ClikeDialect, ControlFrame};

impl<D: ClikeDialect> ExprWriter<'_, '_, D> {
    pub(crate) fn emit_continue(&mut self, indent: &str, out: &mut String) -> Result<(), CompileError> {
        let Some(loop_idx) = self.control_stack.iter().rposition(|f| {
            matches!(
                f,
                ControlFrame::LoopDirect { .. } | ControlFrame::LoopWrapped { .. }
            )
        }) else {
            return Err(self.ctx.err("`continue` statement outside of loop"));
        };
        let intervening = &self.control_stack[loop_idx + 1..];
        match self.control_stack[loop_idx] {
            ControlFrame::LoopDirect { loop_id } => {
                let blocked_by_switch_loop = intervening
                    .iter()
                    .any(|f| matches!(f, ControlFrame::SwitchLoop { .. }));
                if !blocked_by_switch_loop {
                    let _ = writeln!(out, "{indent}continue;");
                } else {
                    let _ = writeln!(out, "{indent}_nv_cont{loop_id} = true;");
                    let _ = writeln!(out, "{indent}break;");
                    mark_innermost_switch_cont(&mut self.control_stack, loop_id);
                }
            }
            ControlFrame::LoopWrapped { loop_id } => {
                if intervening.is_empty() {
                    let _ = writeln!(out, "{indent}break;");
                } else {
                    let _ = writeln!(out, "{indent}_nv_cont{loop_id} = true;");
                    let _ = writeln!(out, "{indent}break;");
                    mark_innermost_switch_cont(&mut self.control_stack, loop_id);
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_loop(
        &mut self,
        prev_stmts: &[Statement],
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
        let needs_cont_flag = if needs_wrap {
            block_has_continue_in_switch(body)
        } else {
            !self.ctx.dialect.supports_switch() && block_has_continue_in_switch(body)
        };
        let in_outer_loop = self.control_stack.iter().any(|f| {
            matches!(
                f,
                ControlFrame::LoopDirect { .. } | ControlFrame::LoopWrapped { .. }
            )
        });
        let bound = infer_static_loop_bound(
            self.ctx.module,
            self.func,
            prev_stmts,
            body,
            continuing,
            in_outer_loop,
        );

        let _ = writeln!(
            out,
            "{indent}for (int _nv_l{loop_id} = 0; _nv_l{loop_id} < {bound}; _nv_l{loop_id}++) {{"
        );
        let inner_indent = "    ".repeat(indent_level + 1);

        if needs_cont_flag {
            let _ = writeln!(out, "{inner_indent}bool _nv_cont{loop_id} = false;");
        }

        if needs_wrap {
            let _ = writeln!(out, "{inner_indent}bool _nv_brk{loop_id} = false;");
            self.hoist_loop_body_temps(body, continuing, break_if, &inner_indent, out)?;
            let _ = writeln!(
                out,
                "{inner_indent}for (int _nv_once{loop_id} = 0; _nv_once{loop_id} < 1; _nv_once{loop_id}++) {{"
            );
            self.control_stack
                .push(ControlFrame::LoopWrapped { loop_id });
            self.emit_block(body, indent_level + 2, out)?;
            self.control_stack.pop();
            let _ = writeln!(out, "{inner_indent}}}");
            let _ = writeln!(out, "{inner_indent}if (_nv_brk{loop_id}) {{ break; }}");
            self.emit_block(continuing, indent_level + 1, out)?;
            if let Some(cond_h) = break_if {
                let cond = self.write_expr(cond_h)?;
                let _ = writeln!(out, "{inner_indent}if ({cond}) {{ break; }}");
            }
        } else {
            self.control_stack
                .push(ControlFrame::LoopDirect { loop_id });
            self.emit_block(body, indent_level + 1, out)?;
            self.control_stack.pop();
            self.emit_block(continuing, indent_level + 1, out)?;
            if let Some(cond_h) = break_if {
                let cond = self.write_expr(cond_h)?;
                let _ = writeln!(out, "{inner_indent}if ({cond}) {{ break; }}");
            }
        }

        let _ = writeln!(out, "{indent}}}");
        Ok(())
    }

    fn hoist_loop_body_temps(
        &mut self,
        body: &Block,
        continuing: &Block,
        break_if: Option<Handle<Expression>>,
        indent: &str,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let mut tail_refs = HashSet::new();
        for_each_stmt_expr(continuing, &mut |h, _| {
            collect_expr_transitive(self.func, h, &mut tail_refs);
        });
        if let Some(b) = break_if {
            collect_expr_transitive(self.func, b, &mut tail_refs);
        }
        if tail_refs.is_empty() {
            return Ok(());
        }

        let mut body_emits = Vec::new();
        collect_emitted_in_block(body, &mut body_emits);
        for h in body_emits {
            if !tail_refs.contains(&h)
                || self.baked.contains_key(&h)
                || self.predeclared.contains(&h)
            {
                continue;
            }
            let will_bake =
                matches!(self.func.expressions[h], Expression::CallResult(_)) || self.should_bake(h);
            if will_bake {
                let temp_name = format!("_nv_e{}", h.index());
                let decl = self
                    .ctx
                    .format_resolution_decl(&self.func_info[h].ty, &temp_name)?;
                let _ = writeln!(out, "{indent}{decl};");
                self.predeclared.insert(h);
            }
        }
        Ok(())
    }

    pub(crate) fn emit_switch(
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
            self.control_stack.push(ControlFrame::SwitchNative {
                propagated_cont: None,
            });
            let case_indent = "    ".repeat(indent_level + 1);
            for case in cases {
                match case.value {
                    SwitchValue::I32(v) => {
                        let lit = format_i32_literal(v);
                        let _ = writeln!(out, "{case_indent}case {lit}:");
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
            let propagated = match self.control_stack.pop() {
                Some(ControlFrame::SwitchNative { propagated_cont }) => propagated_cont,
                _ => None,
            };
            let _ = writeln!(out, "{indent}}}");
            self.emit_switch_cont_propagation(propagated, indent, out);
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
            self.control_stack.push(ControlFrame::SwitchLoop {
                propagated_cont: None,
            });
            indent_level + 1
        } else {
            indent_level
        };
        let b_indent = "    ".repeat(base_level);

        let mut default_body: Option<&Block> = None;
        let mut first_if = true;
        for (labels, body) in &groups {
            if labels.contains(&SwitchValue::Default) {
                default_body = Some(body);
                continue;
            }
            let mut conds = Vec::with_capacity(labels.len());
            for v in labels {
                match v {
                    SwitchValue::I32(n) => {
                        conds.push(format!("(_nv_sw{sw_id} == {})", format_i32_literal(*n)));
                    }
                    SwitchValue::U32(_) => {
                        return Err(self.ctx.err(
                            "SkSL ES2 does not support unsigned 32-bit switch selectors (u32)",
                        ));
                    }
                    SwitchValue::Default => {}
                }
            }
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
            let propagated = match self.control_stack.pop() {
                Some(ControlFrame::SwitchLoop { propagated_cont }) => propagated_cont,
                _ => None,
            };
            let _ = writeln!(out, "{indent}}}");
            self.emit_switch_cont_propagation(propagated, indent, out);
        }
        Ok(())
    }

    fn emit_switch_cont_propagation(
        &mut self,
        propagated: Option<usize>,
        indent: &str,
        out: &mut String,
    ) {
        let Some(target_loop_id) = propagated else {
            return;
        };
        match self.control_stack.last_mut() {
            Some(
                ControlFrame::SwitchNative { propagated_cont }
                | ControlFrame::SwitchLoop { propagated_cont },
            ) => {
                let _ = writeln!(out, "{indent}if (_nv_cont{target_loop_id}) {{ break; }}");
                *propagated_cont = Some(target_loop_id);
            }
            Some(ControlFrame::LoopWrapped { loop_id }) if *loop_id == target_loop_id => {
                let _ = writeln!(out, "{indent}if (_nv_cont{target_loop_id}) {{ break; }}");
            }
            Some(ControlFrame::LoopDirect { loop_id }) if *loop_id == target_loop_id => {
                let _ = writeln!(out, "{indent}if (_nv_cont{target_loop_id}) {{ continue; }}");
            }
            _ => {}
        }
    }
}

fn mark_innermost_switch_cont(stack: &mut [ControlFrame], loop_id: usize) {
    if let Some(
        ControlFrame::SwitchNative { propagated_cont }
        | ControlFrame::SwitchLoop { propagated_cont },
    ) = stack.last_mut()
    {
        *propagated_cont = Some(loop_id);
    }
}

fn collect_expr_transitive(
    func: &Function,
    handle: Handle<Expression>,
    visited: &mut HashSet<Handle<Expression>>,
) {
    if !visited.insert(handle) {
        return;
    }
    for_each_expr_child(&func.expressions[handle], &mut |child| {
        collect_expr_transitive(func, child, visited);
    });
}

fn collect_emitted_in_block(block: &Block, out: &mut Vec<Handle<Expression>>) {
    for stmt in block.iter() {
        match stmt {
            Statement::Emit(range) => {
                for h in range.clone() {
                    out.push(h);
                }
            }
            Statement::Call {
                result: Some(res_h),
                ..
            } => out.push(*res_h),
            Statement::Block(b) => collect_emitted_in_block(b, out),
            Statement::If { accept, reject, .. } => {
                collect_emitted_in_block(accept, out);
                collect_emitted_in_block(reject, out);
            }
            Statement::Switch { cases, .. } => {
                for c in cases {
                    collect_emitted_in_block(&c.body, out);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                collect_emitted_in_block(body, out);
                collect_emitted_in_block(continuing, out);
            }
            _ => {}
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

fn block_has_continue_in_switch(block: &Block) -> bool {
    for stmt in block.iter() {
        match stmt {
            Statement::Block(b) if block_has_continue_in_switch(b) => return true,
            Statement::If { accept, reject, .. }
                if block_has_continue_in_switch(accept) || block_has_continue_in_switch(reject) =>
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
