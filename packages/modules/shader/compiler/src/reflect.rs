//! Native View Engine fragment shader contract validation, uniform reflection, and zero-allocation
//! std140 uniform packing.

use naga::{
    AddressSpace, Binding, BuiltIn, GlobalVariable, Handle, Module, ResourceBinding, Scalar,
    ScalarKind, ShaderStage, Type, TypeInner, VectorSize,
};
use nativeview_shader::{
    MAX_SHADER_UNIFORMS, ShaderUniformsView, UniformNameHash, is_valid_uniform_name, sanitize_f32,
};

use crate::CompileError;
use crate::emit::is_reserved_uniform_ident;

/// Supported scalar/vector uniform struct field type in the Native View Engine fragment profile.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UniformFieldKind {
    /// 32-bit float (`f32`).
    Float = 0,
    /// 2-component 32-bit float vector (`vec2<f32>`).
    Vec2 = 1,
    /// 3-component 32-bit float vector (`vec3<f32>`).
    Vec3 = 2,
    /// 4-component 32-bit float vector (`vec4<f32>` or RGBA color).
    Vec4 = 3,
    /// 32-bit signed integer (`i32`).
    Int = 4,
    /// 32-bit unsigned integer (`u32`).
    Uint = 5,
}

impl UniformFieldKind {
    const BYTE_SIZES: [u32; 6] = [4, 8, 12, 16, 4, 4];

    /// Byte size of the field value in std140/WGSL memory layout.
    #[inline]
    pub const fn size_bytes(self) -> u32 {
        Self::BYTE_SIZES[self as usize]
    }
}

/// Reflected member of the single `@group(0) @binding(0) var<uniform>` struct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniformField {
    /// Verbatim WGSL struct member identifier.
    pub name: String,
    /// Precomputed 64-bit `xxh64` hash of [`Self::name`] for zero-overhead uniform lookup.
    pub name_hash: UniformNameHash,
    /// Reflected scalar or vector field type.
    pub kind: UniformFieldKind,
    /// Exact byte offset within the std140/WGSL uniform buffer.
    pub offset_bytes: u32,
    /// Exact byte size of this field.
    pub size_bytes: u32,
    /// `true` for engine-supplied built-ins (`iResolution`, `iTime`, `iScale`).
    pub is_builtin: bool,
}

/// Complete reflection metadata for a validated Native View Engine fragment shader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderReflection {
    /// Entry point function name in the validated WGSL module.
    pub entry_point: String,
    /// Struct type name of the uniform block, if declared.
    pub uniform_struct_name: Option<String>,
    /// Global variable identifier of `@group(0) @binding(0) var<uniform>`, if declared.
    pub uniform_binding_name: Option<String>,
    /// `true` when `iResolution: vec2<f32>` is present in the uniform block.
    pub uses_resolution: bool,
    /// `true` when `iTime: f32` is present in the uniform block.
    pub uses_time: bool,
    /// `true` when `iScale: f32` is present in the uniform block.
    pub uses_scale: bool,
    /// Reflected uniform struct fields in declaration order.
    pub fields: Vec<UniformField>,
    /// Total std140 uniform buffer size in bytes (rounded up to a 16-byte multiple when non-empty).
    pub std140_size_bytes: u32,
}

impl ShaderReflection {
    /// Packs `iResolution`, `iTime`, `iScale`, and user [`ShaderUniformsView`] values into `out`
    /// using the exact std140/WGSL offsets in [`Self::fields`].
    ///
    /// Performs **zero heap allocations**. Returns the byte count written (`std140_size_bytes`), or
    /// `0` if the shader declares no uniform block or `out` is smaller than
    /// [`Self::std140_size_bytes`].
    pub fn pack_std140(
        &self,
        width: f32,
        height: f32,
        time_s: f32,
        scale: f32,
        uniforms: Option<ShaderUniformsView<'_>>,
        out: &mut [u8],
    ) -> usize {
        let total = self.std140_size_bytes as usize;
        if total == 0 || out.len() < total {
            return 0;
        }
        out[..total].fill(0);

        let w = sanitize_f32(width);
        let h = sanitize_f32(height);
        let t = sanitize_f32(time_s);
        let sc = sanitize_f32(if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        });

