//! Swift type names, defaults, and `NvBinValue` / `NvValue` encoders over the static
//! `NativeViewHost` (`BinReader`, `BinWriter`, `DynamicValue`) and `NativeViewHostAbi` (`NvValueTree`) runtime.

use crate::writer::CodeWriter;

use super::*;

pub(in crate::targets::swift) fn swift_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Void => "Void".to_string(),
        HybridType::Bool => "Bool".to_string(),
        HybridType::U8 => "UInt8".to_string(),
        HybridType::U16 => "UInt16".to_string(),
        HybridType::Usize => "Int".to_string(),
        HybridType::I32 => "Int32".to_string(),
        HybridType::U32 => "UInt32".to_string(),
        HybridType::I64 => "Int64".to_string(),
        HybridType::U64 => "UInt64".to_string(),
        HybridType::F32 => "Float".to_string(),
        HybridType::F64 => "Double".to_string(),
        HybridType::String => "String".to_string(),
        HybridType::Bytes => "[UInt8]".to_string(),
        HybridType::Optional(inner) => format!("{}?", swift_type(inner)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("[{}]", swift_type(inner))
        }
        HybridType::Result { ok, .. } => swift_type(ok),
        HybridType::Box(inner) => swift_type(inner),
        HybridType::Struct(name)
        | HybridType::Enum(name)
        | HybridType::TaggedEnum(name)
        | HybridType::Handle(name) => name.clone(),
        HybridType::Value => "DynamicValue".to_string(),
        HybridType::ModStatus => "ModStatus".to_string(),
        HybridType::ConstPtr(inner) => {
            if matches!(inner.as_ref(), HybridType::Void) {
                "UnsafeRawPointer?".to_string()
            } else {
                format!("UnsafePointer<{}>?", swift_type(inner))
            }
        }
        HybridType::MutPtr(inner) => {
            if matches!(inner.as_ref(), HybridType::Void) {
                "UnsafeMutableRawPointer?".to_string()
            } else {
                format!("UnsafeMutablePointer<{}>?", swift_type(inner))
            }
        }
    }
}

/// Structured Swift method signature passed to [`emit_swift_borrowing_method_open`], making the
/// `[mutating ]func <name>(<params>)[ async][ throws][ -> <ret>]` structure hold by construction
/// without runtime string splitting or fallback mismatches.
pub(super) struct SwiftMethodHeader<'a> {
    pub(super) is_mutating: bool,
    pub(super) name: &'a str,
    pub(super) params: &'a [crate::schema::hybrid::HybridParamSpec],
    pub(super) unlabeled: bool,
    pub(super) is_async: bool,
    pub(super) throws: bool,
    pub(super) return_type: Option<&'a str>,
}

impl SwiftMethodHeader<'_> {
    /// Renders the full `public [mutating ]func ...` signature (for method emission and
    /// `GeneratedApi` registration).
    pub(super) fn public_sig(&self) -> String {
        self.render("public ", self.name, false)
    }

    fn render(&self, access: &str, name: &str, borrowed_bytes: bool) -> String {
        let mutating_kw = if self.is_mutating { "mutating " } else { "" };
        let async_kw = if self.is_async { " async" } else { "" };
        let throws_kw = if self.throws { " throws" } else { "" };
        let ret_part = match self.return_type {
            Some(ret) if !ret.is_empty() && ret != "Void" => format!(" -> {ret}"),
            _ => String::new(),
        };
        let params_sig = format_swift_params(self.params, self.unlabeled, borrowed_bytes);
        format!("{access}{mutating_kw}func {name}({params_sig}){async_kw}{throws_kw}{ret_part}")
    }
}

