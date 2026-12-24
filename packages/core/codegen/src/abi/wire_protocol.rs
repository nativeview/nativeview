//! Generic Askama emitter for framed tagged-enum binary wire protocols
//! (`nativeview_codec::WireProtocolDesc`) and golden Rust-encoded cross-language wire vectors.
//!
//! Consumes single-source descriptors declared via `nativeview_codec::define_wire_protocol!`
//! (starting with [`nativeview_abi::HOT_PATCH_PROTOCOL_DESC`]) to generate C++20 headers
//! (`nv_hot_patch.generated.hpp`) built on `nv::host::WireWriter` / `WireReader` plus golden
//! Rust wire bytes (`hot_patch_vectors.generated.hpp`) so Rust and C++ codecs are verified
//! byte-for-byte identical across every variant.

use std::collections::BTreeSet;

use askama::Template;
use nativeview_abi::{HOT_PATCH_PROTOCOL_DESC, HotPatchMsg};
use nativeview_codec::{WireFieldDesc, WireFieldType, WireProtocolDesc, WireVariantDesc};

use super::{CXX, render, spell};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// One field in a wire protocol variant, as the C++20 template sees it.
#[derive(Debug)]
pub struct WireFieldView {
    /// Snake-case field name (`generation`, `dylib_path`, `payload`).
    pub name: &'static str,
    /// Wire encoding type.
    pub ty: WireFieldType,
    /// C++20 owned struct field type.
    pub cxx_type: &'static str,
    /// C++20 default member initializer.
    pub cxx_default: &'static str,
    /// C++20 positional-encoder parameter type.
    pub cxx_param_type: &'static str,
    /// Single-line doc comment (trimmed), if non-empty.
    pub doc: String,
}

impl WireFieldView {
    fn new(f: &WireFieldDesc) -> Self {
        const PAIRS_U32_STR: &str = "std::vector<std::pair<uint32_t, std::string>>";
        const PAIRS_STR_STR: &str = "std::vector<std::pair<std::string, std::string>>";
        // Only scalar, `Str` and `Bytes` fields ever become positional parameters.
        let (cxx_type, cxx_default, cxx_param_type) = match f.ty {
            WireFieldType::Bool => ("bool", "false", "bool"),
            WireFieldType::U8 => ("uint8_t", "0u", "uint8_t"),
            WireFieldType::U16 => ("uint16_t", "0u", "uint16_t"),
            WireFieldType::U32 => ("uint32_t", "0u", "uint32_t"),
            WireFieldType::U64 => ("uint64_t", "0u", "uint64_t"),
            WireFieldType::Str => ("std::string", "{}", "std::string_view"),
            WireFieldType::Bytes => ("std::vector<uint8_t>", "{}", "std::span<const uint8_t>"),
            WireFieldType::OptStr => ("std::optional<std::string>", "std::nullopt", ""),
            WireFieldType::VecU16 => ("std::vector<uint16_t>", "{}", ""),
            WireFieldType::VecU32 => ("std::vector<uint32_t>", "{}", ""),
            WireFieldType::VecPairU32Str => (PAIRS_U32_STR, "{}", ""),
            WireFieldType::VecPairStrStr => (PAIRS_STR_STR, "{}", ""),
        };
        Self {
            name: f.name,
            ty: f.ty,
            cxx_type,
            cxx_default,
            cxx_param_type,
            doc: first_doc_line(f.doc),
        }
    }

    /// `true` for fixed-size fields written by the `WireWriter::put_<kind>` method.
    pub fn is_scalar(&self) -> bool {
        matches!(
            self.ty,
            WireFieldType::Bool
                | WireFieldType::U8
                | WireFieldType::U16
                | WireFieldType::U32
                | WireFieldType::U64
        )
    }

    /// `true` for element-counted vectors bounded by `max_items`.
    pub fn is_counted(&self) -> bool {
        matches!(
            self.ty,
            WireFieldType::VecU16
                | WireFieldType::VecU32
                | WireFieldType::VecPairU32Str
                | WireFieldType::VecPairStrStr
        )
    }