        for field in &self.fields {
            let off = field.offset_bytes as usize;
            let size = field.kind.size_bytes() as usize;
            let Some(end) = off.checked_add(size) else {
                continue;
            };
            if end > total {
                continue;
            }
            let dst = &mut out[off..end];

            if field.is_builtin {
                match field.name.as_str() {
                    "iResolution" if size == 8 => {
                        dst[0..4].copy_from_slice(&w.to_le_bytes());
                        dst[4..8].copy_from_slice(&h.to_le_bytes());
                    }
                    "iTime" if size == 4 => {
                        dst[0..4].copy_from_slice(&t.to_le_bytes());
                    }
                    "iScale" if size == 4 => {
                        dst[0..4].copy_from_slice(&sc.to_le_bytes());
                    }
                    _ => {}
                }
                continue;
            }

            let Some(uview) = uniforms else {
                continue;
            };
            let Some(val) = uview.get_by_hash_and_name(field.name_hash, &field.name) else {
                continue;
            };

            match field.kind {
                UniformFieldKind::Float => {
                    if let Some(v) = val.as_float() {
                        dst[0..4].copy_from_slice(&sanitize_f32(v).to_le_bytes());
                    }
                }
                UniformFieldKind::Vec2 => {
                    if let Some([x, y]) = val.as_vec2() {
                        dst[0..4].copy_from_slice(&sanitize_f32(x).to_le_bytes());
                        dst[4..8].copy_from_slice(&sanitize_f32(y).to_le_bytes());
                    }
                }
                UniformFieldKind::Vec3 => {
                    if let Some([x, y, z]) = val.as_vec3() {
                        dst[0..4].copy_from_slice(&sanitize_f32(x).to_le_bytes());
                        dst[4..8].copy_from_slice(&sanitize_f32(y).to_le_bytes());
                        dst[8..12].copy_from_slice(&sanitize_f32(z).to_le_bytes());
                    }
                }
                UniformFieldKind::Vec4 => {
                    if let Some([r, g, b, a]) = val.as_rgba_f32() {
                        dst[0..4].copy_from_slice(&sanitize_f32(r).to_le_bytes());
                        dst[4..8].copy_from_slice(&sanitize_f32(g).to_le_bytes());
                        dst[8..12].copy_from_slice(&sanitize_f32(b).to_le_bytes());
                        dst[12..16].copy_from_slice(&sanitize_f32(a).to_le_bytes());
                    }
                }
                UniformFieldKind::Int => {
                    if let Some(i) = val.as_int() {
                        dst[0..4].copy_from_slice(&i.to_le_bytes());
                    }
                }
                UniformFieldKind::Uint => {
                    if let Some(i) = val.as_int() {
                        dst[0..4].copy_from_slice(&(i as u32).to_le_bytes());
                    }
                }
            }
        }

        total
    }
}