fn format_swift_params(
    params: &[crate::schema::hybrid::HybridParamSpec],
    unlabeled: bool,
    borrowed_bytes: bool,
) -> String {
    params
        .iter()
        .map(|p| {
            let pn = swift_ident(&p.name);
            let pty = match &p.ty {
                HybridType::Bytes if borrowed_bytes => "UnsafeBufferPointer<UInt8>".to_string(),
                HybridType::Bytes => "some WireBytes".to_string(),
                other => swift_type(other),
            };
            if unlabeled {
                format!("_ {pn}: {pty}")
            } else {
                format!("{pn}: {pty}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Opens a method whose bytes parameters are generic. Callers live in other modules, where an
/// opaque generic body would dispatch through witness tables, so the public method is an
/// `@inlinable` wrapper that borrows each argument and calls a body typed on
/// `UnsafeBufferPointer<UInt8>`; the caller emits the body and its closing brace.
pub(super) fn emit_swift_borrowing_method_open(
    out: &mut CodeWriter,
    header: &SwiftMethodHeader<'_>,
    borrow: bool,
) {
    let is_bytes = |p: &&crate::schema::hybrid::HybridParamSpec| matches!(p.ty, HybridType::Bytes);
    let public_sig = header.public_sig();
    if !borrow || !header.params.iter().any(|p| is_bytes(&p)) {
        writeln!(out, "    {public_sig} {{");
        return;
    }
    let body = format!("_nvBorrowed{}", to_pascal_case(header.name.trim_matches('`')));
    let try_kw = if header.throws { "try " } else { "" };
    writeln!(out, "    @inlinable");
    writeln!(out, "    {public_sig} {{");
    let mut indent = "        ".to_owned();
    for p in header.params.iter().filter(is_bytes) {
        let pn = swift_ident(&p.name);
        writeln!(out, "{indent}{try_kw}{pn}.withWireByteBuffer {{ {pn} in");
        indent.push_str("    ");
    }
    let args: Vec<String> = header
        .params
        .iter()
        .map(|p| {
            let pn = swift_ident(&p.name);
            if header.unlabeled { pn } else { format!("{}: {pn}", swift_label(&p.name)) }
        })
        .collect();
    writeln!(out, "{indent}{try_kw}self.{body}({})", args.join(", "));
    while indent.len() > 8 {
        indent.truncate(indent.len() - 4);
        writeln!(out, "{indent}}}");
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    @usableFromInline");
    writeln!(out, "    {} {{", header.render("", &body, true));
}

/// Swift parameter type for client / batch / spec entry points: widens `HybridType::Bytes`
/// to `some WireBytes` so callers pass UTF-8 `String` / `Substring` or byte buffers with zero copies.
/// An optional stays `[UInt8]?`: `nil` could not infer an optional generic argument.
pub(super) fn swift_param_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Bytes => "some WireBytes".to_string(),
        other => swift_type(other),
    }
}

pub(in crate::targets::swift) fn swift_default_value(
    ty: &HybridType,
    def: Option<&HybridDefaultValue>,
    spec: &HybridFileSpec,
) -> String {
    if let Some(d) = def {
        if let HybridType::Optional(inner) = ty {
            return match d {
                HybridDefaultValue::None => "nil".to_string(),
                other => swift_default_value(inner, Some(other), spec),
            };
        }
        return match d.literal(ty) {
            DefaultLiteral::Scalar(lit) => lit,
            DefaultLiteral::String(s) => format!("\"{}\"", escape_c_like_string(s)),
            DefaultLiteral::EnumVariant { enum_name, variant } => {
                format!("{enum_name}.{}", swift_ident(variant))
            }
            DefaultLiteral::None => "nil".to_string(),
        };
    }

    match ty {
        HybridType::Bool => "false".to_string(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64 => "0".to_string(),
        HybridType::F32 | HybridType::F64 => "0.0".to_string(),
        HybridType::String => "\"\"".to_string(),
        HybridType::Bytes | HybridType::Vec(_) => "[]".to_string(),
        HybridType::FixedArray { elem, len } => {
            format!("Array(repeating: {}, count: {len})", swift_default_value(elem, None, spec))
        }
        HybridType::Optional(_) | HybridType::ConstPtr(_) | HybridType::MutPtr(_) => {
            "nil".to_string()
        }
        HybridType::Handle(name) => format!("{name}(rawValue: 0)"),
        HybridType::Box(inner) => swift_default_value(inner, None, spec),
        HybridType::TaggedEnum(_) => "()".to_string(),
        HybridType::Struct(name) => format!("{name}()"),
        // `validate()` guarantees the enum exists and has at least one variant.
        HybridType::Enum(name) => spec
            .find_enum(name)
            .and_then(|e| e.variants.first())
            .map_or_else(
                || format!("{name}()"),
                |v| format!("{name}.{}", swift_ident(&v.name)),
            ),
        HybridType::Value => "DynamicValue()".to_string(),
        HybridType::ModStatus => "ModStatus.ok".to_string(),
        HybridType::Void | HybridType::Result { .. } => "()".to_string(),
    }
}

/// Writes `expr` as one `NvBinValue` into the `BinWriter` named `w`. `depth` suffixes the locals,
/// so nested sequences and options never shadow each other or user field names.
pub(in crate::targets::swift) fn emit_swift_bin_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({expr})"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32 => writeln!(out, "{indent}{w}.writeI64(Int64({expr}))"),
        HybridType::I64 => writeln!(out, "{indent}{w}.writeI64({expr})"),
        HybridType::U64 => writeln!(out, "{indent}{w}.writeI64(Int64(bitPattern: {expr}))"),
        HybridType::F32 | HybridType::F64 => writeln!(out, "{indent}{w}.writeF64(Double({expr}))"),
        HybridType::Enum(_) | HybridType::ModStatus => {
            writeln!(out, "{indent}{w}.writeI64(Int64({expr}.rawValue))")
        }
        HybridType::String => writeln!(out, "{indent}try {w}.writeStr({expr})"),
        HybridType::Bytes => writeln!(out, "{indent}try {w}.writeBytes({expr})"),
        HybridType::Struct(_) => writeln!(out, "{indent}try {expr}.encodeBin(into: &{w})"),
        HybridType::Value => writeln!(out, "{indent}{w}.raw({expr}.bytes)"),
        HybridType::Optional(inner) => {
            let some = format!("_nvSome{depth}");
            writeln!(out, "{indent}if let {some} = {expr} {{");
            emit_swift_bin_write(out, &format!("{indent}    "), w, &some, inner, depth + 1);
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}    {w}.writeNull()");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            // Its own scope, so sibling sequences (two `Vec` fields or params) reuse the names.
            let mark = format!("_nvArray{depth}");
            let elem = format!("_nvElem{depth}");
            // `[T]` cannot carry a spec `[T; N]`'s length: the writer rejects any other count.
            let exactly = match ty {
                HybridType::FixedArray { len, .. } => format!(", exactly: {len}"),
                _ => String::new(),
            };
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let {mark} = try {w}.beginArray(count: {expr}.count{exactly})");
            writeln!(out, "{indent}    for {elem} in {expr} {{");
            emit_swift_bin_write(out, &format!("{indent}        "), w, &elem, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    try {w}.end({mark})");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Box(_) => writeln!(out, "{indent}{w}.writeNull()"),
    }
}

/// Reads one `NvBinValue` from the `BinReader` named `r` into the assignable `dst`.
fn emit_swift_bin_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    depth: usize,
) {
    let int = |swift: &str| format!("{indent}{dst} = {swift}(truncatingIfNeeded: try {r}.readI64())");
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{dst} = try {r}.readBool()"),
        HybridType::U8 => writeln!(out, "{}", int("UInt8")),
        HybridType::U16 => writeln!(out, "{}", int("UInt16")),
        HybridType::Usize => writeln!(out, "{}", int("Int")),
        HybridType::I32 => writeln!(out, "{}", int("Int32")),
        HybridType::U32 => writeln!(out, "{}", int("UInt32")),
        HybridType::I64 => writeln!(out, "{indent}{dst} = try {r}.readI64()"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = UInt64(bitPattern: try {r}.readI64())"),
        HybridType::F32 => writeln!(out, "{indent}{dst} = Float(try {r}.readF64())"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = try {r}.readF64()"),
        HybridType::ModStatus => writeln!(
            out,
            "{indent}{dst} = ModStatus(rawValue: Int32(truncatingIfNeeded: try {r}.readI64())) ?? .internalError"
        ),
        HybridType::Enum(e) => writeln!(
            out,
            "{indent}{dst} = try {e}.decodeBinRaw(try {r}.readI64())"
        ),
        HybridType::String => writeln!(out, "{indent}{dst} = try {r}.readStr()"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = Array(try {r}.readBytes())"),
        HybridType::Struct(s) => writeln!(out, "{indent}{dst} = try {s}.decodeBin(from: &{r})"),
        HybridType::Value => writeln!(
            out,
            "{indent}{dst} = try DynamicValue(bytes: Array(try {r}.readRawValue()))"
        ),
        HybridType::Optional(inner) => {
            let some = format!("_nvSome{depth}");
            writeln!(out, "{indent}if try {r}.readNull() {{");
            writeln!(out, "{indent}    {dst} = nil");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}    let {some}: {}", swift_type(inner));
            emit_swift_bin_read(out, &format!("{indent}    "), r, &some, inner, depth + 1);
            writeln!(out, "{indent}    {dst} = {some}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let (count, list, elem) = (
                format!("_nvCount{depth}"),
                format!("_nvList{depth}"),
                format!("_nvElem{depth}"),
            );
            let elem_ty = swift_type(inner);
            writeln!(out, "{indent}do {{");
            if let HybridType::FixedArray { len, .. } = ty {
                // Any count other than `len` throws (`.truncated` / `.tooLarge`).
                writeln!(out, "{indent}    try {r}.beginArray(exactly: {len})");
                writeln!(out, "{indent}    let {count} = {len}");
            } else {
                writeln!(out, "{indent}    let {count} = try {r}.beginArray()");
            }
            writeln!(out, "{indent}    var {list}: [{elem_ty}] = []");
            // `beginArray` bounds the count by the payload; the cap also bounds the up-front reserve.
            writeln!(out, "{indent}    {list}.reserveCapacity(Swift.min({count}, 1024))");
            writeln!(out, "{indent}    for _ in 0..<{count} {{");
            writeln!(out, "{indent}        let {elem}: {elem_ty}");
            emit_swift_bin_read(out, &format!("{indent}        "), r, &elem, inner, depth + 1);
            writeln!(out, "{indent}        {list}.append({elem})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = {list}");
            writeln!(out, "{indent}}}");
        }
        // Never encoded (written as `null`): consume the value so the stream stays in sync, and
        // give `dst` its empty value so a fresh `let` is definitely initialized.
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Box(_) => {
            writeln!(out, "{indent}try {r}.skipValue()");
            match ty {
                HybridType::ConstPtr(_) | HybridType::MutPtr(_) => {
                    writeln!(out, "{indent}{dst} = nil");
                }
                HybridType::Handle(name) => {
                    writeln!(out, "{indent}{dst} = {name}(rawValue: 0)");
                }
                HybridType::Void => writeln!(out, "{indent}{dst} = ()"),
                // `validate()` only admits `Result` as a top-level return type.
                _ => {}
            }
        }
    }
}

/// Writes the `NvBinValue` map codec of the Swift type `name`: `encodeBin(into:)` and
/// `decodeBin(from:)`. `fields` are `(map key, Swift property, type)`; every property is a `var` with
/// a default, which a missing key keeps. Properties reach the codec only through `self.` / `_nvOut.`.
pub(in crate::targets::swift) fn emit_swift_bin_codec(
    out: &mut CodeWriter,
    name: &str,
    fields: &[(&str, String, &HybridType)],
) {
    writeln!(out, "    public func encodeBin(into w: inout BinWriter) throws(BinError) {{");
    writeln!(out, "        let _nvMap = w.beginMap({})", fields.len());
    for (key, property, ty) in fields {
        writeln!(out, "        try w.writeMapKey(\"{}\")", escape_c_like_string(key));
        emit_swift_bin_write(out, "        ", "w", &format!("self.{property}"), ty, 0);
    }
    writeln!(out, "        try w.end(_nvMap)");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    public static func decodeBin(from r: inout BinReader) throws -> {name} {{");
    // Open the map first: malformed input throws before any default (e.g. `[T; N]`) is built.
    writeln!(out, "        let _nvCount = try r.beginMap()");
    writeln!(out, "        var _nvOut = {name}()");
    writeln!(out, "        for _ in 0..<_nvCount {{");
    writeln!(out, "            switch try r.readMapKey() {{");
    for (key, property, ty) in fields {
        writeln!(out, "            case \"{}\":", escape_c_like_string(key));
        emit_swift_bin_read(out, "                ", "r", &format!("_nvOut.{property}"), ty, 0);
    }
    writeln!(out, "            default:");
    writeln!(out, "                try r.skipValue()");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "        return _nvOut");
    writeln!(out, "    }}");
}
