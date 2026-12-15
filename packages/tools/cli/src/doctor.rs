//! `nv doctor` — environment and SDK health check.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use crate::build::probe::{format_tier3_doctor_section, SystemProbe};
use crate::cache::{
    format_cache_doctor_lines, resolve_global_kache_config_path, user_cargo_config_path_with,
};

pub(crate) fn probe_tool(cmd: &str, args: &[&str]) -> Option<String> {
    let out = ProcessCommand::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next().unwrap_or("ok").trim().to_string();
    Some(if line.is_empty() { "ok".into() } else { line })
}

pub(crate) fn cmd_doctor() {
    println!("Native View Engine — Environment Doctor\n");
    let tools: &[(&str, &[&str])] = &[
        ("rustc", &["--version"]),
        ("cargo", &["--version"]),
        ("kache", &["--version"]),
        ("clang++", &["--version"]),
        ("cmake", &["--version"]),
        ("ninja", &["--version"]),
        ("ccache", &["--version"]),
        ("ld64.lld", &["--version"]),
        ("xcodebuild", &["-version"]),
        ("swift", &["--version"]),
        ("flutter", &["--version"]),
        ("adb", &["version"]),
        ("android", &["--version"]),
        ("wasm-bindgen", &["--version"]),
    ];

    for (name, args) in tools {
        match probe_tool(name, args) {
            Some(ver) => println!("  [OK]   {name:<14} {ver}"),
            None => println!("  [MISS] {name:<14} not found in PATH"),
        }
    }

    if let Ok(out) = ProcessCommand::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
    {
        let targets: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        println!(
            "\n  Installed Rust targets ({}): {}",
            targets.len(),
            targets.join(", ")
        );
    }

    print!("{}", format_tier3_doctor_section("nightly", &SystemProbe));

    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env_lookup = |k: &str| env::var(k).ok();
    let cargo_cfg = user_cargo_config_path_with(&env_lookup);
    let user_kache_cfg = resolve_global_kache_config_path();
    let rustc_ver = probe_tool("rustc", &["--version"]);
    let kache_ver = probe_tool("kache", &["--version"]);
    print!(
        "{}",
        format_doctor_cache_section(
            &cwd,
            cargo_cfg.as_deref(),
            Some(&user_kache_cfg),
            rustc_ver.as_deref(),
            kache_ver.as_deref(),
            &env_lookup,
        )
    );

    match std::env::var("RN_REACT_COMMON_DIR") {
        Ok(raw) if !raw.trim().is_empty() => {
            let rn_path = PathBuf::from(raw.trim());
            if rn_path.exists() {
                println!("  [OK]   RN Common      {} (layout-yoga RN Yoga, camera JSI)", rn_path.display());
            } else {
                println!(
                    "  [WARN] RN Common      RN_REACT_COMMON_DIR does not exist: {}",
                    rn_path.display()
                );
            }
        }
        _ => {
            println!(
                "  [WARN] RN Common      RN_REACT_COMMON_DIR not set (optional: layout-yoga RN Yoga, camera JSI)"
            );
        }
    }
}

pub(crate) fn format_doctor_cache_section(
    cwd: &Path,
    cargo_config_path: Option<&Path>,
    user_kache_config_path: Option<&Path>,
    rustc_version: Option<&str>,
    kache_version: Option<&str>,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mut out = String::from("\n  Toolchain & Remote Cache (kache / OCI & S3 CDN):\n");
    for line in format_cache_doctor_lines(
        cwd,
        cargo_config_path,
        user_kache_config_path,
        rustc_version,
        kache_version,
        env_lookup,
    ) {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn probe_tool_detects_present_and_missing_binaries() {
        assert!(probe_tool("rustc", &["--version"]).is_some());
        assert!(probe_tool("__definitely_missing_nv_binary__", &["--version"]).is_none());
        assert!(probe_tool("rustc", &["--definitely-invalid-flag-xyz"]).is_none());
    }

    #[test]
    fn doctor_cache_section_reports_toolchain_mismatch_remote_and_rustflags() {
        let tmp = env::temp_dir().join(format!(
            "nv-doctor-cache-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.100.1\"\n",
        )
        .unwrap();
        let cargo_cfg = tmp.join("config.toml");
        fs::write(
            &cargo_cfg,
            "[target.aarch64-apple-darwin]\nrustflags = [\"-C\", \"linker=/opt/custom/bin/ld\"]\n",
        )
        .unwrap();

        let section = format_doctor_cache_section(
            &tmp,
            Some(&cargo_cfg),
            None,
            Some("rustc 1.96.0 (0000000 2026-08-01)"),
            Some("kache 2.5.0"),
            &|k| match k {
                "KACHE_S3_BUCKET" => Some("nv-cdn".into()),
                "KACHE_S3_ENDPOINT" => Some("https://cdn.example.test".into()),
                "KACHE_REMOTE_READONLY" => Some("1".into()),
                _ => None,
            },
        );
        assert!(section.contains("[WARN] Toolchain      expected 1.100.1"), "{section}");
        assert!(section.contains("[OK]   Remote Cache   bucket=nv-cdn"), "{section}");
        assert!(section.contains("[WARN] Cargo Flags") && section.contains("/opt/custom/bin/ld"), "{section}");
        let _ = fs::remove_dir_all(&tmp);
    }
}
