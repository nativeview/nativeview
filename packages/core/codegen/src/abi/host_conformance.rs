//! Host conformance cases ([INV:host-conformance-single-source]): the evaluated cases of
//! `nativeview-host-conformance`, the probe interface and the runner loop, rendered for the C++
//! (GTK, Qt, Windows, macOS) and Java (Android JVM) host suites. The caller (`nativeview-xtask`)
//! evaluates the spec and passes plain data, so this crate stays layout-free.

use askama::Template;
use nativeview_abi::NodeId;

use super::top_layer_vectors::F;
use super::{CXX, JAVA, TS, render_with_cap};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// Every evaluated case plus the shared runner constants.
#[derive(Debug, Clone, Default)]
pub struct HostConformanceVectors {
    /// Evaluated conformance test cases.
    pub cases: Vec<ConformanceCase>,
    /// `(host id, case name, reason)`.
    pub skips: Vec<(&'static str, &'static str, &'static str)>,
    /// Host ids, in `Host::ALL` order.
    pub hosts: Vec<&'static str>,
    /// Allowed layout rectangle tolerance in logical pixels.
    pub frame_tolerance: f32,
    /// Allowed per-channel RGBA pixel difference tolerance.
    pub pixel_tolerance: u8,
    /// `NvInteractionEvent` values the runners compare.
    pub watched_events: Vec<u32>,
}

/// One evaluated host conformance scenario with binary frames and assertions.
#[derive(Debug, Clone)]
pub struct ConformanceCase {
    /// Unique case identifier.
    pub name: &'static str,
    /// Viewport width in logical pixels.
    pub width: f32,
    /// Viewport height in logical pixels.
    pub height: f32,
    /// Serialized `NV02` scene frame payloads.
    pub frames: Vec<Vec<u8>>,
    /// Packed `NvJniFrame` blobs (`header` + `slabs`) produced by `SurfaceRuntime` for JVM View runners.
    pub packed_jni_frames: Vec<Vec<u8>>,
    /// Ordered checks executed against the host.
    pub checks: Vec<ConformanceCheck>,
}

/// One flattened check: `kind` names the variant; unused fields are zero / empty.
#[derive(Debug, Clone, Default)]
pub struct ConformanceCheck {
    /// `frame`, `expect_frame`, `expect_absent`, `expect_hit`, `click`, `key`, `expect_events`,
    /// `expect_a11y`, `expect_pixel`.
    pub kind: &'static str,
    /// Target `NodeId` (`NodeId::NULL` when not applicable).
    pub node: NodeId,
    /// Pointer or scroll X coordinate in logical pixels.
    pub x: f32,
    /// Pointer or scroll Y coordinate in logical pixels.
    pub y: f32,
    /// `[x, y, width, height]` (`expect_frame`).
    pub rect: [f32; 4],
    /// Frame index (`frame`), `AriaRole` (`expect_a11y`) or `0xRRGGBBAA` (`expect_pixel`).
    pub value: u32,
    /// Key (`key`) or accessible name (`expect_a11y`).
    pub text: &'static str,
    /// `(node, NvInteractionEvent)` (`expect_events`).
    pub events: Vec<(u32, u32)>,
}

const KINDS: &[&str] = &[
    "frame",
    "expect_frame",
    "expect_absent",
    "expect_hit",
    "click",
    "key",
    "expect_events",
    "expect_a11y",
    "expect_a11y_checked",
    "expect_a11y_value",
    "expect_pixel",
    "focus",
    "expect_focus",
    "expect_close_events",
    "scroll",
    "expect_scroll_offset",
];

/// One check as the templates see it.
pub struct CheckView<'a> {
    /// Borrowed underlying conformance check.
    pub c: &'a ConformanceCheck,
    /// `ExpectFrame` (C++ enumerator) / `EXPECT_FRAME` (Java constant).
    pub camel: String,
    /// `SCREAMING_SNAKE_CASE` check kind identifier.
    pub screaming: String,
    /// Formatted X coordinate literal.
    pub x: F,
    /// Formatted Y coordinate literal.
    pub y: F,
    /// Formatted `[x, y, width, height]` rectangle literals.
    pub rect: [F; 4],
}

impl CheckView<'_> {
    /// `u32` as hex: a valid Java `int` literal even with the top bit set.
    fn hex(v: u32) -> String {
        format!("0x{v:08X}")
    }
    /// Formats `c.node` as an 8-digit uppercase hex literal.
    pub fn node_hex(&self) -> String {
        Self::hex(self.c.node.raw())
    }
    /// Formats `c.value` as an 8-digit uppercase hex literal.
    pub fn value_hex(&self) -> String {
        Self::hex(self.c.value)
    }
    /// `node, event, ...` as Java `int` literals.
    pub fn events_hex(&self) -> String {
        self.c.events.iter().map(|&(n, e)| format!("{}, {e}, ", Self::hex(n))).collect()
    }
}