/// Internal contract details passed to target emitters.
#[derive(Debug, Clone)]
pub(crate) struct FragmentContract {
    pub(crate) entry_point_index: usize,
    pub(crate) position_input: PositionInput,
    pub(crate) output_kind: FragmentOutput,
    pub(crate) uniform_global: Option<Handle<GlobalVariable>>,
    pub(crate) uniform_struct_ty: Option<Handle<Type>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PositionInput {
    None,
    DirectArg {
        arg_index: u32,
    },
    StructMember {
        arg_index: u32,
        struct_ty: Handle<Type>,
        member_index: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FragmentOutput {
    Direct,
    StructMember {
        struct_ty: Handle<Type>,
        member_index: u32,
    },
}

/// Validates the Native View Engine fragment shader contract on `module` and extracts reflection.
pub(crate) fn reflect_fragment_module(
    module: &Module,
) -> Result<(ShaderReflection, FragmentContract), CompileError> {
    if !module.overrides.is_empty() {
        return Err(CompileError::UnsupportedContract(
            "WGSL override constants are not supported in the portable fragment profile".to_owned(),
        ));
    }

    // 1. Validate entry points: exactly one @fragment entry point and zero non-fragment stages.
    let mut fragment_index: Option<usize> = None;
    for (idx, ep) in module.entry_points.iter().enumerate() {
        if ep.stage != ShaderStage::Fragment {
            return Err(CompileError::UnsupportedContract(format!(
                "entry point `{}` has stage {:?}; only @fragment entry points are supported",
                ep.name, ep.stage
            )));
        }
        if fragment_index.is_some() {
            return Err(CompileError::UnsupportedContract(format!(
                "multiple @fragment entry points are not supported (found second `{}`)",
                ep.name
            )));
        }
        fragment_index = Some(idx);
    }
    let Some(entry_point_index) = fragment_index else {
        return Err(CompileError::UnsupportedContract(
            "shader must define exactly one @fragment entry point (found none)".to_owned(),
        ));
    };

    let ep = &module.entry_points[entry_point_index];

    // 2. Validate entry point inputs: at most one @builtin(position) vec4<f32> (direct or struct).
    let position_input = validate_entry_inputs(module, &ep.function)?;

    // 3. Validate entry point output: @location(0) vec4<f32> (direct or output struct).
    let output_kind = validate_entry_output(module, &ep.function)?;

    // 4. Validate global variables: allow private globals + at most one @group(0) @binding(0) uniform.
    let mut uniform_global: Option<Handle<GlobalVariable>> = None;
    for (gv_handle, gv) in module.global_variables.iter() {
        match gv.space {
            AddressSpace::Private => {}
            AddressSpace::Uniform => {
                if gv.binding != Some(ResourceBinding { group: 0, binding: 0 }) {
                    return Err(CompileError::UnsupportedContract(format!(
                        "uniform global `{}` must use @group(0) @binding(0) (found {:?})",
                        gv.name.as_deref().unwrap_or("<unnamed>"),
                        gv.binding
                    )));
                }
                if uniform_global.is_some() {
                    return Err(CompileError::UnsupportedContract(
                        "at most one @group(0) @binding(0) var<uniform> binding is supported"
                            .to_owned(),
                    ));
                }
                uniform_global = Some(gv_handle);
            }
            AddressSpace::Handle => {
                return Err(CompileError::UnsupportedContract(format!(
                    "texture/sampler binding `{}` is not supported in the portable fragment profile",
                    gv.name.as_deref().unwrap_or("<unnamed>")
                )));
            }
            AddressSpace::Storage { .. } => {
                return Err(CompileError::UnsupportedContract(format!(
                    "storage buffer binding `{}` is not supported in the portable fragment profile",
                    gv.name.as_deref().unwrap_or("<unnamed>")
                )));
            }
            other => {
                return Err(CompileError::UnsupportedContract(format!(
                    "global `{}` in address space {:?} is not supported in the portable fragment profile",
                    gv.name.as_deref().unwrap_or("<unnamed>"),
                    other
                )));
            }
        }
    }

    // 5. Reflect uniform struct fields and std140 layout.
    let mut uniform_struct_name = None;
    let mut uniform_binding_name = None;
    let mut uniform_struct_ty = None;
    let mut uses_resolution = false;
    let mut uses_time = false;
    let mut uses_scale = false;
    let mut fields = Vec::new();
    let mut std140_size_bytes = 0u32;

    if let Some(gv_handle) = uniform_global {
        let gv = &module.global_variables[gv_handle];
        uniform_binding_name = gv.name.clone();
        let ty = &module.types[gv.ty];
        let TypeInner::Struct { members, span } = &ty.inner else {
            return Err(CompileError::UnsupportedContract(
                "@group(0) @binding(0) var<uniform> must have a struct type".to_owned(),
            ));
        };
        uniform_struct_ty = Some(gv.ty);
        uniform_struct_name = ty.name.clone();

        if members.len() > MAX_SHADER_UNIFORMS {
            return Err(CompileError::UnsupportedContract(format!(
                "uniform struct declares {} fields, exceeding MAX_SHADER_UNIFORMS ({MAX_SHADER_UNIFORMS})",
                members.len()
            )));
        }

        for member in members {
            let Some(name) = member.name.as_deref() else {
                return Err(CompileError::UnsupportedContract(
                    "uniform struct member must be named".to_owned(),
                ));
            };
            validate_uniform_field_name(name)?;
            let kind = map_uniform_field_kind(&module.types[member.ty].inner).ok_or_else(|| {
                CompileError::UnsupportedContract(format!(
                    "uniform field `{name}` has unsupported type {:?} (allowed: f32, vec2<f32>, vec3<f32>, vec4<f32>, i32, u32)",
                    module.types[member.ty].inner
                ))
            })?;

            let is_builtin = match name {
                "iResolution" => {
                    if kind != UniformFieldKind::Vec2 {
                        return Err(CompileError::UnsupportedContract(
                            "built-in uniform `iResolution` must have type vec2<f32>".to_owned(),
                        ));
                    }
                    uses_resolution = true;
                    true
                }
                "iTime" => {
                    if kind != UniformFieldKind::Float {
                        return Err(CompileError::UnsupportedContract(
                            "built-in uniform `iTime` must have type f32".to_owned(),
                        ));
                    }
                    uses_time = true;
                    true
                }
                "iScale" => {
                    if kind != UniformFieldKind::Float {
                        return Err(CompileError::UnsupportedContract(
                            "built-in uniform `iScale` must have type f32".to_owned(),
                        ));
                    }
                    uses_scale = true;
                    true
                }
                _ => false,
            };

            fields.push(UniformField {
                name: name.to_owned(),
                name_hash: UniformNameHash::of(name),
                kind,
                offset_bytes: member.offset,
                size_bytes: kind.size_bytes(),
                is_builtin,
            });
        }

        if !fields.is_empty() {
            std140_size_bytes = span.div_ceil(16) * 16;
        }
    }

    let reflection = ShaderReflection {
        entry_point: ep.name.clone(),
        uniform_struct_name,
        uniform_binding_name,
        uses_resolution,
        uses_time,
        uses_scale,
        fields,
        std140_size_bytes,
    };

    let contract = FragmentContract {
        entry_point_index,
        position_input,
        output_kind,
        uniform_global,
        uniform_struct_ty,
    };

    Ok((reflection, contract))
}

fn validate_uniform_field_name(name: &str) -> Result<(), CompileError> {
    if !is_valid_uniform_name(name) {
        return Err(CompileError::UnsupportedContract(format!(
            "uniform field `{name}` is not a valid portable uniform identifier"
        )));
    }
    if name.starts_with("gl_")
        || name.starts_with("sk_")
        || name.starts_with("_nv_")
        || name.starts_with("__")
        || name.contains("__")
    {
        return Err(CompileError::UnsupportedContract(format!(
            "uniform field `{name}` uses a reserved prefix or double underscore"
        )));
    }
    if is_reserved_uniform_ident(name) {
        return Err(CompileError::UnsupportedContract(format!(
            "uniform field `{name}` collides with a reserved SkSL/GLSL keyword or builtin"
        )));
    }
    Ok(())
}

fn is_vec4_f32(inner: &TypeInner) -> bool {
    matches!(
        inner,
        TypeInner::Vector {
            size: VectorSize::Quad,
            scalar: Scalar {
                kind: ScalarKind::Float,
                width: 4,
            },
        }
    )
}

fn validate_entry_inputs(
    module: &Module,
    func: &naga::Function,
) -> Result<PositionInput, CompileError> {
    let mut position = PositionInput::None;
    for (idx, arg) in func.arguments.iter().enumerate() {
        let arg_index = idx as u32;
        if let Some(binding) = &arg.binding {
            if matches!(binding, Binding::BuiltIn(BuiltIn::Position { .. }))
                && is_vec4_f32(&module.types[arg.ty].inner)
            {
                if position != PositionInput::None {
                    return Err(CompileError::UnsupportedContract(
                        "duplicate @builtin(position) fragment inputs are not supported".to_owned(),
                    ));
                }
                position = PositionInput::DirectArg { arg_index };
            } else {
                return Err(CompileError::UnsupportedContract(format!(
                    "unsupported fragment input binding {binding:?}; only optional @builtin(position) vec4<f32> is allowed"
                )));
            }
        } else if let TypeInner::Struct { members, .. } = &module.types[arg.ty].inner {
            if members.is_empty() {
                return Err(CompileError::UnsupportedContract(
                    "empty fragment input struct is not supported".to_owned(),
                ));
            }
            for (m_idx, member) in members.iter().enumerate() {
                if matches!(member.binding, Some(Binding::BuiltIn(BuiltIn::Position { .. })))
                    && is_vec4_f32(&module.types[member.ty].inner)
                {
                    if position != PositionInput::None {
                        return Err(CompileError::UnsupportedContract(
                            "duplicate @builtin(position) fragment inputs are not supported"
                                .to_owned(),
                        ));
                    }
                    position = PositionInput::StructMember {
                        arg_index,
                        struct_ty: arg.ty,
                        member_index: m_idx as u32,
                    };
                } else {
                    return Err(CompileError::UnsupportedContract(format!(
                        "unsupported fragment input struct member `{}` with binding {:?}; only @builtin(position) vec4<f32> is allowed",
                        member.name.as_deref().unwrap_or("<unnamed>"),
                        member.binding
                    )));
                }
            }
        } else {
            return Err(CompileError::UnsupportedContract(
                "unsupported fragment entry point parameter; only optional @builtin(position) vec4<f32> is allowed".to_owned(),
            ));
        }
    }
    Ok(position)
}

fn validate_entry_output(
    module: &Module,
    func: &naga::Function,
) -> Result<FragmentOutput, CompileError> {
    let Some(result) = &func.result else {
        return Err(CompileError::UnsupportedContract(
            "@fragment entry point must return @location(0) vec4<f32>".to_owned(),
        ));
    };

    if let Some(binding) = &result.binding {
        if matches!(binding, Binding::Location { location: 0, .. })
            && is_vec4_f32(&module.types[result.ty].inner)
        {
            return Ok(FragmentOutput::Direct);
        }
        return Err(CompileError::UnsupportedContract(format!(
            "@fragment entry point must return @location(0) vec4<f32> (found binding {binding:?})"
        )));
    }

    if let TypeInner::Struct { members, .. } = &module.types[result.ty].inner {
        if members.len() == 1
            && matches!(
                members[0].binding,
                Some(Binding::Location { location: 0, .. })
            )
            && is_vec4_f32(&module.types[members[0].ty].inner)
        {
            return Ok(FragmentOutput::StructMember {
                struct_ty: result.ty,
                member_index: 0,
            });
        }
        return Err(CompileError::UnsupportedContract(
            "@fragment output struct must contain exactly one @location(0) vec4<f32> member"
                .to_owned(),
        ));
    }

    Err(CompileError::UnsupportedContract(
        "@fragment entry point must return @location(0) vec4<f32>".to_owned(),
    ))
}

fn map_uniform_field_kind(inner: &TypeInner) -> Option<UniformFieldKind> {
    match inner {
        TypeInner::Scalar(Scalar {
            kind: ScalarKind::Float,
            width: 4,
        }) => Some(UniformFieldKind::Float),
        TypeInner::Vector {
            size: VectorSize::Bi,
            scalar:
                Scalar {
                    kind: ScalarKind::Float,
                    width: 4,
                },
        } => Some(UniformFieldKind::Vec2),
        TypeInner::Vector {
            size: VectorSize::Tri,
            scalar:
                Scalar {
                    kind: ScalarKind::Float,
                    width: 4,
                },
        } => Some(UniformFieldKind::Vec3),
        TypeInner::Vector {
            size: VectorSize::Quad,
            scalar:
                Scalar {
                    kind: ScalarKind::Float,
                    width: 4,
                },
        } => Some(UniformFieldKind::Vec4),
        TypeInner::Scalar(Scalar {
            kind: ScalarKind::Sint,
            width: 4,
        }) => Some(UniformFieldKind::Int),
        TypeInner::Scalar(Scalar {
            kind: ScalarKind::Uint,
            width: 4,
        }) => Some(UniformFieldKind::Uint),
        _ => None,
    }
}