    /// Wire type kind string for clean template dispatch.
    pub fn kind(&self) -> &'static str {
        match self.ty {
            WireFieldType::Bool => "bool",
            WireFieldType::U8 => "u8",
            WireFieldType::U16 => "u16",
            WireFieldType::U32 => "u32",
            WireFieldType::U64 => "u64",
            WireFieldType::Str => "str",
            WireFieldType::Bytes => "bytes",
            WireFieldType::OptStr => "opt_str",
            WireFieldType::VecU16 => "vec_u16",
            WireFieldType::VecU32 => "vec_u32",
            WireFieldType::VecPairU32Str => "vec_pair_u32_str",
            WireFieldType::VecPairStrStr => "vec_pair_str_str",
        }
    }
}

/// How a variant's convenience `encode_<snake>(...)` helper is exposed in C++20.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariantHelperKind {
    /// Positional parameters, sanitizing UTF-8 strings (`std::vector<uint8_t>` return).
    PositionalSanitized,
    /// Positional parameters with `Bytes` bounds check (`std::optional<std::vector<uint8_t>>` return).
    PositionalFallible,
    /// Struct reference parameter `const <Variant>Msg&` (`std::optional<std::vector<uint8_t>>` return).
    StructFallible,
}

/// One variant in a wire protocol, as the C++20 template sees it.
#[derive(Debug)]
pub struct WireVariantView {
    /// Pascal-case variant name (`TemplatePatch`, `DebugRequest`).
    pub name: &'static str,
    /// Snake-case variant name (`template_patch`, `debug_request`).
    pub snake: String,
    /// Zero-based index inside `std::variant<...>`.
    pub index: usize,
    /// Wire discriminant byte (`u8`).
    pub tag: u8,
    /// Single-line doc comment (trimmed), if non-empty.
    pub doc: String,
    /// Ordered variant fields.
    pub fields: Vec<WireFieldView>,
    /// Convenience encoder signature shape.
    pub helper_kind: VariantHelperKind,
}

impl WireVariantView {
    fn new(index: usize, v: &WireVariantDesc) -> Self {
        let fields: Vec<WireFieldView> = v.fields.iter().map(WireFieldView::new).collect();
        let has_complex = fields.iter().any(|f| f.is_counted() || f.ty == WireFieldType::OptStr);
        let has_bytes = fields.iter().any(|f| f.ty == WireFieldType::Bytes);
        let helper_kind = if has_complex {
            VariantHelperKind::StructFallible
        } else if has_bytes {
            VariantHelperKind::PositionalFallible
        } else {
            VariantHelperKind::PositionalSanitized
        };
        Self {
            name: v.name,
            snake: spell::snake(v.name),
            index,
            tag: v.tag,
            doc: first_doc_line(v.doc),
            fields,
            helper_kind,
        }
    }

    /// `true` when this variant emits a sanitized positional `std::vector<uint8_t>` helper.
    pub fn is_positional_sanitized(&self) -> bool {
        self.helper_kind == VariantHelperKind::PositionalSanitized
    }

    /// `true` when this variant emits a fallible positional `std::optional<std::vector<uint8_t>>` helper.
    pub fn is_positional_fallible(&self) -> bool {
        self.helper_kind == VariantHelperKind::PositionalFallible
    }
}

/// Validated model for one [`WireProtocolDesc`].
#[derive(Debug)]
pub struct WireProtocolModel {
    /// Pascal-case protocol stem (`HotPatch`).
    pub stem: &'static str,
    /// Snake-case protocol stem (`hot_patch`).
    pub snake: String,
    /// 16-byte magic formatted as C++ `uint8_t` initializer elements.
    pub magic_elements: String,
    /// Wire version byte.
    pub version: u8,
    /// Max vector element count.
    pub max_items: u32,
    /// Max string/bytes byte length.
    pub max_bytes: u32,
    /// Ordered variant views.
    pub variants: Vec<WireVariantView>,
}

