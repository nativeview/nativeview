//! macOS universal (`arm64` + `x86_64`) Mach-O verification, `lipo` assembly, and dual-arch
//! cross-compilation support for `nv package -t macos --universal`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::build::apple::macos_bundle::set_mode;
use crate::build::companion::{
    companion_cmake_configure_args, companion_host_cache_dir, companion_runtime_spec,
};
use crate::build::host_cache::{
    cargo_host_shell_spec, cmake_build_args, cmake_configure_args, expected_cmake_generator,
    has_ninja_on_path, host_cache_dir, locate_cmake_shell_binary, modules_cache_key,
    prebuild_runtime_spec, reset_stale_cmake_cache, HostShell,
};
use crate::build::options::app_cdylib_spec;
use crate::build::signing::{run_resolved_command, ResolvedCommand};
use crate::build::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
use crate::build::target::ResolvedBuildPlan;
use crate::cargo_env::{build_artifact, AppContext, NvSdkRoot};

/// Rust target triple and corresponding Apple `CMAKE_OSX_ARCHITECTURES` token for universal macOS.
pub(crate) const MACOS_UNIVERSAL_SLICES: &[(&str, &str)] = &[
    ("aarch64-apple-darwin", "arm64"),
    ("x86_64-apple-darwin", "x86_64"),
];

const MACHO_FAT_MAGIC_BE: u32 = 0xCAFE_BABE;
const MACHO_FAT_CIGAM_LE: u32 = 0xBEBA_FECA;
const MACHO_FAT64_MAGIC_BE: u32 = 0xCAFE_BABF;
const MACHO_FAT64_CIGAM_LE: u32 = 0xBFBA_FECA;
const MACHO_THIN_MAGICS: &[[u8; 4]] = &[
    [0xFE, 0xED, 0xFA, 0xCE],
    [0xCE, 0xFA, 0xED, 0xFE],
    [0xFE, 0xED, 0xFA, 0xCF],
    [0xCF, 0xFA, 0xED, 0xFE],
];
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const CPU_TYPE_ARM64: u32 = 0x0100_000C;

/// Returns `true` when `path` begins with a Mach-O universal ("fat") binary header magic.
pub(crate) fn is_macho_universal_binary(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok()
        && matches!(
            magic,
            [0xCA, 0xFE, 0xBA, 0xBE]
                | [0xBE, 0xBA, 0xFE, 0xCA]
                | [0xCA, 0xFE, 0xBA, 0xBF]
                | [0xBF, 0xBA, 0xFE, 0xCA]
        )
}

/// Returns `true` when `path` begins with a thin or universal Mach-O binary magic header.
pub(crate) fn is_macho_binary(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    MACHO_THIN_MAGICS.contains(&magic)
        || matches!(
            magic,
            [0xCA, 0xFE, 0xBA, 0xBE]
                | [0xBE, 0xBA, 0xFE, 0xCA]
                | [0xCA, 0xFE, 0xBA, 0xBF]
                | [0xBF, 0xBA, 0xFE, 0xCA]
        )
}

