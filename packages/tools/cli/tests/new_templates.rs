use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_test_support::toml_string;
use nativeview_cli::manifest::NvManifest;
use tempfile::TempDir;

fn workspace_root() -> PathBuf {
    nativeview_cargo::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("workspace root")
}

fn resolve_test_target_dir(ws_root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(raw) => {
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                let from_cwd = std::env::current_dir().ok().map(|cwd| cwd.join(&p));
                let from_ws = ws_root.join(&p);
                if from_cwd.as_ref().is_some_and(|c| c.exists()) {
                    from_cwd.expect("checked Some")
                } else if from_ws.exists() {
                    from_ws
                } else {
                    from_cwd.unwrap_or(from_ws)
                }
            }
        }
        None => ws_root.join("target/agent"),
    }
}

fn rewrite_workspace_deps(project_dir: &Path, ws_root: &Path) {
    let cargo_path = project_dir.join("Cargo.toml");
    let raw = fs::read_to_string(&cargo_path).expect("read scaffolded Cargo.toml");
    let nv_path = ws_root.join("packages/nativeview");
    let haptics_path = ws_root.join("packages/modules/haptics");

    let mut rewritten = String::from("[workspace]\n\n");
    for line in raw.lines() {
        if line.starts_with("nativeview = ") {
            let patched = replace_version_with_path(line, &nv_path);
            rewritten.push_str(&patched);
        } else if line.starts_with("nativeview-haptics = ") {
            let patched = replace_version_with_path(line, &haptics_path);
            rewritten.push_str(&patched);
        } else {
            rewritten.push_str(line);
        }
        rewritten.push('\n');
    }

    fs::write(&cargo_path, rewritten).expect("write rewritten Cargo.toml");
    for rel in ["src/lib.rs", "src/main.rs"] {
        let src_path = project_dir.join(rel);
        if src_path.is_file() {
            let src = fs::read_to_string(&src_path).expect("read template source");
            fs::write(&src_path, format!("#![deny(warnings)]\n{src}"))
                .expect("prepend deny(warnings) to template source");
        }
    }
    let lock_src = ws_root.join("Cargo.lock");
    if lock_src.is_file() {
        let _ = fs::copy(&lock_src, project_dir.join("Cargo.lock"));
    }
}

fn replace_version_with_path(line: &str, dep_path: &Path) -> String {
    let start = line.find("version = \"").expect("version field in dep line");
    let after_key = &line[start + "version = \"".len()..];
    let end_quote = after_key.find('"').expect("closing quote for version");
    let end = start + "version = \"".len() + end_quote + 1;
    let mut out = String::with_capacity(line.len() + 64);
    out.push_str(&line[..start]);
    out.push_str(&format!("path = {}", toml_string(dep_path)));
    out.push_str(&line[end..]);
    out
}

fn run_nv_new(dest: &Path, name: &str, template: &str) {
    let out = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args(["new", "app", name, "--template", template, "--dir"])
        .arg(dest)
        .output()
        .expect("run nv new app");
    assert!(
        out.status.success(),
        "nv new app {name} --template {template} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn cargo_check_template(project_dir: &Path, ws_root: &Path, extra_args: &[&str]) {
    let mut cmd = Command::new(env!("CARGO"));
    cmd.arg("check")
        .arg("--offline")
        .args(extra_args)
        .current_dir(project_dir)
        .env("CARGO_TARGET_DIR", resolve_test_target_dir(ws_root));
    let out = cmd.output().expect("run cargo check on scaffolded template");
    assert!(
        out.status.success(),
        "cargo check {:?} failed in {}:\nstdout:\n{}\nstderr:\n{}",
        extra_args,
        project_dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn starter_templates_scaffold_validate_and_compile_cleanly() {
    let ws_root = workspace_root();

    let cases: [(&str, &str, &[&str]); 4] = [
        ("basic", "hello-basic", &["--lib"]),
        ("desktop-workspace", "acme-workspace", &["--lib"]),
        ("mobile-consumer", "pocket-consumer", &["--lib"]),
        (
            "fullstack-docker",
            "cloud-fullstack",
            &["--all-targets", "--features", "server"],
        ),
    ];

    for (template, name, check_args) in cases {
        let tmp = TempDir::new().expect("tempdir");
        let dest = tmp.path().join(name);
        run_nv_new(&dest, name, template);

        let manifest = NvManifest::load_for_dir(&dest)
            .unwrap_or_else(|e| panic!("nativeview.toml for template {template} failed: {e}"));
        assert_eq!(manifest.app.name.as_deref(), Some(name));

        let lib_rs = fs::read_to_string(dest.join("src/lib.rs")).expect("read src/lib.rs");
        assert!(
            !lib_rs.contains(".unwrap()") && !lib_rs.contains(".expect("),
            "template {template} src/lib.rs must contain zero production unwrap/expect"
        );

        if template == "fullstack-docker" {
            let main_rs = fs::read_to_string(dest.join("src/main.rs")).expect("read src/main.rs");
            assert!(
                !main_rs.contains(".unwrap()") && !main_rs.contains(".expect("),
                "fullstack-docker src/main.rs must contain zero production unwrap/expect"
            );
            assert!(dest.join("Dockerfile").is_file());
            assert!(dest.join(".dockerignore").is_file());
        }

        rewrite_workspace_deps(&dest, &ws_root);
        cargo_check_template(&dest, &ws_root, check_args);
    }
}

#[test]
fn nv_init_accepts_starter_template_flag() {
    let tmp = TempDir::new().expect("tempdir");
    let app_dir = tmp.path().join("init-desktop");
    fs::create_dir_all(&app_dir).expect("mkdir");

    let out = Command::new(env!("CARGO_BIN_EXE_nv"))
        .current_dir(&app_dir)
        .args(["init", "--template", "desktop-workspace", "--no-cache"])
        .output()
        .expect("run nv init");
    assert!(
        out.status.success(),
        "nv init --template desktop-workspace failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let manifest = NvManifest::load_for_dir(&app_dir).expect("manifest parses");
    assert_eq!(manifest.app.name.as_deref(), Some("init-desktop"));
    assert!(manifest.app.multi_scene);
}
