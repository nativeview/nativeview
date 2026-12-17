//! Mechanical `[INV:workspace-hack-clean]` invariant for `packages/tools/workspace-hack`:
//! 1. `nativeview-workspace-hack` exists in the Cargo workspace with `publish = false`.
//! 2. `.config/hakari.toml` configures `hakari-package = "nativeview-workspace-hack"`,
//!    `resolver = "2"`, `unify-target-host = "unify-if-both"`, and lists every banned or
//!    platform-restricted crate in `[final-excludes].third-party`.
//! 3. `nativeview-workspace-hack` has zero direct or transitive non-dev dependency, on any native
//!    target (rule 4 keeps it off wasm32), on any
//!    excluded/banned crate (`skia-safe`, `skia-bindings`, `wgpu`, `web-sys`, `js-sys`,
//!    `wasm-bindgen`, `wasm-bindgen-test`, `wasip2`, `hyper`, `hyper-util`, `h2`, `fnv`,
//!    `serde_json`, `memmap2`).
//! 4. Every other workspace crate wires `nativeview-workspace-hack` strictly as a path-only
//!    (`version_req == "*"`) `[dev-dependencies]` edge disabled on `wasm32-unknown-unknown`
//!    and `wasm32-wasip2` (never as a normal/build dependency, never enabled on wasm32, never
//!    versioned).

use std::collections::BTreeSet;

use guppy::platform::EnabledTernary;

use crate::dag::{self, TARGET_TRIPLES_NATIVE};
use crate::{RepoIndex, Violation};

pub const WORKSPACE_HACK_PKG: &str = "nativeview-workspace-hack";
pub const HAKARI_CONFIG_PATH: &str = ".config/hakari.toml";

/// Crates that must stay in `.config/hakari.toml` `[final-excludes].third-party` and must
/// never appear in `nativeview-workspace-hack`'s direct or transitive dependency closure.
pub const EXCLUDED_THIRD_PARTY_CRATES: &[&str] = &[
    "skia-safe",
    "skia-bindings",
    "wgpu",
    "web-sys",
    "js-sys",
    "wasm-bindgen",
    "wasm-bindgen-test",
    "wasip2",
    "hyper",
    "hyper-util",
    "h2",
    "fnv",
    "serde_json",
    "memmap2",
];

/// Enforces `[INV:workspace-hack-clean]` across the workspace graph and `.config/hakari.toml`.
pub fn check_workspace_hack_clean(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let graph = &idx.graph;

    let Some(hack_pkg) = graph
        .workspace()
        .iter()
        .find(|pkg| pkg.name() == WORKSPACE_HACK_PKG)
    else {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            WORKSPACE_HACK_PKG,
            "Workspace must include `packages/tools/workspace-hack` (`nativeview-workspace-hack`)",
        ));
        return violations;
    };

    let hack_manifest = dag::rel_manifest(&hack_pkg);
    if !hack_pkg.publish().is_never() {
        violations.push(Violation::new(
            &hack_manifest,
            1,
            "publish",
            "`nativeview-workspace-hack` must set `publish = false`",
        ));
    }

    // 1. Validate `.config/hakari.toml` configuration and required exclusions.
    match idx.read_text(HAKARI_CONFIG_PATH) {
        None => violations.push(Violation::new(
            HAKARI_CONFIG_PATH,
            1,
            HAKARI_CONFIG_PATH,
            "Missing `.config/hakari.toml` configuration for `nativeview-workspace-hack`",
        )),
        Some(raw) => check_hakari_config(&raw, &mut violations),
    }

    // 2. Ensure `nativeview-workspace-hack` has zero direct or transitive banned/excluded deps.
    let excluded: BTreeSet<&str> = EXCLUDED_THIRD_PARTY_CRATES.iter().copied().collect();
    let mut seen_banned: BTreeSet<String> = BTreeSet::new();
    for link in hack_pkg.direct_links() {
        let name = link.to().name();
        if excluded.contains(name) {
            let snippet = format!("{WORKSPACE_HACK_PKG} -> {name}");
            if seen_banned.insert(snippet.clone()) {
                violations.push(Violation::new(
                    &hack_manifest,
                    1,
                    snippet,
                    format!("`{WORKSPACE_HACK_PKG}` must not depend directly on excluded crate `{name}`"),
                ));
            }
        }
    }
    // Native triples only: rule 4 keeps the hack off every wasm32 build, so a wasm32-only edge of
    // one of its dependencies (`uuid -> js-sys`, `oxc-browserslist -> js-sys`) is never compiled.
    for (dep_id, chain) in dag::transitive_chains(graph, hack_pkg.id(), false, TARGET_TRIPLES_NATIVE) {
        if let Ok(dep) = graph.metadata(dep_id)
            && excluded.contains(dep.name())
        {
            let snippet = chain.join(" -> ");
            if seen_banned.insert(snippet.clone()) {
                violations.push(Violation::new(
                    &hack_manifest,
                    1,
                    snippet,
                    format!(
                        "`{WORKSPACE_HACK_PKG}` must have zero transitive dependency on excluded crate `{}`",
                        dep.name()
                    ),
                ));
            }
        }
    }

    // 3. Ensure every other workspace crate wires `nativeview-workspace-hack` strictly as a
    //    path-only, non-wasm32 dev-dependency.
    let wasm32_unknown = dag::platform_spec("wasm32-unknown-unknown");
    let wasm32_wasip2 = dag::platform_spec("wasm32-wasip2");
    let mut checked_members = 0usize;

    for pkg in graph.workspace().iter() {
        if pkg.id() == hack_pkg.id() {
            continue;
        }
        checked_members += 1;
        let manifest = dag::rel_manifest(&pkg);
        let hack_links: Vec<_> = pkg
            .direct_links()
            .filter(|link| link.to().id() == hack_pkg.id())
            .collect();

        if hack_links.is_empty() {
            violations.push(Violation::new(
                &manifest,
                1,
                pkg.name(),
                format!(
                    "Workspace crate `{}` must wire `{WORKSPACE_HACK_PKG} = {{ workspace = true }}` under `[target.'cfg(not(target_arch = \"wasm32\"))'.dev-dependencies]`",
                    pkg.name()
                ),
            ));
            continue;
        }

        for link in hack_links {
            if link.normal().is_present() || link.build().is_present() {
                violations.push(Violation::new(
                    &manifest,
                    1,
                    format!("{} -> {WORKSPACE_HACK_PKG}", pkg.name()),
                    format!(
                        "`{}` must depend on `{WORKSPACE_HACK_PKG}` ONLY in `[target.'cfg(not(target_arch = \"wasm32\"))'.dev-dependencies]`, never in `[dependencies]` or `[build-dependencies]`",
                        pkg.name()
                    ),
                ));
            }
            if link.dev().status().enabled_on(&wasm32_unknown) != EnabledTernary::Disabled
                || link.dev().status().enabled_on(&wasm32_wasip2) != EnabledTernary::Disabled
            {
                violations.push(Violation::new(
                    &manifest,
                    1,
                    format!("[dev-dependencies] {WORKSPACE_HACK_PKG}"),
                    format!(
                        "`{}` enables `{WORKSPACE_HACK_PKG}` on `wasm32`; gate it under `[target.'cfg(not(target_arch = \"wasm32\"))'.dev-dependencies]`",
                        pkg.name()
                    ),
                ));
            }
            let req = link.version_req().to_string();
            if req != "*" {
                violations.push(Violation::new(
                    &manifest,
                    1,
                    format!("{WORKSPACE_HACK_PKG} = \"{req}\""),
                    format!(
                        "`{}` must keep `{WORKSPACE_HACK_PKG}` path-only (no `version`) so `cargo package` strips it",
                        pkg.name()
                    ),
                ));
            }
        }
    }

    assert!(
        checked_members > 0,
        "expected workspace members for [INV:workspace-hack-clean]"
    );
    violations
}

