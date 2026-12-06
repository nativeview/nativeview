//! `nativeview-scaffold` request validation, file sets and shared-file edits against the real repository
//! (read-only; writes go to Cargo's per-target scratch directory).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_scaffold::{plan_module, workspace_version, CapName, Leaf, ModulePlan, ModuleRequest};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn plan(cap: &str, leaves: &[Leaf], direct: bool) -> Result<ModulePlan, String> {
    plan_module(&repo(), &ModuleRequest::new(cap, "Probe capability", leaves.to_vec(), direct)).map_err(|e| e.0)
}

fn live_version() -> String {
    workspace_version(&fs::read_to_string(repo().join("Cargo.toml")).expect("root Cargo.toml")).expect("workspace version")
}

#[test]
fn workspace_version_reads_only_the_workspace_package_table() {
    let manifest = "[package]\nversion = \"9.0.0\"\n\n[workspace.package]\nedition = \"2024\"\nversion = \"1.2.3-rc.4\"\n\n[workspace.dependencies]\nx = { version = \"7.0.0\" }\n";
    assert_eq!(workspace_version(manifest).as_deref(), Ok("1.2.3-rc.4"));
    for missing in [
        "",
        "[package]\nversion = \"9.0.0\"\n",
        "[workspace.package]\nedition = \"2024\"\n[workspace.dependencies]\nversion = \"1.0.0\"\n",
    ] {
        assert!(workspace_version(missing).is_err(), "{missing:?}");
    }
}

#[test]
fn scaffolded_versions_follow_the_workspace_version() {
    let version = live_version();
    let p = plan("probe-cap", &[Leaf::Web, Leaf::Dart], true).expect("plan");
    let manifest = &p.files.iter().find(|f| f.rel == "Cargo.toml").expect("manifest edit").content;
    assert!(manifest.contains(&format!(
        "nativeview-probe-cap = {{ version = \"{version}\", path = \"packages/modules/probe-cap\" }}"
    )));
    let pubspec = &p.files.iter().find(|f| f.rel == "packages/modules/probe-cap/dart/pubspec.yaml").expect("dart pubspec").content;
    assert!(pubspec.lines().any(|l| l == format!("version: {version}")), "{pubspec}");
}

fn rels(plan: &ModulePlan) -> Vec<&str> {
    plan.files.iter().filter(|f| !f.edits_existing).map(|f| f.rel.as_str()).collect()
}

