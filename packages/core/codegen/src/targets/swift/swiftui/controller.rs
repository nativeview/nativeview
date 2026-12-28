//! SwiftUI command controller, event struct, and default-expression helpers for `export_swiftui`.

use crate::naming::{
    escape_c_like_string, sanitize_single_line_comment, swift_ident, to_camel_case,
};
use crate::schema::hybrid::{
    DefaultLiteral, HybridEventSpec, HybridFileSpec, HybridPropSpec, HybridType, HybridViewSpec,
};
use crate::targets::export_common::event_stem_pascal;
use crate::targets::swift::hybrid::codec_emitter::{emit_swift_bin_write, swift_type};
use crate::writer::CodeWriter;

use super::emit_swift_bin_members;

pub(super) fn emit_swift_controller(out: &mut CodeWriter, view: &HybridViewSpec) {
    let name = &view.name;
    let emit_params = |m: &crate::schema::hybrid::HybridMethodSpec| -> String {
        m.params
            .iter()
            .map(|p| {
                let pname = swift_ident(&to_camel_case(&p.name));
                let pty = swift_type(&p.ty);
                if matches!(p.ty, HybridType::Optional(_)) {
                    format!("{pname}: {pty} = nil")
                } else {
                    format!("{pname}: {pty}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let emit_map_body =
        |out: &mut CodeWriter, indent: &str, m: &crate::schema::hybrid::HybridMethodSpec| {
            // A `nil` argument is left out, so the component sees its own default.
            let mut count = m
                .params
                .iter()
                .filter(|p| !matches!(p.ty, HybridType::Optional(_)))
                .count()
                .to_string();
            for p in m
                .params
                .iter()
                .filter(|p| matches!(p.ty, HybridType::Optional(_)))
            {
                count.push_str(&format!(
                    " + ({} == nil ? 0 : 1)",
                    swift_ident(&to_camel_case(&p.name))
                ));
            }
            writeln!(out, "{indent}let _nvMap = _nvW.beginMap({count})");
            for p in &m.params {
                let pname = swift_ident(&to_camel_case(&p.name));
                let key = escape_c_like_string(&p.name);
                if let HybridType::Optional(inner) = &p.ty {
                    writeln!(out, "{indent}if let _nvArg = {pname} {{");
                    writeln!(out, "{indent}    try _nvW.writeMapKey(\"{key}\")");
                    emit_swift_bin_write(out, &format!("{indent}    "), "_nvW", "_nvArg", inner, 0);
                    writeln!(out, "{indent}}}");
                } else {
                    writeln!(out, "{indent}try _nvW.writeMapKey(\"{key}\")");
                    emit_swift_bin_write(out, indent, "_nvW", &pname, &p.ty, 0);
                }
            }
            writeln!(out, "{indent}try _nvW.end(_nvMap)");
        };

    writeln!(out, "#if os(watchOS)");
    writeln!(
        out,
        "/// Imperative command controller for `{}` wrapping `NvSurfaceController`.",
        sanitize_single_line_comment(name)
    );
    writeln!(
        out,
        "public final class {name}Controller: ObservableObject {{"
    );
    writeln!(out, "    public let inner: NvSurfaceController");
    writeln!(out);
    writeln!(out, "    public init(inner: NvSurfaceController) {{");
    writeln!(out, "        self.inner = inner");
    writeln!(out, "    }}");
    for m in &view.methods {
        let mname = swift_ident(&to_camel_case(&m.name));
        let method = escape_c_like_string(&m.name);
        writeln!(out);
        writeln!(out, "    public func {mname}({}) {{", emit_params(m));
        if m.params.is_empty() {
            writeln!(
                out,
                "        self.inner.dispatchCommand(name: \"{method}\")"
            );
        } else {
            writeln!(
                out,
                "        let _nvArgs = try? DynamicValue(encoding: {{ _nvW in"
            );
            emit_map_body(out, "            ", m);
            writeln!(out, "        }})");
            writeln!(
                out,
                "        if let _nvArgs {{ self.inner.dispatchCommand(name: \"{method}\", value: _nvArgs) }}"
            );
        }
        writeln!(out, "    }}");
    }
    writeln!(out, "}}");
    writeln!(out, "#else");
    writeln!(
        out,
        "/// Imperative command controller for `{}` dispatching commands to `NvAppleSurfaceView`.",
        sanitize_single_line_comment(name)
    );
    writeln!(out, "@MainActor");
    writeln!(
        out,
        "public final class {name}Controller: ObservableObject, NvAppleSurfaceBinding {{"
    );
    writeln!(out, "    public weak var surfaceView: NvAppleSurfaceView?");
    writeln!(out);
    writeln!(
        out,
        "    public init(surfaceView: NvAppleSurfaceView? = nil) {{"
    );
    writeln!(out, "        self.surfaceView = surfaceView");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    public func attach(_ view: NvAppleSurfaceView) {{");
    writeln!(out, "        self.surfaceView = view");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    public func detach(_ view: NvAppleSurfaceView) {{");
    writeln!(out, "        if self.surfaceView === view {{");
    writeln!(out, "            self.surfaceView = nil");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    for m in &view.methods {
        let mname = swift_ident(&to_camel_case(&m.name));
        let method = escape_c_like_string(&m.name);
        writeln!(out);
        writeln!(out, "    public func {mname}({}) {{", emit_params(m));
        if m.params.is_empty() {
            writeln!(
                out,
                "        self.surfaceView?.dispatchNvCustomEvent(\"{method}\", payloadBytes: nil)"
            );
        } else {
            writeln!(out, "        let _nvArgs: Data? = {{");
            writeln!(out, "            var _nvW = BinWriter()");
            writeln!(out, "            do {{");
            emit_map_body(out, "                ", m);
            writeln!(out, "                return Data(_nvW.bytes)");
            writeln!(out, "            }} catch {{");
            writeln!(out, "                return nil");
            writeln!(out, "            }}");
            writeln!(out, "        }}()");
            writeln!(
                out,
                "        if let _nvArgs {{ self.surfaceView?.dispatchNvCustomEvent(\"{method}\", payloadBytes: _nvArgs) }}"
            );
        }
        writeln!(out, "    }}");
    }
    writeln!(out, "}}");
    writeln!(out, "#endif");
    writeln!(out);
}

pub(super) fn swift_event_struct_name(comp_name: &str, ev: &HybridEventSpec) -> String {
    format!("{comp_name}{}Event", event_stem_pascal(&ev.name))
}

pub(super) fn emit_swift_event_struct(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    comp_name: &str,
    ev: &HybridEventSpec,
) {
    if ev.params.is_empty() {
        return;
    }
    let st = swift_event_struct_name(comp_name, ev);
    let fields: Vec<_> = ev.params.iter().map(|p| (p.name.as_str(), &p.ty)).collect();
    writeln!(out, "public struct {st}: Sendable, Equatable {{");
    emit_swift_bin_members(out, file, &st, &fields);
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn swift_zero_default(file: &HybridFileSpec, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "false".to_owned(),
        HybridType::U8
        | HybridType::U16
        | HybridType::U32
        | HybridType::U64
        | HybridType::Usize
        | HybridType::I32
        | HybridType::I64 => "0".to_owned(),
        HybridType::ModStatus => ".ok".to_owned(),
        HybridType::F32 | HybridType::F64 => "0.0".to_owned(),
        HybridType::String => "\"\"".to_owned(),
        HybridType::Optional(_) => "nil".to_owned(),
        HybridType::Bytes | HybridType::Vec(_) => "[]".to_owned(),
        HybridType::FixedArray { elem, len } => {
            format!(
                "Array(repeating: {}, count: {len})",
                swift_zero_default(file, elem)
            )
        }
        HybridType::Enum(e) => {
            let first = file
                .find_enum(e)
                .and_then(|en| en.variants.first())
                .map(|v| swift_ident(&to_camel_case(&v.name)))
                .unwrap_or_else(|| "init(rawValue: 0)!".to_owned());
            format!(".{first}")
        }
        HybridType::Struct(s) => format!("{s}()"),
        HybridType::Value => "DynamicValue()".to_owned(),
        _ => "0".to_owned(),
    }
}

pub(super) fn swift_event_closure_type(comp_name: &str, ev: &HybridEventSpec) -> String {
    if ev.params.is_empty() {
        "() -> Void".to_owned()
    } else {
        format!("({}) -> Void", swift_event_struct_name(comp_name, ev))
    }
}

pub(super) fn swift_default_expr(prop: &HybridPropSpec) -> Option<String> {
    let def = prop.default_value.as_ref()?;
    let inner = match &prop.ty {
        HybridType::Optional(i) => i.as_ref(),
        o => o,
    };
    Some(match def.literal(inner) {
        DefaultLiteral::Scalar(s) => s,
        DefaultLiteral::String(s) => format!("\"{}\"", escape_c_like_string(s)),
        DefaultLiteral::EnumVariant { variant, .. } => {
            format!(".{}", swift_ident(&to_camel_case(variant)))
        }
        DefaultLiteral::None => "nil".to_owned(),
    })
}