/// Parses the slice CPU architecture names (`"arm64"`, `"x86_64"`) from a universal Mach-O fat
/// binary header. Returns `Ok(None)` for non-universal files.
pub(crate) fn parse_macho_universal_arches(path: &Path) -> Result<Option<Vec<&'static str>>, String> {
    let mut file = fs::File::open(path)
        .map_err(|e| format!("failed to open Mach-O '{}': {e}", path.display()))?;
    let mut hdr = [0u8; 8];
    if file.read_exact(&mut hdr).is_err() {
        return Ok(None);
    }
    let magic_be = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let (is_64, swapped) = match magic_be {
        MACHO_FAT_MAGIC_BE => (false, false),
        MACHO_FAT_CIGAM_LE => (false, true),
        MACHO_FAT64_MAGIC_BE => (true, false),
        MACHO_FAT64_CIGAM_LE => (true, true),
        _ => return Ok(None),
    };
    let nfat = if swapped {
        u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]])
    } else {
        u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]])
    };
    if nfat == 0 || nfat > 32 {
        return Err(format!(
            "Mach-O universal binary '{}' has invalid slice count {nfat}",
            path.display()
        ));
    }
    let entry_len = if is_64 { 32usize } else { 20usize };
    let mut table = vec![0u8; (nfat as usize) * entry_len];
    file.read_exact(&mut table)
        .map_err(|e| format!("truncated Mach-O fat header in '{}': {e}", path.display()))?;

    let mut arches = Vec::with_capacity(nfat as usize);
    for i in 0..(nfat as usize) {
        let base = i * entry_len;
        let raw_cpu = [table[base], table[base + 1], table[base + 2], table[base + 3]];
        let cputype = if swapped { u32::from_le_bytes(raw_cpu) } else { u32::from_be_bytes(raw_cpu) };
        match cputype {
            CPU_TYPE_ARM64 => arches.push("arm64"),
            CPU_TYPE_X86_64 => arches.push("x86_64"),
            _ => arches.push("other"),
        }
    }
    Ok(Some(arches))
}

/// Verifies `path` is a Mach-O universal binary containing BOTH `arm64` and `x86_64` slices.
pub(crate) fn verify_macho_universal_arm64_x86_64(path: &Path) -> Result<(), String> {
    if !is_macho_universal_binary(path) {
        return Err(format!(
            "expected universal Mach-O binary (arm64 + x86_64), but '{}' is not a fat Mach-O binary",
            path.display()
        ));
    }
    let Some(arches) = parse_macho_universal_arches(path)? else {
        return Err(format!(
            "expected universal Mach-O binary (arm64 + x86_64), but '{}' has no fat header",
            path.display()
        ));
    };
    if !arches.contains(&"arm64") || !arches.contains(&"x86_64") {
        return Err(format!(
            "Mach-O universal binary '{}' is missing required slices (found {:?}, expected both arm64 and x86_64)",
            path.display(),
            arches
        ));
    }
    Ok(())
}

/// Verifies every Mach-O executable and shared library inside `app_bundle` (`Contents/MacOS/` and
/// `Contents/Frameworks/`) is a universal binary containing both `arm64` and `x86_64` slices.
pub(crate) fn verify_app_bundle_universal_machos(app_bundle: &Path) -> Result<usize, String> {
    let contents = app_bundle.join("Contents");
    if !contents.is_dir() {
        return Err(format!("invalid macOS .app bundle '{}'", app_bundle.display()));
    }
    let mut verified = 0usize;
    let mut stack = vec![contents];
    while let Some(dir) = stack.pop() {
        let mut children: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
            .flatten()
            .map(|e| e.path())
            .collect();
        children.sort();
        for path in children {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() && is_macho_binary(&path) {
                verify_macho_universal_arm64_x86_64(&path)?;
                verified += 1;
            }
        }
    }
    if verified == 0 {
        return Err(format!(
            "universal macOS .app bundle '{}' contains no Mach-O binaries",
            app_bundle.display()
        ));
    }
    Ok(verified)
}

/// Builds the `lipo -create` command combining two or more single-arch Mach-O binaries.
pub(crate) fn build_lipo_create_command(
    inputs: &[PathBuf],
    output: &Path,
) -> Result<ResolvedCommand, String> {
    if inputs.len() < 2 {
        return Err(format!(
            "lipo universal assembly requires at least 2 Mach-O slice binaries (got {})",
            inputs.len()
        ));
    }
    let mut cmd = ResolvedCommand::new("lipo");
    cmd.arg("-create");
    for input in inputs {
        cmd.arg(input.display().to_string());
    }
    cmd.args(["-output", &output.display().to_string()]);
    Ok(cmd)
}