#[test]
fn names_are_kebab_case_and_spelled_consistently() {
    let n = CapName::parse("ambient-light2").expect("valid");
    assert_eq!((n.snake.as_str(), n.pascal.as_str(), n.upper.as_str(), n.flat.as_str()), ("ambient_light2", "AmbientLight2", "AMBIENT_LIGHT2", "ambientlight2"));
    for bad in ["", "Ambient", "ambient_light", "-ambient", "ambient-", "ambient--light", "2d", "web", "skia", "core", "nv-thing", &"a".repeat(33)] {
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
    assert_eq!(table.crate_names(), ["nativeview-probe-cap", "nativeview-probe-cap-web", "nativeview-probe-cap-skia"]);
    let files = rels(&table);
    assert!(files.contains(&"packages/modules/probe-cap/web/src/lib.rs") && files.contains(&"packages/modules/probe-cap/skia/benches/probe_cap_skia_bench.rs"));
    assert!(!files.iter().any(|f| f.ends_with("/src/spec.rs") || f.ends_with("build.rs") || f.contains("/cxx/")));
    let lib = &table.files.iter().find(|f| f.rel == "packages/modules/probe-cap/src/lib.rs").expect("lib").content;
    assert!(lib.contains("pub struct ProbeCap") && !lib.contains("pub mod spec"));

    let direct = plan("probe-cap", &Leaf::ALL, true).expect("plan");
    let files = rels(&direct);
    for f in [
        "packages/modules/probe-cap/CMakeLists.txt",
        "packages/modules/probe-cap/src/spec.rs",
        "packages/modules/probe-cap/build.rs",
        "packages/modules/probe-cap/Package.swift",
        "packages/modules/probe-cap/cxx/include/module.modulemap",
        "packages/modules/probe-cap/apple/Sources/NativeViewProbeCapAppleCore/include/nv_probe_cap_apple_core.h",
        "packages/modules/probe-cap/apple/Sources/NativeViewProbeCapAppleCore/nv_probe_cap_apple_core.m",
        "packages/modules/probe-cap/apple/NativeViewProbeCapApple.h",
        "packages/modules/probe-cap/apple/NativeViewProbeCapApple.mm",
        "packages/modules/probe-cap/windows/nv_probe_cap_win_core.h",
        "packages/modules/probe-cap/windows/nv_probe_cap_win_core.c",
        "packages/modules/probe-cap/windows/NvProbeCapWin.hpp",
        "packages/modules/probe-cap/windows/NvProbeCapWin.cpp",
        "packages/modules/probe-cap/linux/nv_probe_cap_linux_core.h",
        "packages/modules/probe-cap/linux/nv_probe_cap_linux_core.c",
        "packages/modules/probe-cap/linux/NvProbeCapLinux.hpp",
        "packages/modules/probe-cap/linux/NvProbeCapLinux.cpp",
        "packages/modules/probe-cap/android/src/main/kotlin/io/github/nativeview/probecap/AndroidProbeCapHost.kt",
        "packages/modules/probe-cap/dart/lib/src/dart_probe_cap_host.dart",
    ] {
        assert!(files.contains(&f), "missing {f}");
    }
    assert!(!files.iter().any(|f| f.ends_with("/cxx/CMakeLists.txt") || f.contains("/gtk/") || f.contains("/qt/")),
        "OS-first scaffold must emit root CMakeLists.txt and zero gtk/qt boilerplate: {files:?}");
    assert_eq!(files.iter().filter(|f| f.ends_with("module.modulemap")).count(), 2, "one shared cxx module map + the apple extern map");
    let cmake = &direct.files.iter().find(|f| f.rel == "packages/modules/probe-cap/CMakeLists.txt").expect("cmake").content;
    assert!(cmake.contains("nv_define_os_module(") && cmake.contains("APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewProbeCapAppleCore/include"));
    let pkg = &direct.files.iter().find(|f| f.rel == "packages/modules/probe-cap/Package.swift").expect("pkg").content;
    assert!(pkg.contains("NativeViewProbeCapAppleCore") && !pkg.contains("unsafeFlags"));
    let manifest = &direct.files.iter().find(|f| f.rel == "packages/modules/probe-cap/Cargo.toml").expect("manifest").content;
    assert!(manifest.contains("[package.metadata.nativeview]\nswift_target = \"NativeViewProbeCapApple\""));
    assert!(manifest.contains("nativeview-hybrid-macros = { workspace = true }"));
    assert!(manifest.contains("nativeview-module-build = { workspace = true }"));
    assert!(!manifest.contains("nativeview-codegen"));

    let spec_only = plan("probe-cap", &[], true).expect("plan");
    assert_eq!(spec_only.crate_names(), ["nativeview-probe-cap"]);
    let spec_only_files = rels(&spec_only);
    assert!(spec_only_files.contains(&"packages/modules/probe-cap/src/spec.rs"));
    assert!(!spec_only_files.iter().any(|f| f.contains("/web/") || f.contains("/apple/") || f.ends_with("build.rs")));
}

#[test]
fn interface_id_is_one_past_the_highest_spec() {
    let direct = plan("probe-cap", &[], true).expect("plan");
    let spec = &direct.files.iter().find(|f| f.rel.ends_with("/src/spec.rs")).expect("spec").content;
    let id = spec.split("interface_id = 0x").nth(2).and_then(|s| u16::from_str_radix(&s[..4], 16).ok()).expect("interface id");
    let mut highest = 0;
    for module in fs::read_dir(repo().join("packages/modules")).expect("modules").flatten() {
        let Ok(text) = fs::read_to_string(module.path().join("src/spec.rs")) else { continue };
        for s in text.split("interface_id = 0x").skip(1) {
            highest = highest.max(u16::from_str_radix(&s[..4], 16).expect("hex id"));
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
    assert!(manifest.contains(&format!(
        "nativeview-probe-cap-web = {{ version = \"{}\", path = \"packages/modules/probe-cap/web\" }}",
        live_version()
    )));
    let progress_raw = &p.files.iter().find(|f| f.rel == "docs/progress.json").expect("progress.json edit").content;
    let progress = nativeview_progress_schema::parse_progress_json(progress_raw).expect("valid progress.json");
    assert!(progress.areas.modules.windows(2).all(|w| w[0].id < w[1].id));
    let entry = progress.areas.modules.iter().find(|m| m.id == "probe-cap").expect("probe-cap entry");
    assert_eq!(entry.level, nativeview_progress_schema::Level::L0);
    assert!(!entry.direct_spec && entry.interface_id.is_none());
    assert_eq!(entry.leaves.keys().map(String::as_str).collect::<Vec<_>>(), ["web"]);
    assert!(entry.summary.starts_with("Probe capability. Scaffolded by `nv new module`"));

    let direct = plan("probe-direct", &Leaf::ALL, true).expect("direct plan");
    let direct_progress = nativeview_progress_schema::parse_progress_json(
        &direct.files.iter().find(|f| f.rel == "docs/progress.json").expect("direct progress edit").content,
    )
    .expect("valid direct progress.json");
    let direct_entry = direct_progress.areas.modules.iter().find(|m| m.id == "probe-direct").expect("probe-direct entry");
    assert!(direct_entry.direct_spec && direct_entry.interface_id.is_some());
    assert_eq!(
        direct_entry.leaves.keys().map(String::as_str).collect::<Vec<_>>(),
        ["android", "apple", "cxx", "dart", "linux", "skia", "web", "windows"]
    );

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("scaffold-unit-write");
    let _ = fs::remove_dir_all(&dir);
    p.write(&dir).expect("first write");
    let again = p.write(&dir).expect_err("second write must refuse to overwrite");
    assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);
}

/// Every file under `dir` with its content (directories as `<dir>/`), to compare whole trees.
fn snapshot(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).expect("read dir").flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(dir).expect("under dir").to_string_lossy().into_owned();
            if path.is_dir() {
                out.push((format!("{rel}/"), None));
                stack.push(path);
            } else {
                out.push((rel, Some(fs::read(&path).expect("read"))));
            }
        }
    }
    out.sort();
    out
}

