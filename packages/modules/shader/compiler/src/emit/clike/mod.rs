//! Shared C-like Naga IR printer parameterized by [`ClikeDialect`] for SkSL/AGSL and GLSL ES 3.00.

mod expr;
mod stmt;
mod types;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use naga::valid::{FunctionInfo, ModuleInfo};
use naga::{
    AddressSpace, Block, Expression, Function, GlobalVariable, Handle, Module, Scalar, Statement,
    Type, TypeInner, VectorSize,
};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::reflect::{
    FragmentContract, FragmentOutput, PositionInput, ShaderReflection, UniformFieldKind,
};
use expr::ExprWriter;
use stmt::count_expression_uses;

/// Language dialect hooks separating SkSL/AGSL from GLSL ES 3.00 over the shared IR emitter.
pub(crate) trait ClikeDialect {
    fn language(&self) -> ShaderLanguage;
    fn write_header(&self, out: &mut String, reflection: &ShaderReflection);
    fn scalar_type(&self, scalar: Scalar) -> Result<&'static str, String>;
    fn vector_type(&self, size: VectorSize, scalar: Scalar) -> Result<&'static str, String>;
    fn matrix_type(&self, columns: VectorSize, rows: VectorSize) -> &'static str;
    fn uniform_field_type(&self, kind: UniformFieldKind) -> &'static str;
    fn frag_coord_ident(&self) -> &'static str;
    fn write_entry_signature(&self, out: &mut String, reflection: &ShaderReflection);
    fn write_entry_return(&self, out: &mut String, indent: &str, expr_str: &str);
    fn is_reserved_ident(&self, name: &str) -> bool;
    fn supports_uint(&self) -> bool;
    fn supports_isnan_isinf(&self) -> bool;
    fn supports_switch(&self) -> bool;
    fn supports_array_constructors(&self) -> bool;

