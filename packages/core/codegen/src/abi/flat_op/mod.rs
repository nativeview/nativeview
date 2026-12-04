//! Generic Askama view-model and emitter for flat 4-byte-aligned (`u32`-word) operation-stream
//! codecs (`nativeview_codec::FlatOpStreamDesc`).
//!
//! One generic template per host language (`c`, `swift`, `java`, `dart`, `ts`) renders any
//! validated [`FlatOpStreamDesc`] into a zero-allocation streaming validator + decoder next to the
//! static `packages/core/host-*` runtimes. `nativeview-codegen` stays module-free: callers (such as
//! `nativeview-cli`) pass `&nativeview_canvas::DRAW_LIST_CODEC_DESC` or any other stream descriptor.

mod model;

use askama::Template;
use nativeview_codec::{FlatOpFieldType, FlatOpStreamDesc, FloatConstraint};

use super::model::U64Split;
use super::{CXX, DART, JAVA, SWIFT, TS, render};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// Validated scalar wire kind inside a [`FlatOpScalarField`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScalarKind {
    U32,
    ColorRgba,
    F32(FloatConstraint),
}

impl ScalarKind {
    pub(super) const fn is_float(self) -> bool {
        matches!(self, Self::F32(_))
    }

    /// `FloatConstraint::NonNegative`: readers reject `< 0` with `NegativeFloat`.
    pub(super) const fn rejects_negative(self) -> bool {
        matches!(self, Self::F32(FloatConstraint::NonNegative))
    }

    /// `FloatConstraint::Positive`: readers reject `<= 0` with `NonPositiveFloat`.
    pub(super) const fn rejects_non_positive(self) -> bool {
        matches!(self, Self::F32(FloatConstraint::Positive))
    }

    pub(super) const fn is_color(self) -> bool {
        matches!(self, Self::ColorRgba)
    }

    pub(super) const fn cxx_type(self) -> &'static str {
        match self {
            Self::U32 => "uint32_t",
            Self::ColorRgba => "ColorRgba",
            Self::F32(_) => "float",
        }
    }

    pub(super) const fn cxx_default(self) -> &'static str {
        match self {
            Self::U32 => "0u",
            Self::ColorRgba => "",
            Self::F32(_) => "0.0f",
        }
    }

    pub(super) const fn java_type(self) -> &'static str {
        match self {
            Self::U32 | Self::ColorRgba => "int",
            Self::F32(_) => "float",
        }
    }

    pub(super) const fn swift_type(self) -> &'static str {
        match self {
            Self::U32 | Self::ColorRgba => "UInt32",
            Self::F32(_) => "Float",
        }
    }

    pub(super) const fn dart_type(self) -> &'static str {
        match self {
            Self::U32 | Self::ColorRgba => "int",
            Self::F32(_) => "double",
        }
    }

    pub(super) const fn ts_type(self) -> &'static str {
        "number"
    }

    /// Scalar kind of a fixed one-word field (`None` for variable-length slices).
    pub(super) const fn of(ty: FlatOpFieldType) -> Option<Self> {
        match ty {
            FlatOpFieldType::U32 => Some(Self::U32),
            FlatOpFieldType::ColorRgba => Some(Self::ColorRgba),
            FlatOpFieldType::F32(constraint) => Some(Self::F32(constraint)),
            FlatOpFieldType::Point2Slice { .. } | FlatOpFieldType::StrSlice { .. } => None,
        }
    }
}

/// Role of an operation in an optional balanced push/pop scope discipline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScopeRole {
    None,
    Push,
    Pop,
}

/// One fixed scalar field inside an operation payload.
#[derive(Debug, Clone)]
pub(super) struct FlatOpScalarField<'a> {
    pub(super) name: &'a str,
    pub(super) camel: String,
    pub(super) byte_offset: usize,
    pub(super) arg_index: usize,
    pub(super) kind: ScalarKind,
}

/// One word-padded UTF-8 string slice inside an operation payload.
#[derive(Debug, Clone)]
pub(super) struct FlatOpStrSliceField<'a> {
    pub(super) name: &'a str,
    pub(super) camel: String,
    pub(super) arg_index: usize,
    pub(super) max_bytes: u32,
}

/// Trailing variable-length `(x, y)` `f32` vertex slice inside an operation payload.
#[derive(Debug, Clone)]
pub(super) struct FlatOpPointSliceField<'a> {
    pub(super) name: &'a str,
    pub(super) camel: String,
    pub(super) count_byte_offset: usize,
    pub(super) max_const_screaming: &'a str,
    pub(super) max_const_pascal: String,
    pub(super) max_const_camel: String,
    /// `F32` kind of every `(x, y)` coordinate (its `FloatConstraint`).
    pub(super) coord_kind: ScalarKind,
}