/// Appends macOS universal slice CMake flags (`CMAKE_OSX_ARCHITECTURES` and
/// `NV_RUNTIME_CARGO_TARGET`) so both C++/ObjC targets and Rust C-ABI module dylibs (such as
/// `libnativeview_updater.dylib` via `NvUpdaterCAbi.cmake`) build for the exact slice arch.
pub(crate) fn append_macos_universal_cmake_args(
    cfg_args: &mut Vec<String>,
    rust_triple: &str,
    cmake_arch: &str,
) {
    cfg_args.push(format!("-DCMAKE_OSX_ARCHITECTURES={cmake_arch}"));
    cfg_args.push(format!("-DNV_RUNTIME_CARGO_TARGET={rust_triple}"));
}

/// Verifies a single-architecture Mach-O slice matches `expected_arch` (`"arm64"` or `"x86_64"`)
/// via `lipo -archs` before merging slices with `lipo -create`.
pub(crate) fn verify_slice_matches_arch(path: &Path, expected_arch: &str) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("universal Mach-O slice does not exist: '{}'", path.display()));
    }
    let out = Command::new("lipo")
        .args(["-archs", &path.display().to_string()])
        .output()
        .map_err(|e| format!("failed to run `lipo -archs` on '{}': {e}", path.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "`lipo -archs` failed on '{}': {}",
            path.display(),
            stderr.trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let arches: Vec<&str> = stdout.split_whitespace().collect();
    if arches.len() != 1 || arches[0] != expected_arch {
        return Err(format!(
            "Mach-O slice '{}' has architectures {:?}, expected single slice '{}'",
            path.display(),
            arches,
            expected_arch
        ));
    }
    Ok(())
}

/// Assembles a universal Mach-O binary from `inputs` via `lipo -create`, sets mode `0755`, and
/// verifies the resulting file contains both `arm64` and `x86_64` Mach-O slices.
pub(crate) fn assemble_universal_binary(inputs: &[PathBuf], output: &Path) -> Result<PathBuf, String> {
    for input in inputs {
        if !input.is_file() {
            return Err(format!("lipo input binary does not exist: '{}'", input.display()));
        }
    }
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    run_resolved_command(&build_lipo_create_command(inputs, output)?, &BTreeMap::new())?;
    set_mode(output, 0o755)?;
    verify_macho_universal_arm64_x86_64(output)?;
    Ok(output.to_path_buf())
}

/// Verifies both `aarch64-apple-darwin` and `x86_64-apple-darwin` Rust targets are installed.
pub(crate) fn ensure_macos_universal_rust_targets() -> Result<(), String> {
    let installed: Option<Vec<String>> = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty())
                .collect()
        });

    for &(triple, _) in MACOS_UNIVERSAL_SLICES {
        let ok = if let Some(ref list) = installed {
            list.iter().any(|t| t == triple)
        } else {
            Command::new("rustc")
                .args(["--print", "target-libdir", "--target", triple])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
                .is_some_and(|dir| dir.is_dir())
        };
        if !ok {
            return Err(format!(
                "`nv package --target macos --universal` requires Rust target '{triple}', which is not installed. Install it with: rustup target add {triple}"
            ));
        }
    }
    Ok(())
}

/// Built per-arch macOS host shell, optional app `cdylib`, and per-arch runtime shared library
/// slices ready for `lipo` assembly.
#[derive(Debug, Clone)]
pub(crate) struct BuiltMacosUniversalSlices {
    pub shell_slices: Vec<PathBuf>,
    pub dylib_slices: Option<Vec<PathBuf>>,
    pub runtime_lib_slices: BTreeMap<String, Vec<PathBuf>>,
}