    fn uniform_field_expr(&self, name: &str, kind: UniformFieldKind) -> String {
        if kind == UniformFieldKind::Uint && self.supports_uint() {
            format!("uint({name})")
        } else {
            name.to_owned()
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LoopControl {
    Direct,
    Wrapped { break_flag: usize },
}

pub(crate) struct ClikeContext<'a, D: ClikeDialect> {
    pub(crate) dialect: &'a D,
    pub(crate) module: &'a Module,
    pub(crate) reflection: &'a ShaderReflection,
    pub(crate) contract: &'a FragmentContract,
    pub(crate) type_names: HashMap<Handle<Type>, String>,
    pub(crate) member_names: HashMap<(Handle<Type>, u32), String>,
    pub(crate) func_names: HashMap<Handle<Function>, String>,
    pub(crate) global_names: HashMap<Handle<GlobalVariable>, String>,
    pub(crate) used_uniform_members: HashSet<u32>,
    pub(crate) whole_uniform_loaded: bool,
    pub(crate) whole_input_struct_used: bool,
    pub(crate) uniform_field_names: HashSet<String>,
    pub(crate) used_top_names: HashSet<String>,
}

pub(crate) fn emit_clike<D: ClikeDialect>(
    dialect: &D,
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
) -> Result<String, CompileError> {
    let mut ctx = ClikeContext::new(dialect, module, reflection, contract);
    ctx.scan_usage();
    ctx.assign_top_level_names();

    let mut out = String::with_capacity(2048);
    dialect.write_header(&mut out, reflection);

    // 1. Flattened top-level uniforms.
    if !reflection.fields.is_empty() {
        for (idx, field) in reflection.fields.iter().enumerate() {
            let member_idx = idx as u32;
            let is_unused_pad = field.name.starts_with("_pad")
                && !ctx.whole_uniform_loaded
                && !ctx.used_uniform_members.contains(&member_idx);
            if is_unused_pad {
                continue;
            }
            let ty = dialect.uniform_field_type(field.kind);
            let _ = writeln!(out, "uniform {ty} {};", field.name);
        }
        out.push('\n');
    }

    // 2. User-defined structs (topological order in Naga's type arena).
    for (ty_h, ty) in module.types.iter() {
        let TypeInner::Struct { members, .. } = &ty.inner else {
            continue;
        };
        if contract.uniform_struct_ty == Some(ty_h) && !ctx.whole_uniform_loaded {
            continue;
        }
        if matches!(
            contract.position_input,
            PositionInput::StructMember { struct_ty, .. } if struct_ty == ty_h
        ) && !ctx.whole_input_struct_used
        {
            continue;
        }
        if matches!(
            contract.output_kind,
            FragmentOutput::StructMember { struct_ty, .. } if struct_ty == ty_h
        ) && !ctx.is_struct_referenced_beyond_return(ty_h)
        {
            continue;
        }
        let sname = ctx.type_name(ty_h);
        let _ = writeln!(out, "struct {sname} {{");
        for (m_idx, member) in members.iter().enumerate() {
            let mname = ctx.member_name(ty_h, m_idx as u32);
            let decl = ctx.format_var_decl(member.ty, &mname)?;
            let _ = writeln!(out, "    {decl};");
        }
        out.push_str("};\n\n");
    }

    // 3. Private module-scope variables.
    let mut wrote_private = false;
    for (gv_h, gv) in module.global_variables.iter() {
        if gv.space != AddressSpace::Private {
            continue;
        }
        let gname = ctx
            .global_names
            .get(&gv_h)
            .cloned()
            .unwrap_or_else(|| format!("_nv_g{}", gv_h.index()));
        let decl = ctx.format_var_decl(gv.ty, &gname)?;
        if let Some(init_h) = gv.init {
            let init = ctx.format_global_const_expr(init_h)?;
            let _ = writeln!(out, "{decl} = {init};");
        } else {
            let _ = writeln!(out, "{decl};");
        }
        wrote_private = true;
    }
    if wrote_private {
        out.push('\n');
    }

    // 4. Forward declarations for helper functions (handles arbitrary WESL link ordering).
    if !module.functions.is_empty() {
        for (fn_h, func) in module.functions.iter() {
            let sig = ctx.format_helper_signature(fn_h, func)?;
            let _ = writeln!(out, "{sig};");
        }
        out.push('\n');
    }

    // 5. Helper function bodies.
    for (fn_h, func) in module.functions.iter() {
        let sig = ctx.format_helper_signature(fn_h, func)?;
        let _ = writeln!(out, "{sig} {{");
        ctx.emit_function_body(func, &info[fn_h], false, &mut out)?;
        out.push_str("}\n\n");
    }

    // 6. Fragment entry point.
    let ep = &module.entry_points[contract.entry_point_index];
    dialect.write_entry_signature(&mut out, reflection);
    let ep_info = info.get_entry_point(contract.entry_point_index);
    ctx.emit_function_body(&ep.function, ep_info, true, &mut out)?;
    out.push_str("}\n");

    Ok(out)
}

impl<'a, D: ClikeDialect> ClikeContext<'a, D> {
    fn new(
        dialect: &'a D,
        module: &'a Module,
        reflection: &'a ShaderReflection,
        contract: &'a FragmentContract,
    ) -> Self {
        let uniform_field_names: HashSet<String> =
            reflection.fields.iter().map(|f| f.name.clone()).collect();
        let used_top_names = uniform_field_names.clone();
        Self {
            dialect,
            module,
            reflection,
            contract,
            type_names: HashMap::new(),
            member_names: HashMap::new(),
            func_names: HashMap::new(),
            global_names: HashMap::new(),
            used_uniform_members: HashSet::new(),
            whole_uniform_loaded: false,
            whole_input_struct_used: false,
            uniform_field_names,
            used_top_names,
        }
    }

    pub(crate) fn err(&self, message: impl Into<String>) -> CompileError {
        CompileError::Emit {
            language: self.dialect.language(),
            message: message.into(),
        }
    }

    fn scan_usage(&mut self) {
        let uniform_gv = self.contract.uniform_global;
        let scan_fn = |func: &Function,
                       used_members: &mut HashSet<u32>,
                       whole_uniform: &mut bool,
                       whole_input: &mut bool,
                       is_entry: bool| {
            for (_, expr) in func.expressions.iter() {
                if let Some(ugv) = uniform_gv {
                    match expr {
                        Expression::AccessIndex { base, index } => {
                            if matches!(func.expressions[*base], Expression::GlobalVariable(h) if h == ugv)
                            {
                                used_members.insert(*index);
                            }
                        }
                        Expression::Load { pointer } => {
                            if matches!(func.expressions[*pointer], Expression::GlobalVariable(h) if h == ugv)
                            {
                                *whole_uniform = true;
                            }
                        }
                        _ => {}
                    }
                }
                if is_entry
                    && let PositionInput::StructMember {
                        arg_index,
                        member_index,
                        ..
                    } = self.contract.position_input
                    && let Expression::AccessIndex { base, index } = expr
                    && matches!(func.expressions[*base], Expression::FunctionArgument(a) if a == arg_index)
                    && *index != member_index
                {
                    *whole_input = true;
                }
            }
            if is_entry
                && let PositionInput::StructMember { arg_index, .. } = self.contract.position_input
            {
                for (_, expr) in func.expressions.iter() {
                    if let Expression::Compose { components, .. } = expr
                        && components.iter().any(|&c| {
                            matches!(func.expressions[c], Expression::FunctionArgument(a) if a == arg_index)
                        })
                    {
                        *whole_input = true;
                    }
                }
                scan_calls_for_arg(&func.body, func, arg_index, whole_input);
            }
        };

        let mut used_members = HashSet::new();
        let mut whole_uniform = false;
        let mut whole_input = false;
        for (_, func) in self.module.functions.iter() {
            scan_fn(
                func,
                &mut used_members,
                &mut whole_uniform,
                &mut whole_input,
                false,
            );
        }
        let ep = &self.module.entry_points[self.contract.entry_point_index];
        scan_fn(
            &ep.function,
            &mut used_members,
            &mut whole_uniform,
            &mut whole_input,
            true,
        );

        self.used_uniform_members = used_members;
        self.whole_uniform_loaded = whole_uniform;
        self.whole_input_struct_used = whole_input;
    }

    fn is_struct_referenced_beyond_return(&self, ty_h: Handle<Type>) -> bool {
        let ep = &self.module.entry_points[self.contract.entry_point_index];
        for (_, lv) in ep.function.local_variables.iter() {
            if lv.ty == ty_h {
                return true;
            }
        }
        for (_, f) in self.module.functions.iter() {
            if f.result.as_ref().is_some_and(|r| r.ty == ty_h)
                || f.arguments.iter().any(|a| a.ty == ty_h)
                || f.local_variables.iter().any(|(_, lv)| lv.ty == ty_h)
            {
                return true;
            }
        }
        false
    }

    fn assign_top_level_names(&mut self) {
        let mut used = self.used_top_names.clone();

        for (ty_h, ty) in self.module.types.iter() {
            if let TypeInner::Struct { members, .. } = &ty.inner {
                let raw = ty.name.as_deref().unwrap_or("Struct");
                let name = self.sanitize_unique(raw, &mut used);
                self.type_names.insert(ty_h, name);
                let mut m_used = HashSet::new();
                for (m_idx, member) in members.iter().enumerate() {
                    let mraw = member.name.as_deref().unwrap_or("field");
                    let mname = self.sanitize_member(mraw, &mut m_used);
                    self.member_names.insert((ty_h, m_idx as u32), mname);
                }
            }
        }

        for (gv_h, gv) in self.module.global_variables.iter() {
            if gv.space == AddressSpace::Private {
                let raw = gv.name.as_deref().unwrap_or("global_var");
                let name = self.sanitize_unique(raw, &mut used);
                self.global_names.insert(gv_h, name);
            }
        }

        for (fn_h, func) in self.module.functions.iter() {
            let raw = func.name.as_deref().unwrap_or("helper");
            let name = self.sanitize_unique(raw, &mut used);
            self.func_names.insert(fn_h, name);
        }

        self.used_top_names = used;
    }

    pub(crate) fn sanitize_unique(&self, raw: &str, used: &mut HashSet<String>) -> String {
        let mut base = sanitize_base_ident(raw);
        if self.dialect.is_reserved_ident(&base)
            || self.uniform_field_names.contains(&base)
            || base.starts_with("_nv_")
            || base.starts_with("gl_")
            || base.contains("__")
        {
            base = format!("nv_{base}");
        }
        if !used.contains(&base) {
            used.insert(base.clone());
            return base;
        }
        let mut n = 1u32;
        loop {
            let candidate = format!("{base}_{n}");
            if !used.contains(&candidate) && !self.dialect.is_reserved_ident(&candidate) {
                used.insert(candidate.clone());
                return candidate;
            }
            n += 1;
        }
    }

    fn sanitize_member(&self, raw: &str, used: &mut HashSet<String>) -> String {
        let mut base = sanitize_base_ident(raw);
        if self.dialect.is_reserved_ident(&base) || base.starts_with("gl_") || base.contains("__") {
            base = format!("m_{base}");
        }
        if !used.contains(&base) {
            used.insert(base.clone());
            return base;
        }
        let mut n = 1u32;
        loop {
            let candidate = format!("{base}_{n}");
            if !used.contains(&candidate) {
                used.insert(candidate.clone());
                return candidate;
            }
            n += 1;
        }
    }

    pub(crate) fn type_name(&self, ty_h: Handle<Type>) -> String {
        self.type_names
            .get(&ty_h)
            .cloned()
            .unwrap_or_else(|| format!("NvStruct{}", ty_h.index()))
    }

    pub(crate) fn member_name(&self, ty_h: Handle<Type>, member_idx: u32) -> String {
        self.member_names
            .get(&(ty_h, member_idx))
            .cloned()
            .unwrap_or_else(|| format!("m{member_idx}"))
    }

    pub(crate) fn func_name(&self, fn_h: Handle<Function>) -> String {
        self.func_names
            .get(&fn_h)
            .cloned()
            .unwrap_or_else(|| format!("nv_fn_{}", fn_h.index()))
    }

    fn format_helper_signature(
        &self,
        fn_h: Handle<Function>,
        func: &Function,
    ) -> Result<String, CompileError> {
        let ret = match &func.result {
            Some(res) => self.format_type_handle(res.ty)?,
            None => "void".to_owned(),
        };
        let fname = self.func_name(fn_h);
        let mut sig = format!("{ret} {fname}(");
        let mut local_used = self.used_top_names.clone();
        for (idx, arg) in func.arguments.iter().enumerate() {
            if idx > 0 {
                sig.push_str(", ");
            }
            let raw = arg.name.as_deref().unwrap_or("arg");
            let aname = self.sanitize_unique(raw, &mut local_used);
            match &self.module.types[arg.ty].inner {
                TypeInner::Pointer { base, .. } => {
                    let decl = self.format_var_decl(*base, &aname)?;
                    let _ = write!(sig, "inout {decl}");
                }
                _ => {
                    let decl = self.format_var_decl(arg.ty, &aname)?;
                    sig.push_str(&decl);
                }
            }
        }
        sig.push(')');
        Ok(sig)
    }

    fn emit_function_body(
        &self,
        func: &Function,
        func_info: &FunctionInfo,
        is_entry: bool,
        out: &mut String,
    ) -> Result<(), CompileError> {
        let mut local_used = self.used_top_names.clone();
        let mut arg_names = Vec::with_capacity(func.arguments.len());
        for arg in &func.arguments {
            let raw = arg.name.as_deref().unwrap_or("arg");
            arg_names.push(self.sanitize_unique(raw, &mut local_used));
        }

        let mut local_names = HashMap::new();
        for (lv_h, lv) in func.local_variables.iter() {
            let raw = lv.name.as_deref().unwrap_or("v");
            let name = self.sanitize_unique(raw, &mut local_used);
            local_names.insert(lv_h, name);
        }

        let use_counts = count_expression_uses(func);
        let mut writer = ExprWriter {
            ctx: self,
            func,
            func_info,
            is_entry,
            arg_names,
            local_names,
            baked: HashMap::new(),
            use_counts,
            loop_counter: 0,
            switch_counter: 0,
            loop_stack: Vec::new(),
            switch_depth: 0,
        };

        for (lv_h, lv) in func.local_variables.iter() {
            let lname = writer
                .local_names
                .get(&lv_h)
                .cloned()
                .unwrap_or_else(|| format!("_nv_v{}", lv_h.index()));
            let decl = self.format_var_decl(lv.ty, &lname)?;
            if !self.dialect.supports_array_constructors()
                && matches!(self.module.types[lv.ty].inner, TypeInner::Array { .. })
            {
                let _ = writeln!(out, "    {decl};");
                writer.emit_array_init(&lname, lv.ty, lv.init, "    ", out)?;
            } else {
                let init = match lv.init {
                    Some(init_h) => writer.write_expr(init_h)?,
                    None => self.format_zero_value(lv.ty)?,
                };
                let _ = writeln!(out, "    {decl} = {init};");
            }
        }

        writer.emit_block(&func.body, 1, out)
    }
}

fn sanitize_base_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(1));
    for (i, ch) in raw.chars().enumerate() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if i == 0 && ch.is_ascii_digit() {
                out.push('_');
            }
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('v');
    }
    out
}

fn scan_calls_for_arg(block: &Block, func: &Function, arg_index: u32, whole_input: &mut bool) {
    for stmt in block.iter() {
        match stmt {
            Statement::Block(b) => scan_calls_for_arg(b, func, arg_index, whole_input),
            Statement::If { accept, reject, .. } => {
                scan_calls_for_arg(accept, func, arg_index, whole_input);
                scan_calls_for_arg(reject, func, arg_index, whole_input);
            }
            Statement::Switch { cases, .. } => {
                for c in cases {
                    scan_calls_for_arg(&c.body, func, arg_index, whole_input);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                scan_calls_for_arg(body, func, arg_index, whole_input);
                scan_calls_for_arg(continuing, func, arg_index, whole_input);
            }
            Statement::Call { arguments, .. }
                if arguments.iter().any(|&a| {
                    matches!(func.expressions[a], Expression::FunctionArgument(idx) if idx == arg_index)
                }) =>
            {
                *whole_input = true;
            }
            _ => {}
        }
    }
}
