//! `nativeview-scaffold` request validation, file sets and shared-file edits against the real repository
//! (read-only; writes go to Cargo's per-target scratch directory).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_scaffold::{
    edit_gradle_test_settings, edit_modules_docs_meta, plan_module, workspace_version, CapName,
    Leaf, ModulePlan, ModuleRequest,
};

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
    for bad in ["", "Ambient", "ambient_light", "-ambient", "ambient-", "ambient--light", "2d", "web", "skia", "tui", "core", "nv-thing", &"a".repeat(33)] {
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
    let table = plan("probe-cap", &[Leaf::Tui, Leaf::Skia, Leaf::Web, Leaf::Web], false).expect("plan");
    assert_eq!(table.request.leaves, [Leaf::Web, Leaf::Skia, Leaf::Tui]);
    assert_eq!(table.crate_names(), ["nativeview-probe-cap", "nativeview-probe-cap-web", "nativeview-probe-cap-skia", "nativeview-probe-cap-tui"]);
    let files = rels(&table);
    assert!(files.contains(&"packages/modules/probe-cap/web/src/lib.rs") && files.contains(&"packages/modules/probe-cap/skia/benches/system_lookup.rs") && files.contains(&"packages/modules/probe-cap/tui/src/lib.rs"));
    let tui_lib = &table.files.iter().find(|f| f.rel == "packages/modules/probe-cap/tui/src/lib.rs").expect("tui lib").content;
    assert!(tui_lib.contains("impl CompositorTableSystem for ProbeCapTuiSystem") && tui_lib.contains("impl TuiTableSystem for ProbeCapTuiSystem"));
    let skia_lib = &table.files.iter().find(|f| f.rel == "packages/modules/probe-cap/skia/src/lib.rs").expect("skia lib").content;
    assert!(skia_lib.contains("impl CompositorTableSystem for ProbeCapSkiaSystem") && skia_lib.contains("impl SkiaTableSystem for ProbeCapSkiaSystem"));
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
        "packages/modules/probe-cap/apple/Sources/NativeViewProbeCapAppleCore/include/nv/probe_cap/apple/impl.h",
        "packages/modules/probe-cap/apple/Sources/NativeViewProbeCapAppleCore/impl.m",
        "packages/modules/probe-cap/apple/include/nv/probe_cap/apple/host.h",
        "packages/modules/probe-cap/apple/Host.mm",
        "packages/modules/probe-cap/windows/include/nv/probe_cap/windows/core.h",
        "packages/modules/probe-cap/windows/core.c",
        "packages/modules/probe-cap/windows/include/nv/probe_cap/windows/host.hpp",
        "packages/modules/probe-cap/windows/Host.cpp",
        "packages/modules/probe-cap/linux/include/nv/probe_cap/linux/core.h",
        "packages/modules/probe-cap/linux/core.c",
        "packages/modules/probe-cap/linux/include/nv/probe_cap/linux/host.hpp",
        "packages/modules/probe-cap/linux/Host.cpp",
        "packages/modules/probe-cap/android/src/main/kotlin/io/github/nativeview/probecap/AndroidProbeCapHost.kt",
        "packages/modules/probe-cap/dart/lib/src/host.dart",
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
    assert!(manifest.contains("[package.metadata.nativeview]\nspec = \"src/spec.rs\"\nswift_target = \"NativeViewProbeCapApple\""));
    assert!(manifest.contains("nativeview-hybrid-macros = { workspace = true }"));
    assert!(manifest.contains("nativeview-codegen = { workspace = true }"));
    assert!(manifest.contains("nativeview-module-build = { workspace = true }"));
    let build_rs = &direct.files.iter().find(|f| f.rel == "packages/modules/probe-cap/build.rs").expect("build.rs").content;
    assert!(build_rs.contains("nativeview_codegen::build::emit_spec_bindings();"));

    let spec_only = plan("probe-cap", &[], true).expect("plan");
    assert_eq!(spec_only.crate_names(), ["nativeview-probe-cap"]);
    let spec_only_files = rels(&spec_only);
    assert!(spec_only_files.contains(&"packages/modules/probe-cap/src/spec.rs"));
    assert!(spec_only_files.contains(&"packages/modules/probe-cap/build.rs"));
    let spec_only_build = &spec_only.files.iter().find(|f| f.rel == "packages/modules/probe-cap/build.rs").expect("spec-only build.rs").content;
    assert!(spec_only_build.contains("nativeview_codegen::build::emit_spec_bindings();"));
    assert!(!spec_only_files.iter().any(|f| f.contains("/web/") || f.contains("/apple/")));
}