fn build_macos_host_shell_for_arch(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    plan: &ResolvedBuildPlan,
    modules: &[String],
    static_app: Option<(&Path, &str)>,
    (rust_triple, cmake_arch): (&str, &str),
) -> Result<PathBuf, String> {
    if shell.cargo_shell_package().is_some() {
        let pkg = shell
            .cargo_shell_package()
            .ok_or_else(|| format!("shell '{}' is not a Cargo host shell", shell.as_str()))?;
        if sdk_root.is_packaged_sdk() {
            let prebuilt = match shell {
                HostShell::Skia => crate::cargo_env::sdk::resolve_prebuilt_skia_shell(sdk_root, rust_triple)?,
                HostShell::Tui => crate::cargo_env::sdk::resolve_prebuilt_tui_shell(sdk_root, rust_triple)?,
                _ => None,
            };
            return prebuilt.ok_or_else(|| {
                format!(
                    "--universal macOS packaging requires prebuilt '{pkg}' for '{rust_triple}' in packaged SDK '{}'",
                    sdk_root.path().display()
                )
            });
        }
        let mut spec = cargo_host_shell_spec(sdk_root.path(), target_dir, shell, plan.profile)
            .ok_or_else(|| format!("shell '{}' is not a Cargo host shell", shell.as_str()))?;
        spec.target_triple = Some(rust_triple.to_owned());
        println!("==> Building host shell '{pkg}' for {rust_triple}...");
        return build_artifact(&spec);
    }

    let host_dir = shell
        .cmake_host_dir()
        .ok_or_else(|| format!("shell '{}' has no CMake host directory", shell.as_str()))?;
    let target_name = shell
        .cmake_target_name()
        .ok_or_else(|| format!("shell '{}' has no CMake target", shell.as_str()))?;
    let source_dir = sdk_root.path().join("hosts").join(host_dir);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing host CMakeLists.txt at '{}'", source_dir.display()));
    }

    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let static_app_key = static_app.map(|(_, key)| key);
    let runtime_lib = match static_app {
        Some((lib, _)) => lib.to_path_buf(),
        None => {
            if sdk_root.is_packaged_sdk() {
                crate::cargo_env::sdk::resolve_prebuilt_runtime_lib(sdk_root, rust_triple)?
                    .ok_or_else(|| {
                        format!(
                            "--universal macOS packaging requires prebuilt `libnv_runtime` for '{rust_triple}' in packaged SDK '{}'",
                            sdk_root.path().display()
                        )
                    })?
            } else {
                let mut rt_spec = prebuild_runtime_spec(
                    sdk_root.path(),
                    target_dir,
                    plan.profile,
                    plan.wire_enabled,
                    false,
                );
                rt_spec.target_triple = Some(rust_triple.to_owned());
                println!("==> Building nativeview-runtime staticlib for {rust_triple}...");
                build_artifact(&rt_spec)?
            }
        }
    };

    let base_cache =
        host_cache_dir(target_dir, shell, plan.profile, plan.wire_enabled, static_app_key, modules);
    let build_dir = base_cache.with_file_name(format!(
        "{}-{cmake_arch}",
        base_cache.file_name().and_then(|n| n.to_str()).unwrap_or("macos")
    ));
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;

    let mut cfg_args = cmake_configure_args(
        &source_dir,
        &build_dir,
        shell,
        plan.profile,
        modules,
        &runtime_lib,
        static_app_key.is_some(),
        None,
        use_ninja,
        true,
    );
    append_macos_universal_cmake_args(&mut cfg_args, rust_triple, cmake_arch);
    println!(
        "==> Configuring '{target_name}' ({cmake_arch}, modules={})...",
        modules_cache_key(modules)
    );
    let cfg_status = Command::new("cmake")
        .args(&cfg_args)
        .status()
        .map_err(|e| format!("failed to run `cmake` configure for {cmake_arch}: {e}"))?;
    if !cfg_status.success() {
        return Err(format!(
            "`cmake` configure for '{target_name}' ({cmake_arch}) failed with {cfg_status}"
        ));
    }

    println!("==> Building '{target_name}' ({cmake_arch})...");
    let build_args = cmake_build_args(&build_dir, target_name, plan.profile, false);
    let build_status = Command::new("cmake")
        .args(&build_args)
        .status()
        .map_err(|e| format!("failed to run `cmake --build` for {cmake_arch}: {e}"))?;
    if !build_status.success() {
        return Err(format!(
            "`cmake --build` for '{target_name}' ({cmake_arch}) failed with {build_status}"
        ));
    }

    locate_cmake_shell_binary(&build_dir, target_name, plan.profile, "").ok_or_else(|| {
        format!(
            "CMake build succeeded but '{target_name}' ({cmake_arch}) was not found under '{}'",
            build_dir.display()
        )
    })
}