/// One non-point-slice sink argument (scalar or string) in exact declaration order.
#[derive(Debug, Clone)]
pub(super) struct FlatOpArg {
    pub(super) camel: String,
    pub(super) arg_index: usize,
    pub(super) kind: FlatOpArgKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FlatOpArgKind {
    Scalar(ScalarKind),
    Str,
}

impl FlatOpArg {
    pub(super) const fn swift_type(&self) -> &'static str {
        match self.kind {
            FlatOpArgKind::Scalar(k) => k.swift_type(),
            FlatOpArgKind::Str => "String",
        }
    }

    pub(super) const fn java_type(&self) -> &'static str {
        match self.kind {
            FlatOpArgKind::Scalar(k) => k.java_type(),
            FlatOpArgKind::Str => "String",
        }
    }

    pub(super) const fn dart_type(&self) -> &'static str {
        match self.kind {
            FlatOpArgKind::Scalar(k) => k.dart_type(),
            FlatOpArgKind::Str => "String",
        }
    }

    pub(super) const fn ts_type(&self) -> &'static str {
        match self.kind {
            FlatOpArgKind::Scalar(k) => k.ts_type(),
            FlatOpArgKind::Str => "string",
        }
    }
}

/// Ordered wire field inside an operation payload (used by ops containing `StrSlice`).
#[derive(Debug, Clone)]
pub(super) enum FlatOpStep<'a> {
    Scalar(FlatOpScalarField<'a>),
    StrSlice(FlatOpStrSliceField<'a>),
    Point2Slice(FlatOpPointSliceField<'a>),
}

impl<'a> FlatOpStep<'a> {
    pub(super) fn as_scalar(&self) -> Option<&FlatOpScalarField<'a>> {
        match self {
            Self::Scalar(f) => Some(f),
            _ => None,
        }
    }

    pub(super) fn as_str_slice(&self) -> Option<&FlatOpStrSliceField<'a>> {
        match self {
            Self::StrSlice(s) => Some(s),
            _ => None,
        }
    }

    pub(super) fn as_point_slice(&self) -> Option<&FlatOpPointSliceField<'a>> {
        match self {
            Self::Point2Slice(ps) => Some(ps),
            _ => None,
        }
    }
}

/// Deduplicated slice-length bound emitted as a stream constant.
#[derive(Debug, Clone)]
pub(super) struct FlatOpSliceLimit<'a> {
    pub(super) screaming: &'a str,
    pub(super) pascal: String,
    pub(super) camel: String,
    pub(super) max_len: u32,
}

/// Validated balanced push/pop scope metadata.
#[derive(Debug, Clone)]
pub(super) struct FlatOpScopeModel<'a> {
    pub(super) limit_screaming: &'a str,
    pub(super) limit_pascal: String,
    pub(super) limit_camel: String,
    pub(super) max_depth: u32,
    pub(super) pop_pascal: &'a str,
    pub(super) pop_snake: String,
}

/// One validated operation variant.
#[derive(Debug, Clone)]
pub(super) struct FlatOpModel<'a> {
    pub(super) name: &'a str,
    pub(super) snake: String,
    pub(super) camel: String,
    pub(super) screaming: String,
    pub(super) opcode: u32,
    pub(super) scope_role: ScopeRole,
    pub(super) scalars: Vec<FlatOpScalarField<'a>>,
    pub(super) str_slices: Vec<FlatOpStrSliceField<'a>>,
    pub(super) point_slice: Option<FlatOpPointSliceField<'a>>,
    pub(super) non_point_args: Vec<FlatOpArg>,
    pub(super) steps: Vec<FlatOpStep<'a>>,
    /// Byte length of all fixed fields plus any trailing `Point2Slice` length word
    /// (meaningful when `!has_str_slice()`).
    pub(super) fixed_bytes: usize,
}

impl FlatOpModel<'_> {
    pub(super) fn is_scope_push(&self) -> bool {
        self.scope_role == ScopeRole::Push
    }

    pub(super) fn is_scope_pop(&self) -> bool {
        self.scope_role == ScopeRole::Pop
    }

    pub(super) fn has_point_slice(&self) -> bool {
        self.point_slice.is_some()
    }

    pub(super) fn has_str_slice(&self) -> bool {
        !self.str_slices.is_empty()
    }
}

/// Complete validated view-model consumed by all 5 Askama flat-op templates.
#[derive(Debug, Clone)]
pub(super) struct FlatOpStreamModel<'a> {
    pub(super) name: &'a str,
    pub(super) snake: String,
    pub(super) screaming: String,
    pub(super) kind_name: &'a str,
    pub(super) kind: U64Split,
    pub(super) max_ops_screaming: &'a str,
    pub(super) max_ops_pascal: String,
    pub(super) max_ops_camel: String,
    pub(super) max_ops: u32,
    pub(super) slice_limits: Vec<FlatOpSliceLimit<'a>>,
    /// Fixed stream header fields after `op_count` (`byte_offset` from the buffer start).
    pub(super) header: Vec<FlatOpScalarField<'a>>,
    /// `op_count` word plus all header fields.
    pub(super) header_bytes: usize,
    pub(super) has_point_slice: bool,
    pub(super) has_str_slice: bool,
    pub(super) has_color: bool,
    pub(super) scope: Option<FlatOpScopeModel<'a>>,
    pub(super) ops: Vec<FlatOpModel<'a>>,
}

