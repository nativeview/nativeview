//! Swift hybrid enums, structs (C ABI + `NvBinValue` codecs), module / view protocols, and the
//! vtable clients over the static `NativeViewHost` / `NativeViewHostAbi` runtime.

use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{HybridAliasSpec, HybridTaggedEnumSpec, HybridTaggedVariantFields};
use crate::writer::CodeWriter;

use super::codec_emitter::{
    emit_swift_bin_read, emit_swift_bin_write, emit_swift_nv_value, swift_default_value,
    swift_type,
};
use super::direct::codec::{
    emit_swift_struct_wire_methods, emit_swift_wire_read, emit_swift_wire_write,
};
use super::direct::emitter::emit_swift_direct_module;
use super::methods_emitter::{emit_swift_client_method, swift_method_sig};
use super::*;

pub(super) fn swift_type_has_default(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::TaggedEnum(_) => false,
        HybridType::Handle(name) => !spec.is_serializable_handle(name),
        HybridType::Box(inner) | HybridType::FixedArray { elem: inner, .. } => {
            swift_type_has_default(inner, spec)
        }
        HybridType::Struct(name) => spec
            .find_struct(name)
            .is_some_and(|s| s.fields.iter().all(|f| swift_type_has_default(&f.ty, spec))),
        _ => true,
    }
}

pub(super) fn emit_swift_handle(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    alias: &HybridAliasSpec,
) {
    let name = &alias.name;
    let tag = format!("{name}Tag");
    write_triple_slash_doc(out, "", alias.doc.as_deref());
    writeln!(out, "public enum {tag}: NvHandleTag {{");
    writeln!(out, "    public static let typeName = \"{name}\"");
    writeln!(out, "}}");
    let sig = format!("public typealias {name} = NvHandle<{tag}>");
    writeln!(out, "{sig}");
    writeln!(out);
    api.push(name, GeneratedApiKind::Struct, sig, alias.doc.as_deref());
}

