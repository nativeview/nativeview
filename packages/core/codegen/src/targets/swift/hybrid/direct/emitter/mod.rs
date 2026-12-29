//! Swift 6 Direct-First Hybrid emitter (`binding = "direct"`):
//! - Module constants & `#[event]` / `#[event(retained)]` structs (`Equatable, Sendable`)
//! - `impl = "rust"`: `protocol Hybrid<Name>Spec: Sendable` + `<Name>DirectClient`
//! - Delegates `impl = "host"` to [`super::host`].

mod methods;

use crate::naming::{swift_ident, to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectClientModel, enum_repr, enum_repr_swift_type, mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::super::codec_emitter::{swift_default_value, swift_param_type, swift_type};
use super::super::swift_label;
use super::batch::{emit_swift_batch_builder, emit_swift_direct_client_submit_batch};
use super::client::emit_swift_unified_client;
use super::codec::{emit_swift_wire_read, emit_swift_wire_write};
use super::host::emit_swift_direct_host;
use methods::emit_swift_direct_client_method;
pub(crate) use methods::swift_param_encode_throws;

pub(crate) fn emit_swift_direct_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(out, "public enum {pascal}DirectConstants {{");
    writeln!(
        out,
        "    public static let serviceId: UInt32 = 0x{:08X}",
        m.interface_id().raw()
    );
    writeln!(
        out,
        "    public static let schemaHash: UInt64 = 0x{:016X}",
        m.schema_hash(spec)
    );
    for (idx, mt) in m.methods.iter().enumerate() {
        writeln!(
            out,
            "    public static let method{}: UInt32 = {}",
            to_pascal_case(&mt.name),
            idx + 1
        );
    }
    for (idx, ev) in m.events.iter().enumerate() {
        writeln!(
            out,
            "    public static let event{}: UInt32 = {}",
            to_pascal_case(&ev.name),
            idx + 1
        );
    }
    writeln!(out, "}}");
    writeln!(out);

    for ev in &m.events {
        emit_swift_module_event(out, api, &pascal, ev, spec);
    }

    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_swift_batch_builder(out, b, spec);
    }

    match m.implementation {
        HybridImpl::Rust => emit_swift_direct_rust_client(out, m, spec),
        HybridImpl::Host => {
            emit_swift_direct_host(out, m, spec);
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("public protocol {pascal}Provider: Sendable"),
                m.doc.as_deref(),
            );
        }
    }

    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_swift_unified_client(out, api, &model, spec);
    }
}

fn emit_swift_module_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_name = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    write_triple_slash_doc(out, "", ev.doc.as_deref());
    writeln!(out, "public struct {ev_name}: Equatable, Sendable {{");
    api.push(
        &ev_name,
        GeneratedApiKind::Struct,
        format!("public struct {ev_name}: Equatable, Sendable"),
        ev.doc.as_deref(),
    );
    for p in &ev.params {
        let pname = swift_ident(&p.name);
        let pty = swift_type(&p.ty);
        writeln!(out, "    public var {pname}: {pty}");
        api.push_member(
            &ev_name,
            &pname,
            GeneratedApiKind::Field,
            format!("public var {pname}: {pty}"),
            None,
        );
    }
    write!(out, "    public init(");
    for (idx, p) in ev.params.iter().enumerate() {
        if idx > 0 {
            write!(out, ", ");
        }
        if crate::targets::hybrid_type_has_default(&p.ty, spec) {
            write!(
                out,
                "{}: {} = {}",
                swift_ident(&p.name),
                swift_type(&p.ty),
                swift_default_value(&p.ty, None, spec)
            );
        } else {
            write!(out, "{}: {}", swift_ident(&p.name), swift_type(&p.ty));
        }
    }
    writeln!(out, ") {{");
    for p in &ev.params {
        let pn = swift_ident(&p.name);
        writeln!(out, "        self.{pn} = {pn}");
    }
    writeln!(out, "    }}");
    writeln!(out, "    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {{");
    for p in &ev.params {
        emit_swift_wire_write(out, "        ", "w", &format!("self.{}", swift_ident(&p.name)), &p.ty, spec, 0);
    }
    writeln!(out, "    }}");
    writeln!(out, "    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> {ev_name} {{");
    if ev.params.is_empty() {
        writeln!(out, "        {ev_name}()");
    } else {
        let mut args = Vec::with_capacity(ev.params.len());
        for (idx, p) in ev.params.iter().enumerate() {
            let var = format!("_nvP{idx}");
            writeln!(out, "        let {var}: {}", swift_type(&p.ty));
            emit_swift_wire_read(out, "        ", "r", &var, &p.ty, spec, 0);
            args.push(format!("{}: {var}", swift_label(&p.name)));
        }
        writeln!(out, "        return {ev_name}({})", args.join(", "));
    }
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn swift_direct_sync_sig(method: &HybridMethodSpec, with_surface: bool) -> String {
    let mname = swift_ident(&to_camel_case(&method.name));
    let mut params = Vec::new();
    if with_surface {
        params.push("surface: NvSurfaceToken".to_owned());
    }
    for p in &method.params {
        let pty = if with_surface {
            swift_type(&p.ty)
        } else {
            swift_param_type(&p.ty)
        };
        params.push(format!("{}: {pty}", swift_ident(&p.name)));
    }
    let ret = swift_type(&method.return_type);
    let ret_part = if ret == "Void" {
        String::new()
    } else {
        format!(" -> {ret}")
    };
    format!("func {mname}({}) throws{ret_part}", params.join(", "))
}