/// Validates `.config/hakari.toml` settings and required `[final-excludes].third-party` entries.
pub fn check_hakari_config(raw: &str, violations: &mut Vec<Violation>) {
    let parsed: toml::Table = match raw.parse() {
        Ok(tbl) => tbl,
        Err(err) => {
            violations.push(Violation::new(
                HAKARI_CONFIG_PATH,
                1,
                HAKARI_CONFIG_PATH,
                format!("Failed to parse `.config/hakari.toml`: {err}"),
            ));
            return;
        }
    };

    if parsed.get("hakari-package").and_then(toml::Value::as_str) != Some(WORKSPACE_HACK_PKG) {
        violations.push(Violation::new(
            HAKARI_CONFIG_PATH,
            1,
            "hakari-package",
            format!("`.config/hakari.toml` must set `hakari-package = \"{WORKSPACE_HACK_PKG}\"`"),
        ));
    }
    if parsed.get("resolver").and_then(toml::Value::as_str) != Some("2") {
        violations.push(Violation::new(
            HAKARI_CONFIG_PATH,
            1,
            "resolver",
            "`.config/hakari.toml` must set `resolver = \"2\"`",
        ));
    }
    if parsed
        .get("unify-target-host")
        .and_then(toml::Value::as_str)
        != Some("unify-if-both")
    {
        violations.push(Violation::new(
            HAKARI_CONFIG_PATH,
            1,
            "unify-target-host",
            "`.config/hakari.toml` must set `unify-target-host = \"unify-if-both\"` to avoid replicating target-only deps into `[build-dependencies]`",
        ));
    }

    let configured_excludes: BTreeSet<&str> = parsed
        .get("final-excludes")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get("third-party"))
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_table()?.get("name")?.as_str())
        .collect();

    for &required in EXCLUDED_THIRD_PARTY_CRATES {
        if !configured_excludes.contains(required) {
            violations.push(Violation::new(
                HAKARI_CONFIG_PATH,
                1,
                format!("[final-excludes] {required}"),
                format!(
                    "`.config/hakari.toml` `[final-excludes].third-party` must exclude `{required}`"
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hakari_config_accepts_valid_and_rejects_missing_exclusions() {
        let mut valid = String::from(
            r#"
hakari-package = "nativeview-workspace-hack"
resolver = "2"
unify-target-host = "unify-if-both"

[final-excludes]
third-party = [
"#,
        );
        for name in EXCLUDED_THIRD_PARTY_CRATES {
            valid.push_str(&format!("    {{ name = \"{name}\" }},\n"));
        }
        valid.push_str("]\n");

        let mut v_ok = Vec::new();
        check_hakari_config(&valid, &mut v_ok);
        assert!(v_ok.is_empty(), "expected valid hakari.toml, got {v_ok:?}");

        let missing = r#"
hakari-package = "nativeview-workspace-hack"
resolver = "2"
unify-target-host = "auto"

[final-excludes]
third-party = [{ name = "skia-safe" }]
"#;
        let mut v_bad = Vec::new();
        check_hakari_config(missing, &mut v_bad);
        assert!(
            v_bad.iter().any(|v| v.snippet == "unify-target-host"),
            "expected unify-target-host violation: {v_bad:?}"
        );
        assert!(
            v_bad.iter().any(|v| v.snippet.contains("serde_json")),
            "expected missing serde_json exclusion violation: {v_bad:?}"
        );
    }
}
