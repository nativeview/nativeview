//! JS DOM interpreter parity: dumps CommandBuffer fixtures with the `WebBackend` mirror's expected
//! output (`render_html()` per frame, generic HTML attributes per node), EventRing byte fixtures,
//! corrupt/fuzzed buffers with the Rust decoder's verdict and Rust-side facts pinning
//! `nve_dom_abi.generated.js`, then runs `node --test hosts/web-shell/js/test/` against them.
//!
//! `NVE_DOM_PARITY_NO_NODE=1` only writes the fixtures (path printed) without running node. Without
//! `node` on PATH the JS half is skipped with a warning (like `scripts/check-all.sh` node suites)
//! unless `NVE_REQUIRE_NODE=1`.

mod enum_facts;
mod facts;
mod json;
mod native;
mod native_policy;
mod raw_scenarios;
mod scenarios;
mod wire;

use std::path::{Path, PathBuf};
use std::process::Command;

use json::J;
use nve_abi::prop_keys;
use nve_abi::{
    CommandBufferBuilder, ComponentKind, Dimension, LayoutProps, NodeId, RawPropValue, ROOT_NODE_ID,
};
use nve_backend_web::canvas::is_draw_list_prop;
use nve_backend_web::{is_raw_style_prop, map_a11y_or_input_attr, WebBackend};
use nve_engine::RenderBackend;

/// Builds one `NVE1` frame on surface 1.
pub fn frame(build: impl FnOnce(&mut CommandBufferBuilder)) -> Vec<u8> {
    let mut b = CommandBufferBuilder::new(1, 1);
    build(&mut b);
    b.into_bytes()
}

/// `WebBackend::mount_into` is wasm-only: reproduce its root layout (100% x 100%) natively.
pub fn mounted_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    let root = LayoutProps {
        width: Dimension::Percent(100.0),
        height: Dimension::Percent(100.0),
        ..LayoutProps::default()
    };
    let mount = frame(|b| b.set_layout(ROOT_NODE_ID, &root));
    backend.submit_frame(&mount).expect("mount frame");
    backend
}

/// HTML attribute name validity as enforced by `Element.setAttribute` (and the fake DOM).
fn valid_attr_name(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(|c| {
            c.is_ascii_whitespace() || matches!(c, '/' | '>' | '=' | '"' | '\'' | '<' | '\0')
        })
}

/// Attributes the interpreter owns: a raw prop never overwrites them (the wasm backend still does,
/// see the parity report).
fn reserved_attr(name: &str) -> bool {
    name.eq_ignore_ascii_case("style") || name.eq_ignore_ascii_case("data-nve-id")
}

/// Expected generic attributes of a node: raw props without a mapped/derived meaning are mirrored
/// as HTML attributes (`sync_dom_raw_prop`). Names are ASCII-lowercased like `setAttribute`.
fn generic_attrs(kind: ComponentKind, props: &[(&String, &RawPropValue)]) -> J {
    let mut attrs: Vec<(String, String)> = Vec::new();
    for &(key, value) in props {
        let derived = is_draw_list_prop(key)
            || nve_backend_web::native_view::is_native_view_prop(key)
            || is_raw_style_prop(key)
            || map_a11y_or_input_attr(kind, key, value).is_some()
            || (kind == ComponentKind::Image && matches!(key.as_str(), prop_keys::SRC | "alt"))
            || (kind == ComponentKind::TextInput
                && key == "value"
                && matches!(value, RawPropValue::String(_)));
        if derived || !valid_attr_name(key) || reserved_attr(key) {
            continue;
        }
        let text = match value {
            RawPropValue::Bool(true) => String::new(),
            RawPropValue::String(s) => s.clone(),
            RawPropValue::I64(n) => n.to_string(),
            RawPropValue::F64(n) => nve_abi::num::f64_to_string(*n),
            RawPropValue::Null | RawPropValue::Bool(false) | RawPropValue::Bytes(_) => continue,
        };
        attrs.push((key.to_ascii_lowercase(), text));
    }
    attrs.sort();
    J::Arr(
        attrs
            .into_iter()
            .map(|(k, v)| J::Arr(vec![J::Str(k), J::Str(v)]))
            .collect(),
    )
}

/// Sorted live node ids of the mirror.
pub fn node_ids(backend: &WebBackend) -> J {
    let mut ids: Vec<NodeId> = backend.iter_nodes().map(|(id, _)| id).collect();
    ids.sort_unstable();
    J::Arr(ids.into_iter().map(J::n).collect())
}

fn attrs_snapshot(backend: &WebBackend) -> J {
    let mut ids: Vec<NodeId> = backend.iter_nodes().map(|(id, _)| id).collect();
    ids.sort_unstable();
    J::Obj(
        ids.into_iter()
            .filter_map(|id| {
                let el = backend.node(id)?;
                let mut props: Vec<_> = el.raw_props.iter().collect();
                props.sort_by(|a, b| a.0.cmp(b.0));
                Some((id.to_string(), generic_attrs(el.kind, &props)))
            })
            .collect(),
    )
}

/// Applies every frame and records the mirror's `render_html()` + generic attributes after each.
fn run_scenario(name: &str, frames: Vec<Vec<u8>>) -> J {
    let mut backend = mounted_backend();
    let mut html = Vec::new();
    let mut attrs = Vec::new();
    for (i, bytes) in frames.iter().enumerate() {
        backend
            .submit_frame(bytes)
            .unwrap_or_else(|e| panic!("scenario {name} frame {i}: {e:?}"));
        html.push(J::s(backend.render_html()));
        attrs.push(attrs_snapshot(&backend));
    }
    J::obj([
        ("name", J::s(name)),
        ("frames", J::Arr(frames.iter().map(|f| J::hex(f)).collect())),
        ("html", J::Arr(html)),
        ("attrs", J::Arr(attrs)),
    ])
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn js_dom_interpreter_matches_web_dom_mirror() {
    let scenarios = scenarios::all();
    assert!(
        scenarios.len() >= 25,
        "fixture set shrank: {}",
        scenarios.len()
    );
    let doc = J::obj([
        (
            "scenarios",
            J::Arr(
                scenarios
                    .into_iter()
                    .map(|(n, f)| run_scenario(n, f))
                    .collect(),
            ),
        ),
        ("wire", wire::fixtures()),
        ("native", native::fixtures()),
        ("facts", facts::all()),
    ]);
    let mut out = String::with_capacity(1 << 22);
    doc.write(&mut out);

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nve-dom-parity");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fixtures.json");
    std::fs::write(&path, &out).unwrap();
    println!("wrote {} ({} bytes)", path.display(), out.len());

    if std::env::var_os("NVE_DOM_PARITY_NO_NODE").is_some() {
        return;
    }
    let tests = repo_root().join("hosts/web-shell/js/test/*.test.mjs");
    match Command::new("node")
        .arg("--test")
        .arg(&tests)
        .env("NVE_DOM_FIXTURES", &path)
        .status()
    {
        Ok(status) => assert!(status.success(), "node --test {} failed", tests.display()),
        Err(e) if std::env::var_os("NVE_REQUIRE_NODE").is_none() => {
            eprintln!("WARNING: JS DOM parity suite SKIPPED, `node` not runnable ({e})");
        }
        Err(e) => panic!("`node` is required (NVE_REQUIRE_NODE=1): {e}"),
    }
}