/// Failure injection with real file-system errors: a failing replace of the last edited file
/// (a directory stands where it goes) and a failing create (a file stands where a module
/// directory goes) each leave the tree byte-identical, the other edit restored and every created
/// file and directory gone.
#[test]
fn a_failing_write_rolls_everything_back() {
    let p = plan("probe-cap", &[Leaf::Web], false).expect("plan");
    let edits: Vec<&str> = p.files.iter().filter(|f| f.edits_existing).map(|f| f.rel.as_str()).collect();
    assert!(edits.len() >= 2, "the plan edits several shared files: {edits:?}");
    let seeded = |name: &str| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        for rel in &edits {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(&path, format!("original {rel}\n")).expect("seed");
        }
        dir
    };

    let dir = seeded("scaffold-rollback-replace");
    let last = dir.join(edits[edits.len() - 1]);
    fs::remove_file(&last).expect("unseed");
    fs::create_dir_all(last.join("blocker")).expect("a non-empty directory where the edit goes");
    let before = snapshot(&dir);
    p.write(&dir).expect_err("renaming over a non-empty directory fails");
    assert_eq!(snapshot(&dir), before, "a failed replace restores the earlier edits and removes every new file");

    let dir = seeded("scaffold-rollback-create");
    fs::create_dir_all(dir.join("packages/modules/probe-cap")).expect("module dir");
    fs::write(dir.join("packages/modules/probe-cap/web"), "a file where the web leaf directory goes").expect("blocker");
    let before = snapshot(&dir);
    p.write(&dir).expect_err("creating under a file fails");
    assert_eq!(snapshot(&dir), before, "a failed create removes the files and directories created before it");
}
