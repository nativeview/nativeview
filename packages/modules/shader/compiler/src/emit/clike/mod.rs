//! Shared C-like Naga IR printer parameterized by [`ClikeDialect`] for SkSL/AGSL and GLSL ES 3.00.

mod control;
mod expr;
mod loop_bound;
mod math;
mod reserved;
mod stmt;
mod types;
mod usage;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use naga::proc::TypeResolution;
use naga::valid::{FunctionInfo, ModuleInfo};
use naga::{
    AddressSpace, Expression, Function, GlobalVariable, Handle, Module, Scalar, Type, TypeInner,
    VectorSize,
};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::reflect::{
    FragmentContract, FragmentOutput, PositionInput, ShaderReflection, UniformFieldKind,
};
use expr::ExprWriter;
use usage::{UsageSummary, count_expression_uses, scan_usage};

pub(crate) use reserved::is_reserved_clike_ident;

/// Language dialect hooks separating SkSL/AGSL from GLSL ES 3.00 over the shared IR emitter.
pub(crate) trait ClikeDialect {
    fn language(&self) -> ShaderLanguage;
    fn write_header(&self, out: &mut String, reflection: &ShaderReflection);
    fn needs_synthetic_resolution(
        &self,
        _reflection: &ShaderReflection,
        _contract: &FragmentContract,
    ) -> bool {
        false
    }
    fn scalar_type(&self, scalar: Scalar) -> Result<&'static str, String>;
    fn vector_type(&self, size: VectorSize, scalar: Scalar) -> Result<&'static str, String>;
    fn matrix_type(&self, columns: VectorSize, rows: VectorSize) -> Result<&'static str, String>;
    fn uniform_field_type(&self, kind: UniformFieldKind) -> Result<&'static str, String>;
    fn frag_coord_ident(&self) -> &'static str;
    fn write_entry_signature(
        &self,
        out: &mut String,
        reflection: &ShaderReflection,
        contract: &FragmentContract,
    );
    fn write_entry_return(&self, out: &mut String, indent: &str, expr_str: &str);
    fn is_reserved_ident(&self, name: &str) -> bool;
    fn supports_uint(&self) -> bool;
    fn supports_bitwise(&self) -> bool;
    fn supports_int_modulo(&self) -> bool;
    fn supports_es3_matrix_ops(&self) -> bool;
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
pub(crate) enum ControlFrame {
    LoopDirect {
        loop_id: usize,
    },
    LoopWrapped {
        loop_id: usize,
    },
    SwitchNative {
        propagated_cont: Option<usize>,
    },
    SwitchLoop {
        propagated_cont: Option<usize>,
    },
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
    pub(crate) usage: UsageSummary,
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
    let mut ctx = ClikeContext::new(dialect, module, info, reflection, contract);
    ctx.assign_top_level_names();

    let mut out = String::with_capacity(2048);
    dialect.write_header(&mut out, reflection);

    // 1. Flattened top-level uniforms (+ synthetic `iResolution` when GLSL needs Y-flip).
    let synthetic_res = dialect.needs_synthetic_resolution(reflection, contract);
    let mut wrote_uniform = false;
    if synthetic_res {
        let ty = dialect
            .uniform_field_type(UniformFieldKind::Vec2)
            .map_err(|m| ctx.err(m))?;
        let _ = writeln!(out, "uniform {ty} iResolution;");
        wrote_uniform = true;
    }
    for (idx, field) in reflection.fields.iter().enumerate() {
        let member_idx = idx as u32;
        let is_unused_pad = field.name.starts_with("_pad")
            && !ctx.usage.whole_uniform_loaded
            && !ctx.usage.used_uniform_members.contains(&member_idx);
        if is_unused_pad {
            continue;
        }
        let ty = dialect
            .uniform_field_type(field.kind)
            .map_err(|m| ctx.err(m))?;
        let _ = writeln!(out, "uniform {ty} {};", field.name);
        wrote_uniform = true;
    }
    if wrote_uniform {
        out.push('\n');
    }