#[derive(Template)]
#[template(path = "c/flat_op_codec.hpp", escape = "none")]
struct CxxFlatOpCodec<'a> {
    m: &'a FlatOpStreamModel<'a>,
}

#[derive(Template)]
#[template(path = "swift/FlatOpCodec.swift", escape = "none")]
struct SwiftFlatOpCodec<'a> {
    m: &'a FlatOpStreamModel<'a>,
    import_nv_host: bool,
}

#[derive(Template)]
#[template(path = "java/FlatOpCodec.java", escape = "none")]
struct JavaFlatOpCodec<'a> {
    package: &'a str,
    m: &'a FlatOpStreamModel<'a>,
}

#[derive(Template)]
#[template(path = "dart/flat_op_codec.dart", escape = "none")]
struct DartFlatOpCodec<'a> {
    m: &'a FlatOpStreamModel<'a>,
}

#[derive(Template)]
#[template(path = "ts/flat_op_codec.ts", escape = "none")]
struct TsFlatOpCodec<'a> {
    m: &'a FlatOpStreamModel<'a>,
}

/// Generates C++, Swift, Java, Dart, and TypeScript flat word-op stream decoders for `desc`
/// (with Swift, Java, and Dart emitted into `packages/core/host-{swift,java,dart}` for standalone
/// codegen tests).
pub fn generate_flat_op_codec_files(
    desc: &FlatOpStreamDesc,
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let m = FlatOpStreamModel::new(desc)?;
    generate_flat_op_codec_files_with_targets(
        &m,
        (format!("{SWIFT}/Sources/NativeViewHost/Nv{}.generated.swift", m.name), false),
        Some((
            "io.github.nativeview.host.generated",
            format!("{JAVA}/main/java/io/github/nativeview/host/generated/Nv{}.java", m.name),
        )),
        format!("{DART}/lib/nv_{}.generated.dart", m.snake),
    )
}

/// Generates flat word-op stream decoders for module `cap_dir`, placing:
/// - Swift inside `packages/modules/<cap_dir>/apple/Sources/<swift_target>/` with `import NativeViewHost`
///   when `swift_target` is set (else `packages/core/host-swift/Sources/NativeViewHost/`),
/// - Java inside `<java_package>.generated` under `packages/modules/<cap_dir>/android/` when
///   `java_package` is set,
/// - Dart inside `packages/modules/<cap_dir>/dart/lib/src/`.
pub fn generate_flat_op_codec_files_for_module(
    desc: &FlatOpStreamDesc,
    cap_dir: &str,
    swift_target: Option<&str>,
    java_package: Option<&str>,
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let m = FlatOpStreamModel::new(desc)?;
    let swift_target_pair = match swift_target {
        Some(target) => (
            format!("packages/modules/{cap_dir}/apple/Sources/{target}/Nv{}.generated.swift", m.name),
            true,
        ),
        None => (format!("{SWIFT}/Sources/NativeViewHost/Nv{}.generated.swift", m.name), false),
    };
    let java_target = java_package.map(|pkg| {
        let pkg_path = pkg.replace('.', "/");
        (
            format!("{pkg}.generated"),
            format!(
                "packages/modules/{cap_dir}/android/src/main/java/{pkg_path}/generated/Nv{}.java",
                m.name
            ),
        )
    });
    let dart_path = format!("packages/modules/{cap_dir}/dart/lib/src/nv_{}.generated.dart", m.snake);
    generate_flat_op_codec_files_with_targets(
        &m,
        swift_target_pair,
        java_target.as_ref().map(|(pkg, path)| (pkg.as_str(), path.clone())),
        dart_path,
    )
}

fn generate_flat_op_codec_files_with_targets(
    m: &FlatOpStreamModel<'_>,
    (swift_path, import_nv_host): (String, bool),
    java_target: Option<(&str, String)>,
    dart_path: String,
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut files = Vec::with_capacity(5);
    files.push(render(
        &CxxFlatOpCodec { m },
        format!("{CXX}/include/nv/generated/nv_{}.generated.hpp", m.snake),
    )?);
    files.push(render(&SwiftFlatOpCodec { m, import_nv_host }, swift_path)?);
    if let Some((package, path)) = java_target {
        files.push(render(&JavaFlatOpCodec { package, m }, path)?);
    }
    files.push(render(&DartFlatOpCodec { m }, dart_path)?);
    files.push(render(
        &TsFlatOpCodec { m },
        format!("{TS}/src/generated/nv_{}.generated.ts", m.snake),
    )?);
    Ok(files)
}