/// One conformance case as the Askama templates see it.
pub struct CaseView<'a> {
    /// Borrowed underlying conformance case.
    pub c: &'a ConformanceCase,
    /// Formatted viewport width literal.
    pub width: F,
    /// Formatted viewport height literal.
    pub height: F,
    /// Pre-formatted template views of each check.
    pub checks: Vec<CheckView<'a>>,
}

macro_rules! conformance_templates {
    ($($name:ident: $path:literal;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            ident: &'a str,
            v: &'a HostConformanceVectors,
            cases: &'a [CaseView<'a>],
            kinds: &'a [(String, String)],
            frame_tolerance: F,
        }
    )*};
}

conformance_templates! {
    CxxConformance: "c/host_conformance.hpp";
    JavaConformance: "java/HostConformance.java";
    JsConformance: "js/host_conformance.mjs";
}

fn camel(snake: &str) -> String {
    snake.split('_').map(|w| w[..1].to_ascii_uppercase() + &w[1..]).collect()
}

fn validate(v: &HostConformanceVectors) -> Result<(), CodegenError> {
    let plain = |s: &str| s.bytes().all(|b| (b' '..=b'~').contains(&b) && !matches!(b, b'"' | b'\'' | b'\\' | b'$'));
    let bad = |what: String| Err(CodegenError::validation(format!("host conformance: {what}")));
    for c in &v.cases {
        if !plain(c.name) {
            return bad(format!("case name `{}` needs escaping", c.name));
        }
        for k in &c.checks {
            if !KINDS.contains(&k.kind) || !plain(k.text) {
                return bad(format!("case `{}`: malformed `{}` check", c.name, k.kind));
            }
            if k.kind == "frame" && k.value as usize >= c.frames.len() {
                return bad(format!("case `{}` delivers missing frame {}", c.name, k.value));
            }
        }
    }
    for (host, case, reason) in &v.skips {
        if !v.hosts.contains(host) || !v.cases.iter().any(|c| c.name == *case) || !plain(reason) {
            return bad(format!("skip `{case}` on `{host}` names an unknown host or case, or needs escaping"));
        }
    }
    Ok(())
}

fn render_conformance_suite(
    v: &HostConformanceVectors,
    cxx_ns: &str,
    cxx_path: String,
    java_class: &str,
    java_path: String,
    js_export: &str,
    js_path: String,
) -> Result<Vec<GeneratedFile>, CodegenError> {
    validate(v)?;
    let cases: Vec<CaseView<'_>> = v
        .cases
        .iter()
        .map(|c| CaseView {
            c,
            width: F(c.width),
            height: F(c.height),
            checks: c
                .checks
                .iter()
                .map(|k| CheckView {
                    c: k,
                    camel: camel(k.kind),
                    screaming: k.kind.to_ascii_uppercase(),
                    x: F(k.x),
                    y: F(k.y),
                    rect: k.rect.map(F),
                })
                .collect(),
        })
        .collect();
    let kinds: Vec<(String, String)> = KINDS.iter().map(|k| (camel(k), k.to_ascii_uppercase())).collect();
    let (cases, kinds, frame_tolerance) = (cases.as_slice(), kinds.as_slice(), F(v.frame_tolerance));
    const CAP: usize = 2 * 1024 * 1024;
    Ok(vec![
        render_with_cap(&CxxConformance { ident: cxx_ns, v, cases, kinds, frame_tolerance }, cxx_path, CAP)?,
        render_with_cap(&JavaConformance { ident: java_class, v, cases, kinds, frame_tolerance }, java_path, CAP)?,
        render_with_cap(&JsConformance { ident: js_export, v, cases, kinds, frame_tolerance }, js_path, CAP)?,
    ])
}

/// The C++, Java, and JS core host conformance runner files.
pub fn generate_host_conformance_files(v: &HostConformanceVectors) -> Result<Vec<GeneratedFile>, CodegenError> {
    render_conformance_suite(
        v,
        "conformance",
        format!("{CXX}/tests/support/include/nv/host/testing/host_conformance.generated.hpp"),
        "HostConformance",
        format!("{JAVA}/testFixtures/java/io/github/nativeview/host/generated/HostConformance.java"),
        "HostConformance",
        format!("{TS}/test/host_conformance.generated.mjs"),
    )
}

/// The C++, Java, and JS opt-in pack-level module conformance runner files.
pub fn generate_pack_conformance_files(v: &HostConformanceVectors) -> Result<Vec<GeneratedFile>, CodegenError> {
    render_conformance_suite(
        v,
        "pack_conformance",
        format!("{CXX}/tests/support/include/nv/host/testing/pack_conformance.generated.hpp"),
        "PackConformance",
        format!("{JAVA}/testFixtures/java/io/github/nativeview/host/generated/PackConformance.java"),
        "PackConformance",
        format!("{TS}/test/pack_conformance.generated.mjs"),
    )
}