impl WireProtocolModel {
    /// Validates `desc` (non-empty variants, unique tags, valid names) and builds the render model.
    pub fn new(desc: &'static WireProtocolDesc) -> Result<Self, CodegenError> {
        if desc.name.is_empty() {
            return Err(CodegenError::validation("wire protocol name must not be empty"));
        }
        if desc.variants.is_empty() {
            return Err(CodegenError::validation(format!(
                "wire protocol `{}` must declare at least one variant",
                desc.name
            )));
        }
        let mut seen_tags = BTreeSet::new();
        let mut seen_names = BTreeSet::new();
        for v in desc.variants {
            if !seen_tags.insert(v.tag) {
                return Err(CodegenError::validation(format!(
                    "wire protocol `{}` has duplicate variant tag {}",
                    desc.name, v.tag
                )));
            }
            if !seen_names.insert(v.name) {
                return Err(CodegenError::validation(format!(
                    "wire protocol `{}` has duplicate variant name `{}`",
                    desc.name, v.name
                )));
            }
        }
        let magic_elements = desc
            .magic
            .iter()
            .map(|&b| {
                if (0x20..=0x7E).contains(&b) && b != b'\'' && b != b'\\' {
                    format!("uint8_t{{'{}'}}", b as char)
                } else {
                    format!("0x{b:02X}u")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let variants = desc
            .variants
            .iter()
            .enumerate()
            .map(|(idx, v)| WireVariantView::new(idx, v))
            .collect();
        Ok(Self {
            stem: desc.name,
            snake: spell::snake(desc.name),
            magic_elements,
            version: desc.version,
            max_items: desc.max_items,
            max_bytes: desc.max_bytes,
            variants,
        })
    }

    /// Comma-separated C++ `<Variant>Msg` list for `std::variant<...>`.
    pub fn variant_msg_list(&self) -> String {
        self.variants
            .iter()
            .map(|v| format!("{}Msg", v.name))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn first_doc_line(doc: &str) -> String {
    doc.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_owned()
}

#[derive(Template)]
#[template(path = "c/nv/generated/wire_protocol.hpp", escape = "none")]
struct CxxWireProtocol<'a> {
    m: &'a WireProtocolModel,
}

/// Renders a C++20 single-source wire codec header for `desc` at `relative_path`.
pub fn generate_cxx_wire_protocol_file(
    desc: &'static WireProtocolDesc,
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let m = WireProtocolModel::new(desc)?;
    render(&CxxWireProtocol { m: &m }, relative_path)
}

/// Renders `packages/core/host-cxx/include/nv/generated/nv_hot_patch.generated.hpp` from
/// [`nativeview_abi::HOT_PATCH_PROTOCOL_DESC`].
pub fn generate_hot_patch_cxx_header() -> Result<GeneratedFile, CodegenError> {
    generate_cxx_wire_protocol_file(
        &HOT_PATCH_PROTOCOL_DESC,
        format!("{CXX}/include/nv/generated/nv_hot_patch.generated.hpp"),
    )
}

/// One golden Rust-encoded `HotPatchMsg` frame for C++ byte-for-byte parity testing.
#[derive(Debug)]
pub struct HotPatchVector {
    /// Human-readable vector name (`template_patch_full`, `debug_request_payload`).
    pub name: &'static str,
    /// Expected variant tag (`1..=7`).
    pub tag: u8,
    /// Exact Rust-encoded wire bytes.
    pub bytes: Vec<u8>,
}

impl HotPatchVector {
    /// Byte length of the encoded frame.
    #[inline]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// `true` if the encoded frame is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Formats the encoded bytes as comma-separated C++ `uint8_t` hex literals.
    pub fn bytes_hex(&self) -> String {
        self.bytes
            .iter()
            .map(|b| format!("0x{b:02X}u"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Template)]
#[template(path = "c/hot_patch_vectors.hpp", escape = "none")]
struct CxxHotPatchVectors<'a> {
    vectors: &'a [HotPatchVector],
}

/// Builds deterministic golden wire vectors covering every `HotPatchMsg` variant (1–7) by
/// encoding real Rust `HotPatchMsg` values with `HotPatchMsg::to_bytes()`.
pub fn hot_patch_vectors() -> Result<Vec<HotPatchVector>, CodegenError> {
    let cases: [(&'static str, HotPatchMsg); 11] = [
        (
            "template_patch_full",
            HotPatchMsg::TemplatePatch {
                generation: 42,
                template_key: 0x5EED_0000_0000_0002_u64,
                node_path: vec![0, 2, 1],
                target_test_id: Some("studio-panel".into()),
                row_patch_words: vec![1, 0x1122_3344, 0x5566_7788, 1, 0, u32::MAX, 0x3F80_0000],
                text_updates: vec![(0, "AETHER".into()), (3, "東京テスト".into())],
                text_replacements: vec![("Old".into(), "New".into())],
            },
        ),
        (
            "template_patch_empty",
            HotPatchMsg::TemplatePatch {
                generation: 1,
                template_key: 0,
                node_path: vec![],
                target_test_id: None,
                row_patch_words: vec![],
                text_updates: vec![],
                text_replacements: vec![],
            },
        ),
        (
            "dylib_reload",
            HotPatchMsg::DylibReload {
                generation: 99,
                dylib_path: "target/debug/libapp.dylib".into(),
                build_ms: 287,
            },
        ),
        (
            "dev_status",
            HotPatchMsg::DevStatus {
                message: "watching 4 crates".into(),
                latency_ms: 8,
            },
        ),
        (
            "reload_ack_ok",
            HotPatchMsg::ReloadAck {
                generation: 99,
                ok: true,
                applied: true,
                applied_ms: 14,
                detail: String::new(),
            },
        ),
        (
            "reload_ack_err",
            HotPatchMsg::ReloadAck {
                generation: 100,
                ok: false,
                applied: false,
                applied_ms: 3,
                detail: "dlopen failed".into(),
            },
        ),
        (
            "client_hello",
            HotPatchMsg::ClientHello {
                client_kind: "macos".into(),
                bundle_hash: "a1b2c3d4e5f60718".into(),
                reloaded_generation: 99,
            },
        ),
        (
            "debug_request_payload",
            HotPatchMsg::DebugRequest {
                req_id: 7,
                payload: vec![0x4E, 0x56, 0x01, 0x02, 0xFE, 0xFF],
            },
        ),
        (
            "debug_request_empty",
            HotPatchMsg::DebugRequest {
                req_id: 0,
                payload: vec![],
            },
        ),
        (
            "debug_response_payload",
            HotPatchMsg::DebugResponse {
                req_id: 7,
                payload: vec![9, 8, 7, 0, 255],
            },
        ),
        (
            "debug_response_empty",
            HotPatchMsg::DebugResponse {
                req_id: u64::MAX,
                payload: vec![],
            },
        ),
    ];

    let mut out = Vec::with_capacity(cases.len());
    for (name, msg) in cases {
        let tag = msg.variant_tag();
        let bytes = msg.to_bytes().map_err(|e| {
            CodegenError::validation(format!("encoding golden hot-patch vector `{name}`: {e}"))
        })?;
        out.push(HotPatchVector {
            name,
            tag,
            bytes,
        });
    }
    Ok(out)
}

/// Renders `packages/core/host-cxx/tests/hot_patch_vectors.generated.hpp` with Rust-encoded
/// golden wire frames for all 7 `HotPatchMsg` variants.
pub fn generate_hot_patch_vector_file() -> Result<GeneratedFile, CodegenError> {
    let vectors = hot_patch_vectors()?;
    render(
        &CxxHotPatchVectors { vectors: &vectors },
        format!("{CXX}/tests/hot_patch_vectors.generated.hpp"),
    )
}