pub(crate) fn swift_direct_async_sig(method: &HybridMethodSpec, with_surface: bool) -> String {
    let mname = swift_ident(&to_camel_case(&method.name));
    let mut params = Vec::new();
    if with_surface {
        params.push("surface: NvSurfaceToken".to_owned());
    }
    params.push("requestId: UInt64".to_owned());
    for p in &method.params {
        let pty = if with_surface {
            swift_type(&p.ty)
        } else {
            swift_param_type(&p.ty)
        };
        params.push(format!("{}: {pty}", swift_ident(&p.name)));
    }
    let ok_ty = swift_type(&method.return_type);
    params.push(format!("completion: @escaping @Sendable (Result<{ok_ty}, DirectError>) -> Void"));
    format!("func {mname}({})", params.join(", "))
}

pub(crate) fn swift_c_scalar_type(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "UInt8".to_owned(),
        HybridType::ModStatus => "Int32".to_owned(),
        HybridType::Handle(_) => "UInt64".to_owned(),
        HybridType::Enum(e) => enum_repr_swift_type(enum_repr(spec, e)).to_owned(),
        HybridType::Struct(s) => format!("NvHybrid{s}"),
        other => swift_type(other),
    }
}

pub(crate) fn swift_c_zero(ty: &HybridType) -> String {
    match ty {
        HybridType::Struct(s) => format!("NvHybrid{s}()"),
        HybridType::F32 | HybridType::F64 => "0.0".to_owned(),
        _ => "0".to_owned(),
    }
}

pub(crate) fn swift_to_c_scalar(expr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => format!("({expr} ? UInt8(1) : UInt8(0))"),
        HybridType::Enum(_) | HybridType::ModStatus => format!("{expr}.rawValue"),
        HybridType::Handle(_) => format!("try {expr}.requireRawValue()"),
        HybridType::Struct(_) => format!("try {expr}.toAbi()"),
        _ => expr.to_owned(),
    }
}

pub(crate) fn swift_from_c_scalar_throws(ty: &HybridType) -> bool {
    matches!(
        ty,
        HybridType::Bool
            | HybridType::ModStatus
            | HybridType::Handle(_)
            | HybridType::Enum(_)
            | HybridType::Struct(_)
    )
}

pub(crate) fn swift_from_c_scalar(expr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => format!("try decodeBoolAbi({expr})"),
        HybridType::ModStatus => format!("try ModStatus.decodeRaw({expr})"),
        HybridType::Handle(h) => format!(
            "try {{ let _nvH = {expr}; guard _nvH != 0 else {{ throw DirectError.status(ModStatus.codec.rawValue) }}; return {h}(rawValue: _nvH) }}()"
        ),
        HybridType::Enum(e) => format!("try {e}.decodeRaw({expr})"),
        HybridType::Struct(s) => format!("try {s}.fromAbi({expr})"),
        _ => expr.to_owned(),
    }
}

fn emit_swift_direct_rust_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(out, "public protocol Hybrid{pascal}Spec: Sendable {{");
    for method in &m.methods {
        if method.is_async {
            writeln!(out, "    {}", swift_direct_async_sig(method, false));
        } else {
            writeln!(out, "    {}", swift_direct_sync_sig(method, false));
        }
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
    writeln!(
        out,
        "public final class {pascal}DirectClient: Hybrid{pascal}Spec, @unchecked Sendable {{"
    );
    if !m.stateless {
        writeln!(out, "    private var handle: NvAppHandle?");
    }
    writeln!(out, "    public init() throws {{");
    writeln!(
        out,
        "        guard {}() == UInt32(NV_DIRECT_ABI_VERSION), {}() == {pascal}DirectConstants.schemaHash else {{ throw DirectError.status(ModStatus.schemaMismatch.rawValue) }}",
        mod_c_fn_name(&m.name, "abi_version"),
        mod_c_fn_name(&m.name, "schema_hash")
    );
    if !m.stateless {
        writeln!(out, "        guard let _h = {}() else {{ throw DirectError.status(ModStatus.nullHandle.rawValue) }}", mod_c_fn_name(&m.name, "create"));
        writeln!(out, "        self.handle = _h");
    }
    writeln!(out, "    }}");
    if !m.stateless {
        writeln!(out, "    deinit {{ if let _h = handle {{ {}(_h); handle = nil }} }}", mod_c_fn_name(&m.name, "destroy"));
    }

    for method in &m.methods {
        emit_swift_direct_client_method(out, m, method, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_swift_direct_client_submit_batch(out, b);
    }
    writeln!(out, "}}");
    writeln!(out, "#endif");
    writeln!(out);
}
