//! Positive and negative unit tests for `rpc_dag::check_framework_rpc_server_purity`
//! and `rpc_dag::check_zero_fnv_crate_dep` using synthetic `guppy` `PackageGraph` fixtures.

use guppy::graph::PackageGraph;
use nativeview_arch_invariants::rpc_dag::{check_framework_rpc_server_purity, check_zero_fnv_crate_dep};

fn lib_target(name: &str, dir: &str) -> String {
    format!(
        r#"[{{"kind":["lib"],"crate_types":["lib"],"name":"{name}","src_path":"{dir}/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true}}]"#
    )
}

fn ext_pkg(name: &str, ver: &str) -> String {
    let id = format!("registry+https://github.com/rust-lang/crates.io-index#{name}@{ver}");
    let ident = name.replace('-', "_");
    let targets = lib_target(&ident, &format!("/cargo/{name}"));
    format!(
        r#"{{"id":"{id}","name":"{name}","version":"{ver}","manifest_path":"/cargo/{name}/Cargo.toml","targets":{targets},"features":{{}},"dependencies":[]}}"#
    )
}

fn ext_node(name: &str, ver: &str) -> String {
    format!(
        r#"{{"id":"registry+https://github.com/rust-lang/crates.io-index#{name}@{ver}","dependencies":[],"deps":[]}}"#
    )
}


mod fnv_edge;
mod framework_and_cfg;
mod sync_sans_io;
mod wasip2_and_optional;