pub(super) fn emit_swift_tagged_enum(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    te: &HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
) {
    let name = &te.name;
    let has_direct = spec_has_direct_modules(spec);
    let sendable = if has_direct { ", Sendable" } else { "" };
    let indirect = if spec.is_recursive_tagged_enum(name) {
        "indirect "
    } else {
        ""
    };
    let sig = format!("public {indirect}enum {name}: Equatable{sendable}");
    write_triple_slash_doc(out, "", te.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(name, GeneratedApiKind::Enum, sig, te.doc.as_deref());

    for v in &te.variants {
        let cname = swift_ident(&to_camel_case(&v.name));
        write_triple_slash_doc(out, "    ", v.doc.as_deref());
        let vsig = match &v.fields {
            HybridTaggedVariantFields::Unit => format!("case {cname}"),
            HybridTaggedVariantFields::Tuple(tys) => {
                let parts: Vec<String> = tys.iter().map(swift_type).collect();
                format!("case {cname}({})", parts.join(", "))
            }
            HybridTaggedVariantFields::Struct(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|f| format!("{}: {}", swift_label(&f.name), swift_type(&f.ty)))
                    .collect();
                format!("case {cname}({})", parts.join(", "))
            }
        };
        writeln!(out, "    {vsig}");
        api.push_member(name, &cname, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
    }

    if has_direct {
        writeln!(out);
        writeln!(
            out,
            "    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {{"
        );
        writeln!(out, "        switch self {{");
        for v in &te.variants {
            let cname = swift_ident(&to_camel_case(&v.name));
            match &v.fields {
                HybridTaggedVariantFields::Unit => {
                    writeln!(out, "        case .{cname}:");
                    writeln!(out, "            w.putU8({})", v.tag);
                }
                HybridTaggedVariantFields::Tuple(tys) => {
                    let binds: Vec<String> = (0..tys.len()).map(|i| format!("let _nvV{i}")).collect();
                    writeln!(out, "        case .{cname}({}):", binds.join(", "));
                    writeln!(out, "            w.putU8({})", v.tag);
                    for (i, ty) in tys.iter().enumerate() {
                        emit_swift_wire_write(
                            out,
                            "            ",
                            "w",
                            &format!("_nvV{i}"),
                            ty,
                            spec,
                            0,
                        );
                    }
                }
                HybridTaggedVariantFields::Struct(fields) => {
                    let binds: Vec<String> = fields
                        .iter()
                        .enumerate()
                        .map(|(i, f)| format!("{}: let _nvF{i}", swift_label(&f.name)))
                        .collect();
                    writeln!(out, "        case .{cname}({}):", binds.join(", "));
                    writeln!(out, "            w.putU8({})", v.tag);
                    for (i, f) in fields.iter().enumerate() {
                        emit_swift_wire_write(
                            out,
                            "            ",
                            "w",
                            &format!("_nvF{i}"),
                            &f.ty,
                            spec,
                            0,
                        );
                    }
                }
            }
        }
        writeln!(out, "        }}");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(
            out,
            "    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> {name} {{"
        );
        writeln!(out, "        try r.enterDepth()");
        writeln!(out, "        defer {{ r.leaveDepth() }}");
        writeln!(out, "        let _nvTag = try r.readU8()");
        writeln!(out, "        switch _nvTag {{");
        for v in &te.variants {
            let cname = swift_ident(&to_camel_case(&v.name));
            writeln!(out, "        case {}:", v.tag);
            match &v.fields {
                HybridTaggedVariantFields::Unit => {
                    writeln!(out, "            return .{cname}");
                }
                HybridTaggedVariantFields::Tuple(tys) => {
                    let mut args = Vec::with_capacity(tys.len());
                    for (i, ty) in tys.iter().enumerate() {
                        let var = format!("_nvV{i}");
                        writeln!(out, "            let {var}: {}", swift_type(ty));
                        emit_swift_wire_read(out, "            ", "r", &var, ty, spec, 0);
                        args.push(var);
                    }
                    writeln!(out, "            return .{cname}({})", args.join(", "));
                }
                HybridTaggedVariantFields::Struct(fields) => {
                    let mut args = Vec::with_capacity(fields.len());
                    for (i, f) in fields.iter().enumerate() {
                        let var = format!("_nvF{i}");
                        writeln!(out, "            let {var}: {}", swift_type(&f.ty));
                        emit_swift_wire_read(out, "            ", "r", &var, &f.ty, spec, 0);
                        args.push(format!("{}: {var}", swift_label(&f.name)));
                    }
                    writeln!(out, "            return .{cname}({})", args.join(", "));
                }
            }
        }
        writeln!(out, "        default:");
        writeln!(
            out,
            "            throw WireCodecError.invalidEnum(\"{name}\", Int64(_nvTag))"
        );
        writeln!(out, "        }}");
        writeln!(out, "    }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_swift_enum(out: &mut CodeWriter, api: &mut GeneratedApi, e: &HybridEnumSpec) {
    let raw = enum_repr_swift_type(e.repr_str());
    let conform = if raw == "UInt32" {
        "HybridEnum"
    } else {
        "HybridRawEnum"
    };
    let sig = format!("public enum {}: {raw}, {conform}", e.name);
    write_triple_slash_doc(out, "", e.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(&e.name, GeneratedApiKind::Enum, sig, e.doc.as_deref());
    for v in &e.variants {
        let vname = swift_ident(&v.name);
        let vsig = format!("case {vname} = {}", v.value);
        write_triple_slash_doc(out, "    ", v.doc.as_deref());
        writeln!(out, "    {vsig}");
        api.push_member(&e.name, &vname, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
    }
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_swift_struct(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) {
    let sendable = if spec_has_direct_modules(spec) {
        ", Sendable"
    } else {
        ""
    };
    let sig = format!("public struct {}: Equatable{sendable}", s.name);
    write_triple_slash_doc(out, "", s.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(&s.name, GeneratedApiKind::Struct, sig, s.doc.as_deref());
    for f in &s.fields {
        let fname = swift_ident(&f.name);
        let fty = swift_type(&f.ty);
        let fsig = format!("public var {fname}: {fty}");
        write_triple_slash_doc(out, "    ", f.doc.as_deref());
        writeln!(out, "    {fsig}");
        api.push_member(&s.name, &fname, GeneratedApiKind::Field, fsig, f.doc.as_deref());
    }
    writeln!(out);

    // Public memberwise init
    let all_fields_have_default = s.fields.iter().all(|f| swift_type_has_default(&f.ty, spec));
    write!(out, "    public init(");
    for (idx, f) in s.fields.iter().enumerate() {
        if idx > 0 {
            write!(out, ", ");
        }
        let fname = swift_ident(&f.name);
        if swift_type_has_default(&f.ty, spec) {
            write!(
                out,
                "{fname}: {} = {}",
                swift_type(&f.ty),
                swift_default_value(&f.ty, None, spec)
            );
        } else {
            write!(out, "{fname}: {}", swift_type(&f.ty));
        }
    }
    writeln!(out, ") {{");
    for f in &s.fields {
        let fname = swift_ident(&f.name);
        writeln!(out, "        self.{fname} = {fname}");
    }
    writeln!(out, "    }}");

    if s.is_pod(spec) {
        writeln!(out);
        writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
        // Throws when a `[T]` standing for a spec `[T; N]` holds another count (`.truncated` /
        // `.tooLarge`, like the binary codec). `self.` keeps a field named `self` from meaning
        // the receiver.
        writeln!(out, "    public func toAbi() throws -> NvHybrid{} {{", s.name);
        writeln!(out, "        var _nvRaw = NvHybrid{}()", s.name);
        for f in &s.fields {
            let field = format!("_nvRaw.{}", swift_member(&c_field_ident(&f.name)));
            let fname = swift_ident(&f.name);
            match &f.ty {
                HybridType::Enum(_) => writeln!(out, "        {field} = self.{fname}.rawValue"),
                HybridType::Struct(_) => writeln!(out, "        {field} = try self.{fname}.toAbi()"),
                HybridType::FixedArray { .. } => {
                    emit_swift_fixed_to_abi(out, &field, &format!("self.{fname}"), &f.ty);
                }
                _ => writeln!(out, "        {field} = self.{fname}"),
            }
        }
        writeln!(out, "        return _nvRaw");
        writeln!(out, "    }}");
        writeln!(out);

        writeln!(
            out,
            "    public static func fromAbi(_ raw: NvHybrid{}) throws -> {} {{",
            s.name, s.name
        );
        write!(out, "        {}(", s.name);
        for (idx, f) in s.fields.iter().enumerate() {
            if idx > 0 {
                write!(out, ", ");
            }
            let field = swift_member(&c_field_ident(&f.name));
            let label = swift_label(&f.name);
            match &f.ty {
                HybridType::Enum(e) => {
                    let decode = if spec.find_enum(e).is_none_or(|en| en.repr_str() == "u32") {
                        "decode"
                    } else {
                        "decodeRaw"
                    };
                    write!(out, "{label}: try {e}.{decode}(raw.{field})");
                }
                HybridType::Struct(st) => {
                    write!(out, "{label}: try {st}.fromAbi(raw.{field})")
                }
                HybridType::FixedArray { .. } => {
                    write!(out, "{label}: {}", swift_fixed_from_abi(&format!("raw.{field}"), &f.ty))
                }
                _ => write!(out, "{label}: raw.{field}"),
            }
        }
        writeln!(out, ")");
        writeln!(out, "    }}");
        writeln!(out, "#endif");
    }

    if all_fields_have_default && crate::targets::struct_supports_bin_codec(s, spec) {
        // `NvBinValue` map codec (field names reach the codec only through `self.` / `_nvOut.`).
        writeln!(out);
        writeln!(out, "    public func encodeBin(into w: inout BinWriter) throws(BinError) {{");
        writeln!(out, "        let _nvMap = w.beginMap({})", s.fields.len());
        for f in &s.fields {
            let fname = swift_ident(&f.name);
            let key_lit = escape_c_like_string(&f.name);
            writeln!(out, "        try w.writeMapKey(\"{key_lit}\")");
            emit_swift_bin_write(out, "        ", "w", &format!("self.{fname}"), &f.ty, 0);
        }
        writeln!(out, "        try w.end(_nvMap)");
        writeln!(out, "    }}");
        writeln!(out);

        writeln!(
            out,
            "    public static func decodeBin(from r: inout BinReader) throws -> {} {{",
            s.name
        );
        // Open the map first: malformed input throws before any default (e.g. `[T; N]`) is built.
        writeln!(out, "        let _nvCount = try r.beginMap()");
        writeln!(out, "        var _nvOut = {}()", s.name);
        writeln!(out, "        for _ in 0..<_nvCount {{");
        writeln!(out, "            switch try r.readMapKey() {{");
        for f in &s.fields {
            let fname = swift_ident(&f.name);
            let key_lit = escape_c_like_string(&f.name);
            writeln!(out, "            case \"{key_lit}\":");
            emit_swift_bin_read(out, "                ", "r", &format!("_nvOut.{fname}"), &f.ty, 0);
        }
        writeln!(out, "            default:");
        writeln!(out, "                try r.skipValue()");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        return _nvOut");
        writeln!(out, "    }}");
    }
    if spec_has_direct_modules(spec) {
        emit_swift_struct_wire_methods(out, s, spec);
    }
    writeln!(out, "}}");
    writeln!(out);
}

/// A POD `[T; N]` (nested too) in C is a homogeneous tuple of its innermost element: that
/// element's imported Swift type and the dimensions, outermost first.
fn swift_c_fixed_layout(ty: &HybridType) -> (&HybridType, String, Vec<usize>) {
    let (dims, elem) = ty.fixed_array_dims();
    let c_ty = match elem {
        HybridType::Enum(name) | HybridType::Struct(name) => format!("NvHybrid{name}"),
        other => swift_type(other),
    };
    (elem, c_ty, dims)
}

/// The flat C index of `_nvI0.._nvI{k}` in an array of `dims` (row-major).
fn swift_flat_index(dims: &[usize]) -> String {
    let mut flat = "_nvI0".to_string();
    for (k, len) in dims.iter().enumerate().skip(1) {
        flat = format!("({flat} * {len} + _nvI{k})");
    }
    flat
}

/// Copies the `[T]` (`[[T]]`, ...) `src` into the C tuple `dst` element by element, after checking
/// every level holds exactly its spec length.
fn emit_swift_fixed_to_abi(out: &mut CodeWriter, dst: &str, src: &str, ty: &HybridType) {
    let (elem, c_ty, dims) = swift_c_fixed_layout(ty);
    writeln!(out, "        try withUnsafeMutableBytes(of: &{dst}) {{ _nvBuf in");
    let mut indent = "            ".to_string();
    let mut value = src.to_string();
    for (k, len) in dims.iter().enumerate() {
        writeln!(out, "{indent}try BinError.requireCount({value}.count, exactly: {len})");
        writeln!(out, "{indent}for _nvI{k} in 0..<{len} {{");
        value = format!("{value}[_nvI{k}]");
        indent.push_str("    ");
    }
    let converted = match elem {
        HybridType::Enum(_) => format!("{value}.rawValue"),
        HybridType::Struct(_) => format!("try {value}.toAbi()"),
        _ => value,
    };
    let flat = swift_flat_index(&dims);
    writeln!(
        out,
        "{indent}_nvBuf.storeBytes(of: {converted}, toByteOffset: {flat} * MemoryLayout<{c_ty}>.stride, as: {c_ty}.self)"
    );
    for _ in &dims {
        indent.truncate(indent.len() - 4);
        writeln!(out, "{indent}}}");
    }
    writeln!(out, "        }}");
}

/// The `[T]` (`[[T]]`, ...) read element by element out of the C tuple `src`.
fn swift_fixed_from_abi(src: &str, ty: &HybridType) -> String {
    let (elem, c_ty, dims) = swift_c_fixed_layout(ty);
    let load = format!(
        "_nvBuf.load(fromByteOffset: {} * MemoryLayout<{c_ty}>.stride, as: {c_ty}.self)",
        swift_flat_index(&dims)
    );
    // Only enum and struct elements validate (`try`); scalars copy as they are.
    let (try_, mut body) = match elem {
        HybridType::Enum(e) => ("try ", format!("try {e}.decode({load})")),
        HybridType::Struct(s) => ("try ", format!("try {s}.fromAbi({load})")),
        _ => ("", load),
    };
    for (k, len) in dims.iter().enumerate().rev() {
        body = format!("{try_}(0..<{len}).map {{ _nvI{k} in {body} }}");
    }
    format!("{try_}withUnsafeBytes(of: {src}) {{ _nvBuf in {body} }}")
}

pub(super) fn emit_swift_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    if m.binding == HybridBinding::Direct {
        emit_swift_direct_module(out, api, m, spec);
        return;
    }
    let pascal = to_pascal_case(&m.name);
    writeln!(out, "public protocol Hybrid{pascal}Spec: AnyObject {{");
    for method in &m.methods {
        writeln!(out, "    {}", swift_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    emit_swift_client(out, &pascal, m.interface_id(), m.schema_hash(spec), &m.methods, None, spec);
}

pub(super) fn emit_swift_view(out: &mut CodeWriter, v: &HybridViewSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&v.name);

    writeln!(out, "public struct {pascal}Props: Equatable {{");
    for p in &v.props {
        let pname = swift_ident(&p.name);
        writeln!(out, "    public var {pname}: {}", swift_type(&p.ty));
    }
    writeln!(out);
    write!(out, "    public init(");
    for (idx, p) in v.props.iter().enumerate() {
        if idx > 0 {
            write!(out, ", ");
        }
        let pname = swift_ident(&p.name);
        let def = swift_default_value(&p.ty, p.default_value.as_ref(), spec);
        write!(out, "{pname}: {} = {def}", swift_type(&p.ty));
    }
    writeln!(out, ") {{");
    for p in &v.props {
        let pname = swift_ident(&p.name);
        writeln!(out, "        self.{pname} = {pname}");
    }
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    // Event structs
    for ev in &v.events {
        let ev_pascal = to_pascal_case(&ev.name);
        writeln!(out, "public struct {pascal}{ev_pascal}Event: Equatable {{");
        for param in &ev.params {
            let pname = swift_ident(&param.name);
            writeln!(out, "    public var {pname}: {}", swift_type(&param.ty));
        }
        writeln!(out);
        write!(out, "    public init(");
        for (idx, param) in ev.params.iter().enumerate() {
            if idx > 0 {
                write!(out, ", ");
            }
            let pname = swift_ident(&param.name);
            write!(out, "{pname}: {}", swift_type(&param.ty));
        }
        writeln!(out, ") {{");
        for param in &ev.params {
            let pname = swift_ident(&param.name);
            writeln!(out, "        self.{pname} = {pname}");
        }
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out);
    }

    writeln!(out, "public protocol Hybrid{pascal}Spec: AnyObject {{");
    writeln!(out, "    func setProps(_ props: {pascal}Props) throws");
    for method in &v.methods {
        writeln!(out, "    {}", swift_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    emit_swift_client(out, &pascal, v.interface_id(), v.schema_hash(spec), &v.methods, Some(v), spec);
}

pub(super) fn emit_swift_client(
    out: &mut CodeWriter,
    pascal: &str,
    interface_id: crate::schema::hybrid::InterfaceId,
    schema_hash: u64,
    methods: &[HybridMethodSpec],
    view: Option<&HybridViewSpec>,
    spec: &HybridFileSpec,
) {
    let vtable = format!("NvHybrid{pascal}VTable");
    writeln!(out, "public final class {pascal}HybridClient: Hybrid{pascal}Spec {{");
    writeln!(out, "    public static let interfaceId: UInt32 = 0x{interface_id:08X}");
    writeln!(out, "    public static let schemaHash: UInt64 = 0x{schema_hash:016X}");
    writeln!(out);
    writeln!(out, "    private let vtable: UnsafePointer<{vtable}>");
    writeln!(out, "    private let handle: NvAppHandle");
    writeln!(out);
    writeln!(
        out,
        "    public static func resolve(getInterface: HybridInterfaceResolver?) throws -> {pascal}HybridClient {{"
    );
    writeln!(out, "        guard let getInterface else {{ throw HybridError.nullInterfaceResolver }}");
    writeln!(
        out,
        "        guard let raw = getInterface(interfaceId) else {{ throw HybridError.interfaceNotFound(interfaceId) }}"
    );
    writeln!(
        out,
        "        return try {pascal}HybridClient(vtable: raw.assumingMemoryBound(to: {vtable}.self))"
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    public init(vtable: UnsafePointer<{vtable}>) throws {{");
    writeln!(
        out,
        "        try HybridError.checkAbiVersion(expected: {}HybridFile.abiVersion, actual: vtable.pointee.abi_version)",
        spec.stem_pascal()
    );
    writeln!(
        out,
        "        try HybridError.checkSchema(expected: Key64(Self.schemaHash), actual: Key64(vtable.pointee.schema_hash))"
    );
    writeln!(
        out,
        "        guard let create = vtable.pointee.create else {{ throw HybridError.nullFunction(\"create\") }}"
    );
    writeln!(out, "        guard let handle = create() else {{ throw HybridError.nullHandle }}");
    writeln!(out, "        self.vtable = vtable");
    writeln!(out, "        self.handle = handle");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    deinit {{");
    writeln!(out, "        self.vtable.pointee.destroy?(self.handle)");
    writeln!(out, "    }}");
    writeln!(out);

    if let Some(v) = view {
        emit_swift_set_props(out, pascal, v);
    }
    for method in methods {
        emit_swift_client_method(out, method, spec);
    }

    // Owned buffers the peer returns: copied out, then released through its own allocator.
    writeln!(out, "    private func takeBytes(_ raw: NvHybridOwnedBytes) -> [UInt8] {{");
    writeln!(out, "        defer {{ self.vtable.pointee.free_bytes?(raw) }}");
    writeln!(out, "        guard let ptr = raw.ptr, raw.len > 0 else {{ return [] }}");
    writeln!(out, "        return Array(UnsafeBufferPointer(start: ptr, count: Int(raw.len)))");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    private func takeString(_ raw: NvHybridOwnedBytes) -> String {{");
    writeln!(out, "        String(decoding: self.takeBytes(raw), as: UTF8.self)");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

/// `setProps`: every prop becomes one `NvMapEntry` whose `NvValue` lives in an `NvValueTree`
/// kept alive across `set_props_direct` (keys are borrowed `StaticString`s).
fn emit_swift_set_props(out: &mut CodeWriter, pascal: &str, v: &HybridViewSpec) {
    writeln!(out, "    public func setProps(_ props: {pascal}Props) throws {{");
    writeln!(
        out,
        "        guard let _nvFn = self.vtable.pointee.set_props_direct else {{ throw HybridError.nullFunction(\"set_props_direct\") }}"
    );
    writeln!(out, "        let _nvTree = NvValueTree()");
    for (idx, p) in v.props.iter().enumerate() {
        let pname = swift_ident(&p.name);
        emit_swift_nv_value(
            out,
            "        ",
            "_nvTree",
            &format!("_nvProp{idx}"),
            &format!("props.{pname}"),
            &p.ty,
        );
    }
    writeln!(out, "        let _nvEntries: [NvMapEntry] = [");
    for (idx, p) in v.props.iter().enumerate() {
        let key_lit = escape_c_like_string(&p.name);
        writeln!(out, "            _nvTree.entry(\"{key_lit}\", _nvProp{idx}),");
    }
    writeln!(out, "        ]");
    writeln!(out, "        let _nvStatus = withExtendedLifetime(_nvTree) {{");
    writeln!(
        out,
        "            _nvEntries.withUnsafeBufferPointer {{ _nvFn(self.handle, $0.baseAddress, UInt32($0.count)) }}"
    );
    writeln!(out, "        }}");
    writeln!(out, "        try HybridStatus.check(_nvStatus)");
    writeln!(out, "    }}");
    writeln!(out);
}