/// Builds BOTH `aarch64-apple-darwin` and `x86_64-apple-darwin` host shell binaries and app
/// `cdylib`s (or statically linked host shells) for full `nv package --target macos --universal`.
pub(crate) fn build_macos_universal_slices(
    app: &AppContext,
    sdk: &NvSdkRoot,
    plan: &ResolvedBuildPlan,
    shell: HostShell,
) -> Result<BuiltMacosUniversalSlices, String> {
    ensure_macos_universal_rust_targets()?;

    let mut shell_slices = Vec::with_capacity(MACOS_UNIVERSAL_SLICES.len());
    let mut dylib_slices = Vec::with_capacity(MACOS_UNIVERSAL_SLICES.len());
    let mut runtime_lib_slices: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();

    for &(triple, cmake_arch) in MACOS_UNIVERSAL_SLICES {
        let (dylib, static_lib) = if plan.static_link {
            let leaf_spec = StaticLeafSpec::for_app(
                app,
                sdk.path(),
                plan.wire_enabled,
                plan.feature_selection(),
                plan.profile,
                Some(triple),
                BTreeMap::new(),
                false,
            );
            (None, Some(build_static_app_lib(&leaf_spec)?))
        } else {
            let mut spec =
                app_cdylib_spec(app, plan.profile, plan.feature_selection(), ".dylib");
            spec.target_triple = Some(triple.to_owned());
            println!("==> Building app cdylib '{}' for {triple}...", app.package_name);
            (Some(build_artifact(&spec)?), None)
        };

        let host_bin = build_macos_host_shell_for_arch(
            sdk,
            &app.target_directory,
            shell,
            plan,
            &app.host_modules,
            static_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
            (triple, cmake_arch),
        )?;
        verify_slice_matches_arch(&host_bin, cmake_arch)?;
        for lib in crate::build::package::inventory::collect_staged_runtime_libs(&host_bin, &[]) {
            if is_macho_binary(&lib) {
                verify_slice_matches_arch(&lib, cmake_arch)?;
            }
            if let Some(name) = lib.file_name().and_then(|n| n.to_str()) {
                runtime_lib_slices.entry(name.to_owned()).or_default().push(lib);
            }
        }
        shell_slices.push(host_bin);
        if let Some(d) = dylib {
            verify_slice_matches_arch(&d, cmake_arch)?;
            dylib_slices.push(d);
        }
    }

    for (name, slices) in &runtime_lib_slices {
        if slices.len() != shell_slices.len() {
            return Err(format!(
                "--universal macOS build produced runtime library '{name}' for only {} of {} architecture slices",
                slices.len(),
                shell_slices.len()
            ));
        }
    }

    Ok(BuiltMacosUniversalSlices {
        shell_slices,
        dylib_slices: (!dylib_slices.is_empty()).then_some(dylib_slices),
        runtime_lib_slices,
    })
}

