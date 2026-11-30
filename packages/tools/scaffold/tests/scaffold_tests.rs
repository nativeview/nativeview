//! `nve-scaffold` request validation, file sets and shared-file edits against the real repository
//! (read-only; writes go to Cargo's per-target scratch directory).

use std::fs;
use std::path::{Path, PathBuf};

use nve_scaffold::{plan_module, CapName, Leaf, ModulePlan, ModuleRequest};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn plan(cap: &str, leaves: &[Leaf], direct: bool) -> Result<ModulePlan, String> {
    plan_module(&repo(), &ModuleRequest::new(cap, "Probe capability", leaves.to_vec(), direct)).map_err(|e| e.0)
}

fn rels(plan: &ModulePlan) -> Vec<&str> {
    plan.files.iter().filter(|f| !f.edits_existing).map(|f| f.rel.as_str()).collect()
}

#[test]
fn names_are_kebab_case_and_spelled_consistently() {
    let n = CapName::parse("ambient-light2").expect("valid");
    assert_eq!((n.snake.as_str(), n.pascal.as_str(), n.upper.as_str(), n.flat.as_str()), ("ambient_light2", "AmbientLight2", "AMBIENT_LIGHT2", "ambientlight2"));
    for bad in ["", "Ambient", "ambient_light", "-ambient", "ambient-", "ambient--light", "2d", "web", "skia", "core", "nve-thing", &"a".repeat(33)] {
        assert!(CapName::parse(bad).is_err(), "{bad:?} must be rejected");
    }
}

#[test]
fn requests_that_cannot_work_are_rejected_before_rendering() {
    let err = |cap: &str, leaves: &[Leaf], direct: bool| plan(cap, leaves, direct).expect_err("must be rejected");
    assert!(err("haptics", &[Leaf::Web], false).contains("already exists"));
    assert!(err("table-system", &[Leaf::Web], false).contains("backend-no-capability-names"), "backend skia/src/table_system.rs");
    assert!(err("probe-cap", &[Leaf::Apple], false).contains("--spec direct"));
    assert!(err("probe-cap", &[], false).contains("nothing to scaffold"));
    for summary in ["", "has \"quotes\"", "a | b", "two\nlines"] {
        let r = plan_module(&repo(), &ModuleRequest::new("probe-cap", summary, vec![Leaf::Web], false));
        assert!(r.is_err(), "summary {summary:?} must be rejected");
    }
    assert_eq!("kotlin".parse::<Leaf>().map_err(|e| e.0.contains("known: web, skia")), Err(true));
}

#[test]
fn file_sets_follow_the_leaves_and_spec() {
    let table = plan("probe-cap", &[Leaf::Skia, Leaf::Web, Leaf::Web], false).expect("plan");
    assert_eq!(table.request.leaves, [Leaf::Web, Leaf::Skia]);
    assert_eq!(table.crate_names(), ["nve-probe-cap", "nve-probe-cap-web", "nve-probe-cap-skia"]);
    let files = rels(&table);
    assert!(files.contains(&"packages/modules/probe-cap/web/src/lib.rs") && files.contains(&"packages/modules/probe-cap/skia/benches/probe_cap_skia_bench.rs"));
    assert!(!files.iter().any(|f| f.contains("/spec/") || f.ends_with("build.rs") || f.contains("/cxx/")));
    let lib = &table.files.iter().find(|f| f.rel == "packages/modules/probe-cap/src/lib.rs").expect("lib").content;
    assert!(lib.contains("pub struct ProbeCap") && !lib.contains("generated"));

    let direct = plan("probe-cap", &Leaf::ALL, true).expect("plan");
    let files = rels(&direct);
    for f in [
        "packages/modules/probe-cap/spec/probe_cap.nve.rs",
        "packages/modules/probe-cap/build.rs",
        "packages/modules/probe-cap/Package.swift",
        "packages/modules/probe-cap/cxx/include/module.modulemap",
        "packages/modules/probe-cap/android/src/main/kotlin/dev/nve/probecap/AndroidProbeCapHost.kt",
        "packages/modules/probe-cap/dart/lib/src/dart_probe_cap_host.dart",
    ] {
        assert!(files.contains(&f), "missing {f}");
    }
    assert_eq!(files.iter().filter(|f| f.ends_with("module.modulemap")).count(), 2, "one shared cxx module map + the apple extern map");
    let manifest = &direct.files.iter().find(|f| f.rel == "packages/modules/probe-cap/Cargo.toml").expect("manifest").content;
    assert!(manifest.contains("[package.metadata.nve]\nswift_target = \"NveProbeCapApple\""));

    let spec_only = plan("probe-cap", &[], true).expect("plan");
    assert_eq!(spec_only.crate_names(), ["nve-probe-cap"]);
    assert!(!rels(&spec_only).iter().any(|f| f.contains("/web/") || f.contains("/apple/")));
}

#[test]
fn interface_id_is_one_past_the_highest_spec() {
    let direct = plan("probe-cap", &[], true).expect("plan");
    let spec = &direct.files.iter().find(|f| f.rel.ends_with(".nve.rs")).expect("spec").content;
    let id = spec.split("interface_id = 0x").nth(2).and_then(|s| u16::from_str_radix(&s[..4], 16).ok()).expect("interface id");
    let mut highest = 0;
    for module in fs::read_dir(repo().join("packages/modules")).expect("modules").flatten() {
        for spec in fs::read_dir(module.path().join("spec")).into_iter().flatten().flatten() {
            let text = fs::read_to_string(spec.path()).expect("spec");
            for s in text.split("interface_id = 0x").skip(1) {
                highest = highest.max(u16::from_str_radix(&s[..4], 16).expect("hex id"));
            }
        }
    }
    assert_eq!(id, highest + 1);
}

#[test]
fn shared_file_edits_insert_sorted_and_writes_never_overwrite() {
    let p = plan("probe-cap", &[Leaf::Web], false).expect("plan");
    let manifest = &p.files.iter().find(|f| f.rel == "Cargo.toml").expect("manifest edit").content;
    let modules: Vec<&str> = manifest.lines().filter(|l| l.starts_with("    \"packages/modules/")).collect();
    assert!(modules.windows(2).all(|w| w[0] < w[1]) && modules.contains(&"    \"packages/modules/probe-cap/web\","));
    assert!(manifest.contains("nve-probe-cap-web = { version = \"0.1.0\", path = \"packages/modules/probe-cap/web\" }"));
    let audit = &p.files.iter().find(|f| f.rel == "docs/quality-audit.md").expect("audit edit").content;
    assert!(audit.contains("| `packages/modules/probe-cap` (+ `web/`) | 0 | **L0** | Probe capability. Scaffolded by"));

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("scaffold-unit-write");
    let _ = fs::remove_dir_all(&dir);
    p.write(&dir).expect("first write");
    let again = p.write(&dir).expect_err("second write must refuse to overwrite");
    assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);
}
