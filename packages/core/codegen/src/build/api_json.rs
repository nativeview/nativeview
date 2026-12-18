//! Zero-dependency JSON serializer for [`GeneratedApi`] entries written by `build.rs`.
//!
//! `nativeview-codegen` is a `[build-dependencies]` crate of every spec module under
//! `packages/modules/*`, which must stay strictly free of `serde_json` (`[INV:zero-serde-json]`).
//! This serializer emits the exact `GeneratedApiJsonDoc::Many(Vec<GeneratedApiJsonEntry>)` JSON
//! schema parsed by `packages/tools/cli/src/docs/api/generated.rs`.

use std::fmt::Write as _;

use crate::schema::api::{GeneratedApi, GeneratedApiItem, GeneratedApiKind};

/// Serializes one crate's multi-language [`GeneratedApi`] inventories as a deterministic JSON
/// array of `GeneratedApiJsonEntry` objects (`crate_name`, `source_file`, `language`, `namespace`,
/// `items`).
pub(crate) fn serialize_generated_api_entries(
    crate_name: &str,
    source_file: &str,
    apis: &[&GeneratedApi],
) -> String {
    let mut out = String::with_capacity(4096);
    out.push('[');
    for (idx, api) in apis.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('\n');
        write_api_entry(&mut out, crate_name, source_file, api);
    }
    if !apis.is_empty() {
        out.push('\n');
    }
    out.push_str("]\n");
    out
}

fn write_api_entry(out: &mut String, crate_name: &str, source_file: &str, api: &GeneratedApi) {
    out.push_str("  {\"crate_name\":");
    write_json_str(out, crate_name);
    out.push_str(",\"source_file\":");
    write_json_str(out, source_file);
    out.push_str(",\"language\":");
    write_json_str(out, &api.language);
    out.push_str(",\"namespace\":");
    write_json_str(out, &api.namespace);
    out.push_str(",\"items\":[");
    for (idx, item) in api.items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_api_item(out, item);
    }
    out.push_str("]}");
}

fn write_api_item(out: &mut String, item: &GeneratedApiItem) {
    out.push_str("{\"name\":");
    write_json_str(out, &item.name);
    if let Some(parent) = &item.parent {
        out.push_str(",\"parent\":");
        write_json_str(out, parent);
    }
    out.push_str(",\"kind\":");
    write_json_str(out, kind_slug(item.kind));
    out.push_str(",\"signature\":");
    write_json_str(out, &item.signature);
    if let Some(doc) = &item.doc {
        out.push_str(",\"doc\":");
        write_json_str(out, doc);
    }
    out.push('}');
}

const fn kind_slug(kind: GeneratedApiKind) -> &'static str {
    match kind {
        GeneratedApiKind::Client => "client",
        GeneratedApiKind::HostProtocol => "host_protocol",
        GeneratedApiKind::Method => "method",
        GeneratedApiKind::Event => "event",
        GeneratedApiKind::Struct => "struct",
        GeneratedApiKind::Field => "field",
        GeneratedApiKind::Enum => "enum",
        GeneratedApiKind::Variant => "variant",
        GeneratedApiKind::Constant => "constant",
        GeneratedApiKind::BatchBuilder => "batch_builder",
    }
}

fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