/// Builds BOTH `aarch64-apple-darwin` and `x86_64-apple-darwin` Companion host shell binaries and
/// runtime shared libraries (`-DNV_ENABLE_COMPANION=ON`) for `nv package --companion --universal`.
pub(crate) fn build_macos_companion_universal_slices(
    sdk: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
) -> Result<BuiltMacosUniversalSlices, String> {
    ensure_macos_universal_rust_targets()?;
    let host_dir = shell
        .cmake_host_dir()
        .ok_or_else(|| format!("shell '{}' has no CMake host directory", shell.as_str()))?;
    let target_name = shell
        .cmake_target_name()
        .ok_or_else(|| format!("shell '{}' has no CMake target", shell.as_str()))?;
    let source_dir = sdk.path().join("hosts").join(host_dir);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing host CMakeLists.txt at '{}'", source_dir.display()));
    }
    crate::codegen::ensure_sdk_abi_headers(sdk)?;

    let profile = crate::cargo_env::BuildProfile::from_release(release, false);
    let base_cache = companion_host_cache_dir(target_dir, shell, release, modules);
    let use_ninja = has_ninja_on_path();

    let mut shell_slices = Vec::with_capacity(MACOS_UNIVERSAL_SLICES.len());
    let mut runtime_lib_slices: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();

    for &(triple, cmake_arch) in MACOS_UNIVERSAL_SLICES {
        println!("==> Building nativeview-companion-runtime staticlib for {triple}...");
        let runtime_lib = build_artifact(&companion_runtime_spec(
            sdk.path(),
            target_dir,
            Some(triple),
            release,
            false,
            BTreeMap::new(),
        ))?;

        let build_dir = base_cache.with_file_name(format!(
            "{}-{cmake_arch}",
            base_cache.file_name().and_then(|n| n.to_str()).unwrap_or("companion-macos")
        ));
        reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;

        let mut cfg_args = companion_cmake_configure_args(
            &source_dir,
            &build_dir,
            shell,
            release,
            modules,
            &runtime_lib,
            None,
            use_ninja,
            true,
        );
        append_macos_universal_cmake_args(&mut cfg_args, triple, cmake_arch);
        println!("==> Configuring Companion '{target_name}' ({cmake_arch})...");
        let cfg_status = Command::new("cmake")
            .args(&cfg_args)
            .status()
            .map_err(|e| format!("failed to run `cmake` configure for Companion {cmake_arch}: {e}"))?;
        if !cfg_status.success() {
            return Err(format!(
                "`cmake` configure for Companion '{target_name}' ({cmake_arch}) failed with {cfg_status}"
            ));
        }
        println!("==> Building Companion '{target_name}' ({cmake_arch})...");
        let build_args = cmake_build_args(&build_dir, target_name, profile, false);
        let build_status = Command::new("cmake")
            .args(&build_args)
            .status()
            .map_err(|e| format!("failed to run `cmake --build` for Companion {cmake_arch}: {e}"))?;
        if !build_status.success() {
            return Err(format!(
                "`cmake --build` for Companion '{target_name}' ({cmake_arch}) failed with {build_status}"
            ));
        }

        let host_bin = locate_cmake_shell_binary(&build_dir, target_name, profile, "")
            .ok_or_else(|| {
                format!(
                    "Companion CMake build succeeded but '{target_name}' ({cmake_arch}) was not found under '{}'",
                    build_dir.display()
                )
            })?;
        verify_slice_matches_arch(&host_bin, cmake_arch)?;
        for lib in crate::build::package::inventory::collect_staged_runtime_libs(&host_bin, &[]) {
            if is_macho_binary(&lib) {
                verify_slice_matches_arch(&lib, cmake_arch)?;
            }
            if let Some(name) = lib.file_name().and_then(|n| n.to_str()) {
                runtime_lib_slices.entry(name.to_owned()).or_default().push(lib);
            }
        }
        shell_slices.push(host_bin);
    }

    for (name, slices) in &runtime_lib_slices {
        if slices.len() != shell_slices.len() {
            return Err(format!(
                "--companion --universal macOS build produced runtime library '{name}' for only {} of {} architecture slices",
                slices.len(),
                shell_slices.len()
            ));
        }
    }

    Ok(BuiltMacosUniversalSlices { shell_slices, dylib_slices: None, runtime_lib_slices })
}