#[test]
fn scaffolded_direct_spec_omits_explicit_interface_id() {
    let direct = plan("probe-cap", &[], true).expect("plan");
    let spec = &direct.files.iter().find(|f| f.rel.ends_with("/src/spec.rs")).expect("spec").content;
    assert!(
        !spec.contains("interface_id"),
        "scaffolded direct spec must use automatic XXH64 interface IDs:\n{spec}"
    );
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
    assert!(!entry.direct_spec);
    assert_eq!(entry.leaves.keys().map(String::as_str).collect::<Vec<_>>(), ["web"]);
    assert!(entry.summary.starts_with("Probe capability. Scaffolded by `nv new module`"));

    let direct = plan("probe-direct", &Leaf::ALL, true).expect("direct plan");
    let direct_progress = nativeview_progress_schema::parse_progress_json(
        &direct.files.iter().find(|f| f.rel == "docs/progress.json").expect("direct progress edit").content,
    )
    .expect("valid direct progress.json");
    let direct_entry = direct_progress.areas.modules.iter().find(|m| m.id == "probe-direct").expect("probe-direct entry");
    assert!(direct_entry.direct_spec);
    assert_eq!(
        direct_entry.leaves.keys().map(String::as_str).collect::<Vec<_>>(),
        ["android", "apple", "cxx", "dart", "linux", "skia", "tui", "web", "windows"]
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

#[test]
fn gradle_test_settings_edit_is_sorted_idempotent_comment_safe_and_scoped() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("scaffold-gradle-test-settings");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(base.join("gradle")).expect("mkdir gradle");
    let settings_path = base.join("gradle/test-settings.gradle.kts");

    // 1. Sorted insertion with comments, blank lines, trailing line comments, and an unrelated map.
    let initial = r#"
val unrelatedMap = linkedMapOf(
    "nativeview-zzz-android" to "packages/modules/zzz/android",
)

val testProjects = linkedMapOf(
    "nativeview-host-java" to "packages/core/host-java",
    // Modules
    "nativeview-alpha-android" to "packages/modules/alpha/android", // keep inline comment

    // commented-out entry must be ignored:
    // "nativeview-gamma-android" to "packages/modules/gamma/android",
    "nativeview-omega-android" to "packages/modules/omega/android",
)
"#;
    fs::write(&settings_path, initial).expect("write initial");

    let beta = CapName::parse("beta").expect("beta");
    let edited = edit_gradle_test_settings(&base, &beta).expect("insert beta");
    assert!(
        edited.content.contains(
            "\"nativeview-alpha-android\" to \"packages/modules/alpha/android\", // keep inline comment"
        ),
        "inline comments must be preserved:\n{}",
        edited.content
    );
    assert!(
        edited.content.contains("// commented-out entry must be ignored:"),
        "block comments inside module section must be preserved:\n{}",
        edited.content
    );
    let alpha_pos = edited.content.find("packages/modules/alpha/android").expect("alpha");
    let beta_pos = edited.content.find("packages/modules/beta/android").expect("beta");
    let omega_pos = edited.content.find("packages/modules/omega/android").expect("omega");
    assert!(alpha_pos < beta_pos && beta_pos < omega_pos, "must stay sorted:\n{}", edited.content);

    // 2. Idempotency: re-running with the same entry (even with a trailing inline comment) is a no-op.
    fs::write(&settings_path, &edited.content).expect("write edited");
    let again = edit_gradle_test_settings(&base, &beta).expect("idempotent re-run");
    assert_eq!(again.content, edited.content, "re-inserting existing entry must be idempotent");

    let alpha = CapName::parse("alpha").expect("alpha");
    let alpha_again = edit_gradle_test_settings(&base, &alpha).expect("idempotent with trailing comment");
    assert_eq!(alpha_again.content, edited.content, "existing entry with trailing comment must stay intact");

    // 3. Conflicting artifact key for the same module path returns an error.
    let conflicting = edited.content.replace(
        "\"nativeview-beta-android\" to \"packages/modules/beta/android\"",
        "\"nativeview-wrong-beta\" to \"packages/modules/beta/android\"",
    );
    fs::write(&settings_path, conflicting).expect("write conflicting");
    let conflict_err = edit_gradle_test_settings(&base, &beta).expect_err("conflicting key must error");
    assert!(conflict_err.0.contains("conflicting entry"), "got: {conflict_err}");

    // 4. Missing testProjects anchor returns a clear error.
    fs::write(&settings_path, "rootProject.name = \"empty\"\n").expect("write missing anchor");
    let missing_err = edit_gradle_test_settings(&base, &beta).expect_err("missing anchor must error");
    assert!(missing_err.0.contains("testProjects"), "got: {missing_err}");
}

#[test]
fn scaffolded_module_registers_sidebar_entry_in_modules_meta() {
    let base = std::env::temp_dir().join(format!("nv-scaffold-meta-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let meta_path = base.join("docs/content/modules/_meta.toml");
    fs::create_dir_all(meta_path.parent().expect("parent")).expect("mkdir");
    fs::write(
        &meta_path,
        "sep_ui = { type = \"separator\", title = \"UI Controls\" }\nbutton = { title = \"Button\" }\n\nsep_media = { type = \"separator\", title = \"Media\" }\n\nsep_device = { type = \"separator\", title = \"Device\" }\nhaptics = { title = \"Haptics\" }\n\nsep_data = { type = \"separator\", title = \"Data\" }\n",
    )
    .expect("write meta");

    let cap = CapName::parse("probe-cap").expect("cap");
    let ui_req = ModuleRequest::new("probe-cap", "Probe UI", vec![Leaf::Web], false);
    let edited = edit_modules_docs_meta(&base, &cap, &ui_req).expect("edit ui meta");
    assert!(edited.content.contains("probe-cap = { title = \"Probe Cap\" }"));
    assert!(edited.content.find("probe-cap =").unwrap() < edited.content.find("sep_media =").unwrap());

    let os_req = ModuleRequest::new("probe-cap", "Probe OS", vec![Leaf::Web], true);
    let edited_os = edit_modules_docs_meta(&base, &cap, &os_req).expect("edit os meta");
    assert!(edited_os.content.contains("probe-cap = { title = \"Probe Cap\" }"));
    assert!(edited_os.content.find("probe-cap =").unwrap() > edited_os.content.find("sep_device =").unwrap());
    assert!(edited_os.content.find("probe-cap =").unwrap() < edited_os.content.find("sep_data =").unwrap());

    // Idempotent for both `probe-cap=...` (no spaces) and `"probe-cap" = ...` (quoted key).
    let base_meta = fs::read_to_string(&meta_path).expect("read meta");
    for existing in [
        format!("probe-cap={{ title = \"Existing\" }}\n{base_meta}"),
        format!("\"probe-cap\" = {{ title = \"Quoted\" }}\n{base_meta}"),
    ] {
        fs::write(&meta_path, &existing).expect("write existing");
        let again = edit_modules_docs_meta(&base, &cap, &ui_req).expect("idempotent edit");
        assert_eq!(again.content, existing, "must not insert duplicate entry:\n{}", again.content);
    }

    // Missing target separator anchor returns an error instead of appending at EOF.
    fs::write(&meta_path, "sep_ui = { type = \"separator\", title = \"UI Controls\" }\n").expect("write no sep");
    let ui_err = edit_modules_docs_meta(&base, &cap, &ui_req).expect_err("missing sep_media");
    assert!(ui_err.0.contains("sep_media"), "got: {ui_err}");
    let os_err = edit_modules_docs_meta(&base, &cap, &os_req).expect_err("missing sep_data");
    assert!(os_err.0.contains("sep_data"), "got: {os_err}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn scaffolded_direct_module_registers_fail_closed_guest_policy() {
    let direct = plan("probe-direct", &[], true).expect("direct plan");
    let guest_toml = &direct
        .files
        .iter()
        .find(|f| f.rel == "packages/framework/guest-wasm/Cargo.toml")
        .expect("guest-wasm Cargo.toml edit")
        .content;
    assert!(guest_toml.contains("nativeview-probe-direct = { workspace = true, default-features = false }"));

    let policy = &direct
        .files
        .iter()
        .find(|f| f.rel == "packages/framework/guest-wasm/src/policy/mod.rs")
        .expect("guest-wasm policy edit")
        .content;
    assert!(policy.contains("pub const SVC_PROBE_DIRECT: u32 = nativeview_probe_direct::NV_MOD_PROBE_DIRECT_SERVICE_ID.raw();"));
    assert!(policy.contains(
        "ModulePolicyEntry { interface_id: SVC_PROBE_DIRECT, module_dir: \"probe-direct\", tier: PolicyTier::Denied },"
    ));

    let table_only = plan("probe-table", &[Leaf::Web], false).expect("table plan");
    assert!(!table_only.files.iter().any(|f| f.rel.starts_with("packages/framework/guest-wasm/")));
}
