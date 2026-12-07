//! Compiles and tests every host-language leaf scaffolded by `nv new module` (CMake C/C++/ObjC,
//! MinGW-w64 Windows cross-compile, SwiftPM Swift 6 `-warnings-as-errors`, Dart `analyze` + `test`,
//! and Android Gradle `compileDebugKotlin`) inside the isolated probe workspace.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nativeview_scaffold::{Leaf, ModulePlan};

use super::run;

const SKIP_DIRS: &[&str] = &[
    "target",
    "build",
    ".build",
    ".gradle",
    ".dart_tool",
    "node_modules",
    ".git",
];

fn tool_available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Copies `src` into `dst` recursively without overwriting files already present in `dst`
/// (preserving freshly generated ABI files emitted by `codegen abi --out <ws>`).
fn copy_tree_no_overwrite(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("mkdir host sdk dir");
    for entry in fs::read_dir(src).expect("read host sdk dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let ft = entry.file_type().expect("file type");
        if ft.is_dir() {
            if SKIP_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            copy_tree_no_overwrite(&entry.path(), &dst.join(&name));
        } else if ft.is_file() {
            let target = dst.join(&name);
            if !target.exists() {
                fs::copy(entry.path(), &target).expect("copy host sdk file");
            }
        }
    }
}

fn stage_host_sdks(root: &Path, ws: &Path) {
    for rel in [
        "cxx",
        "packages/core/host-cxx",
        "packages/core/host-swift",
        "packages/core/host-dart",
        "packages/core/host-java",
    ] {
        copy_tree_no_overwrite(&root.join(rel), &ws.join(rel));
    }
}

fn find_android_sdk() -> Option<PathBuf> {
    for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(p) = std::env::var_os(key).map(PathBuf::from)
            && p.is_dir()
        {
            return Some(p);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let sdk = home.join("Library/Android/sdk");
        if sdk.is_dir() {
            return Some(sdk);
        }
    }
    None
}

fn java_major_version(home: &Path) -> Option<u32> {
    let java = home.join("bin/java");
    if !java.is_file() {
        return None;
    }
    let out = Command::new(java).arg("-version").output().ok()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let quoted = text.split('"').nth(1)?;
    let major_str = quoted.split('.').next()?;
    major_str.parse::<u32>().ok()
}

fn find_java_home() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("JAVA_HOME").map(PathBuf::from) {
        candidates.push(p);
    }
    #[cfg(target_os = "macos")]
    candidates.push(PathBuf::from(
        "/Applications/Android Studio.app/Contents/jbr/Contents/Home",
    ));
    // Gradle 8.11.1 supports JDK 17..=23 (rejects JDK 25+).
    candidates
        .into_iter()
        .find(|home| java_major_version(home).is_some_and(|v| (17..=23).contains(&v)))
}

/// Compiles and tests every host-language leaf present in `plan` inside the isolated workspace `ws`.
pub(super) fn verify_host_leaves(root: &Path, ws: &Path, plan: &ModulePlan) {
    let leaves = &plan.request.leaves;
    let has_apple = leaves.contains(&Leaf::Apple);
    let has_cxx = leaves.contains(&Leaf::Cxx);
    let has_dart = leaves.contains(&Leaf::Dart);
    let has_android = leaves.contains(&Leaf::Android);
    if !(has_apple || has_cxx || has_dart || has_android) {
        return;
    }

    stage_host_sdks(root, ws);
    let mod_dir = ws.join("packages/modules").join(&plan.name.kebab);
    let is_ci = std::env::var_os("CI").is_some();

    if (has_apple || has_cxx) && (tool_available("cmake") || is_ci) {
        let build_dir = ws.join("build-cmake");
        run(
            &format!("{} cmake configure", plan.name.kebab),
            Command::new("cmake")
                .args(["-S"])
                .arg(&mod_dir)
                .arg("-B")
                .arg(&build_dir)
                .arg("-DNV_SKIP_CODEGEN=ON"),
        );
        run(
            &format!("{} cmake build", plan.name.kebab),
            Command::new("cmake").args(["--build"]).arg(&build_dir).arg("--parallel"),
        );

        if has_cxx && !cfg!(windows) && tool_available("x86_64-w64-mingw32-gcc") {
            let mingw_dir = ws.join("build-cmake-mingw");
            let tc = ws.join("cxx/cmake/toolchains/mingw-w64-x86_64.cmake");
            run(
                &format!("{} cmake mingw configure", plan.name.kebab),
                Command::new("cmake")
                    .args(["-S"])
                    .arg(&mod_dir)
                    .arg("-B")
                    .arg(&mingw_dir)
                    .arg(format!("-DCMAKE_TOOLCHAIN_FILE={}", tc.display()))
                    .arg("-DNV_SKIP_CODEGEN=ON"),
            );
            run(
                &format!("{} cmake mingw build", plan.name.kebab),
                Command::new("cmake").args(["--build"]).arg(&mingw_dir).arg("--parallel"),
            );
        }
    }

    if has_apple && cfg!(target_os = "macos") {
        run(
            &format!("{} swift build", plan.name.kebab),
            Command::new("swift")
                .args(["build", "--package-path"])
                .arg(&mod_dir)
                .args(["-Xswiftc", "-warnings-as-errors"]),
        );
    }

    if has_dart && (tool_available("dart") || is_ci) {
        let dart_dir = mod_dir.join("dart");
        let offline = Command::new("dart")
            .current_dir(&dart_dir)
            .args(["pub", "get", "--offline"])
            .status()
            .is_ok_and(|s| s.success());
        if !offline {
            run(
                &format!("{} dart pub get", plan.name.kebab),
                Command::new("dart").current_dir(&dart_dir).args(["pub", "get"]),
            );
        }
        run(
            &format!("{} dart analyze", plan.name.kebab),
            Command::new("dart")
                .current_dir(&dart_dir)
                .args(["analyze", "--fatal-infos"]),
        );
        run(
            &format!("{} dart test", plan.name.kebab),
            Command::new("dart").current_dir(&dart_dir).args(["test"]),
        );
    }

    if has_android {
        let gradlew = root.join("packages/backends/compose/gradlew");
        if gradlew.is_file()
            && let (Some(sdk), Some(java)) = (find_android_sdk(), find_java_home())
        {
            run(
                &format!("{} gradle compileDebugKotlin", plan.name.kebab),
                Command::new(&gradlew)
                    .env("ANDROID_HOME", &sdk)
                    .env("JAVA_HOME", &java)
                    .arg("-p")
                    .arg(mod_dir.join("android"))
                    .args(["compileDebugKotlin", "--no-daemon", "--console=plain"]),
            );
        }
    }
}