    // 2. User-defined structs (topological order in Naga's type arena).
    for (ty_h, ty) in module.types.iter() {
        let TypeInner::Struct { members, .. } = &ty.inner else {
            continue;
        };
        if contract.uniform_struct_ty == Some(ty_h) && !ctx.usage.whole_uniform_loaded {
            continue;
        }
        if matches!(
            contract.position_input,
            PositionInput::StructMember { struct_ty, .. } if struct_ty == ty_h
        ) && !ctx.usage.whole_input_struct_used
        {
            continue;
        }
        if matches!(
            contract.output_kind,
            FragmentOutput::StructMember { struct_ty, .. } if struct_ty == ty_h
        ) && !ctx.usage.output_struct_used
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
            if !dialect.supports_array_constructors()
                && matches!(module.types[gv.ty].inner, TypeInner::Array { .. })
            {
                return Err(ctx.err(
                    "SkSL ES2 does not support initialized module-scope private arrays",
                ));
            }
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
    dialect.write_entry_signature(&mut out, reflection, contract);
    let ep_info = info.get_entry_point(contract.entry_point_index);
    ctx.emit_function_body(&ep.function, ep_info, true, &mut out)?;
    out.push_str("}\n");

    Ok(out)
}

impl<'a, D: ClikeDialect> ClikeContext<'a, D> {
    fn new(
        dialect: &'a D,
        module: &'a Module,
        info: &ModuleInfo,
        reflection: &'a ShaderReflection,
        contract: &'a FragmentContract,
    ) -> Self {
        let mut uniform_field_names: HashSet<String> =
            reflection.fields.iter().map(|f| f.name.clone()).collect();
        if dialect.needs_synthetic_resolution(reflection, contract) {
            uniform_field_names.insert("iResolution".to_owned());
        }
        let used_top_names = uniform_field_names.clone();
        let usage = scan_usage(module, info, contract);
        Self {
            dialect,
            module,
            reflection,
            contract,
            type_names: HashMap::new(),
            member_names: HashMap::new(),
            func_names: HashMap::new(),
            global_names: HashMap::new(),
            usage,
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
            || base.starts_with("sk_")
            || base.starts_with('_')
        {
            let trimmed = base.trim_start_matches('_');
            base = if trimmed.is_empty() {
                "nv_v".to_owned()
            } else {
                format!("nv_{trimmed}")
            };
        }
        if !used.contains(&base) {
            used.insert(base.clone());
            return base;
        }
        let mut n = 1u32;
        loop {
            let candidate = if base.ends_with('_') {
                format!("{base}u{n}")
            } else {
                format!("{base}_{n}")
            };
            if !used.contains(&candidate) && !self.dialect.is_reserved_ident(&candidate) {
                used.insert(candidate.clone());
                return candidate;
            }
            n += 1;
        }
    }

    fn sanitize_member(&self, raw: &str, used: &mut HashSet<String>) -> String {
        let mut base = sanitize_base_ident(raw);
        if self.dialect.is_reserved_ident(&base)
            || base.starts_with("gl_")
            || base.starts_with("sk_")
            || base.starts_with("_nv_")
            || base.starts_with('_')
        {
            let trimmed = base.trim_start_matches('_');
            base = if trimmed.is_empty() {
                "m_v".to_owned()
            } else {
                format!("m_{trimmed}")
            };
        }
        if !used.contains(&base) {
            used.insert(base.clone());
            return base;
        }
        let mut n = 1u32;
        loop {
            let candidate = if base.ends_with('_') {
                format!("{base}u{n}")
            } else {
                format!("{base}_{n}")
            };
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
                TypeInner::Pointer { base, space } => {
                    let decl = self.format_var_decl(*base, &aname)?;
                    match space {
                        AddressSpace::Function | AddressSpace::Private => {
                            let _ = write!(sig, "inout {decl}");
                        }
                        AddressSpace::Uniform => {
                            // Uniform pointers are read-only; pass by value since GLSL/SkSL
                            // forbids `inout` on uniform variables and expressions.
                            sig.push_str(&decl);
                        }
                        other => {
                            return Err(self.err(format!(
                                "unsupported pointer address space {other:?} in helper parameter"
                            )));
                        }
                    }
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

        let use_counts = count_expression_uses(
            self.module,
            func,
            func_info,
            self.dialect.supports_uint(),
            self.dialect.supports_isnan_isinf(),
        );
        let mut writer = ExprWriter {
            ctx: self,
            func,
            func_info,
            is_entry,
            arg_names,
            local_names,
            baked: HashMap::new(),
            predeclared: HashSet::new(),
            use_counts,
            loop_counter: 0,
            switch_counter: 0,
            control_stack: Vec::new(),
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

        // Pre-materialize referenced constant / zero-value arrays in SkSL ES2 (which lacks array
        // constructor syntax and where Naga pre-emits Constant/ZeroValue outside Statement::Emit).
        if !self.dialect.supports_array_constructors() {
            for (expr_h, expr) in func.expressions.iter() {
                if !matches!(expr, Expression::Constant(_) | Expression::ZeroValue(_)) {
                    continue;
                }
                if writer.use_counts.get(&expr_h).copied().unwrap_or(0) == 0 {
                    continue;
                }
                if let TypeResolution::Handle(ty_h) = func_info[expr_h].ty
                    && matches!(self.module.types[ty_h].inner, TypeInner::Array { .. })
                {
                    let temp_name = format!("_nv_e{}", expr_h.index());
                    let decl = self.format_var_decl(ty_h, &temp_name)?;
                    let _ = writeln!(out, "    {decl};");
                    writer.emit_array_init(&temp_name, ty_h, Some(expr_h), "    ", out)?;
                    writer.baked.insert(expr_h, temp_name);
                }
            }
        }

        writer.emit_block(&func.body, 1, out)
    }
}

fn sanitize_base_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(1));
    for (i, ch) in raw.chars().enumerate() {
        let mapped = if ch.is_ascii_alphanumeric() || ch == '_' {
            if i == 0 && ch.is_ascii_digit() {
                out.push('_');
            }
            ch
        } else {
            '_'
        };
        if mapped == '_' && out.ends_with('_') {
            out.push_str("u_");
        } else {
            out.push(mapped);
        }
    }
    if out.is_empty() {
        out.push('v');
    }
    out
}
