//! Integration tests for `nv shader check` and `nv shader compile`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_cli::shader::{
    ShaderCheckArgs, ShaderCompileArgs, decode_shader_bundle_words, run_shader_check,
    run_shader_compile,
};
use nativeview_shader::{ShaderLanguage, ShaderSource};
use nativeview_store::{FlatResource, ValidatedWords};
use tempfile::TempDir;

const VALID_WGSL: &str = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uTint: vec4<f32>,
    uGain: f32,
    uMode: i32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let boost = select(0.0, 0.25, u.uMode == 2 && u.iScale == 1.0);
    let r = clamp(u.uTint.r * u.uGain + boost, 0.0, 1.0);
    let g = clamp(uv.x, 0.0, 1.0);
    let b = clamp(u.iTime * 0.5, 0.0, 1.0);
    return vec4<f32>(r, g, b, 1.0);
}
"#;

const WESL_PALETTE: &str = r#"
fn accent(uv: vec2<f32>) -> vec3<f32> {
    @if(warm_theme)
    return vec3<f32>(0.95, clamp(uv.x, 0.0, 1.0), 0.15);
    @if(!warm_theme)
    return vec3<f32>(0.15, clamp(uv.y, 0.0, 1.0), 0.95);
}
"#;

const WESL_ENTRY: &str = r#"
import package::utils::palette::accent;

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uExposure: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn render_card(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let rgb = clamp(accent(uv) * max(u.uExposure, 0.1) + vec3<f32>(0.0, 0.0, u.iTime * 0.01), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;

fn nv_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nv"))
}

#[test]
fn shader_check_single_file_wgsl_cli_and_json() {
    let dir = TempDir::new().expect("tempdir");
    let wgsl_path = dir.path().join("gradient.wgsl");
    fs::write(&wgsl_path, VALID_WGSL).expect("write wgsl");

    // Human-readable output via CLI binary.
    let out = nv_bin()
        .args(["shader", "check", wgsl_path.to_str().unwrap()])
        .output()
        .expect("run nv shader check");
    assert!(
        out.status.success(),
        "expected success, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    assert!(stdout.contains("entry_point:  fs_main"), "stdout:\n{stdout}");
    assert!(stdout.contains("dependencies: 1"), "stdout:\n{stdout}");
    assert!(stdout.contains("std140_size:  48 bytes"), "stdout:\n{stdout}");
    assert!(stdout.contains("iResolution"), "stdout:\n{stdout}");
    assert!(stdout.contains("uTint"), "stdout:\n{stdout}");
    assert!(stdout.contains("sksl"), "stdout:\n{stdout}");
    assert!(stdout.contains("spirv"), "stdout:\n{stdout}");
    assert!(stdout.contains("words)"), "stdout:\n{stdout}");
    assert!(stdout.contains("content_hash: 0x"), "stdout:\n{stdout}");

    // Machine-readable JSON output via CLI binary.
    let json_out = nv_bin()
        .args(["shader", "check", wgsl_path.to_str().unwrap(), "--json"])
        .output()
        .expect("run nv shader check --json");
    assert!(
        json_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&json_out.stdout).expect("valid JSON output");
    assert_eq!(parsed["entry_point"], "fs_main");
    assert_eq!(parsed["dependencies_count"], 1);
    assert_eq!(parsed["std140_size_bytes"], 48);
    assert_eq!(parsed["uses_resolution"], true);
    assert_eq!(parsed["uses_time"], true);
    assert_eq!(parsed["uses_scale"], true);
    assert_eq!(parsed["uniforms"].as_array().unwrap().len(), 6);
    assert_eq!(parsed["targets"].as_array().unwrap().len(), 6);
    assert!(
        parsed["content_hash"]
            .as_str()
            .unwrap()
            .starts_with("0x")
    );
}

#[test]
fn shader_check_multi_file_wesl_with_conditional_features() {
    let dir = TempDir::new().expect("tempdir");
    fs::create_dir_all(dir.path().join("utils")).expect("mkdir utils");
    fs::write(dir.path().join("utils").join("palette.wesl"), WESL_PALETTE).expect("write palette");
    let entry_path = dir.path().join("card.wesl");
    fs::write(&entry_path, WESL_ENTRY).expect("write card");

    let warm = run_shader_check(&ShaderCheckArgs {
        entry: entry_path.clone(),
        root: Some(dir.path().to_path_buf()),
        targets: "all".to_owned(),
        features: vec!["warm_theme=true".to_owned()],
        json: false,
    })
    .expect("warm wesl check");

    let cool = run_shader_check(&ShaderCheckArgs {
        entry: entry_path.clone(),
        root: Some(dir.path().to_path_buf()),
        targets: "all".to_owned(),
        features: vec!["warm_theme=false".to_owned()],
        json: false,
    })
    .expect("cool wesl check");

    assert_eq!(warm.entry_point, "render_card");
    assert_eq!(warm.dependencies_count, 2);
    assert_eq!(cool.dependencies_count, 2);
    assert_eq!(warm.targets.len(), 6);
    assert_ne!(
        warm.content_hash, cool.content_hash,
        "different @if feature flags must produce distinct ShaderSource content hashes"
    );
}

#[test]
fn shader_check_fails_cleanly_on_syntax_missing_import_and_storage_buffer() {
    let dir = TempDir::new().expect("tempdir");

    // 1. WGSL syntax error.
    let syntax_err = dir.path().join("bad_syntax.wgsl");
    fs::write(
        &syntax_err,
        "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0,,); }",
    )
    .expect("write bad_syntax");
    let out = nv_bin()
        .args(["shader", "check", syntax_err.to_str().unwrap()])
        .output()
        .expect("run bad_syntax");
    assert!(!out.status.success(), "syntax error must exit non-zero");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("error:"), "stderr: {stderr}");

    // 2. Missing WESL import.
    let missing_import = dir.path().join("missing_import.wesl");
    fs::write(
        &missing_import,
        r#"
import package::nonexistent::helper;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(helper(), 1.0);
}
"#,
    )
    .expect("write missing_import");
    let out = nv_bin()
        .args(["shader", "check", missing_import.to_str().unwrap()])
        .output()
        .expect("run missing_import");
    assert!(!out.status.success(), "missing import must exit non-zero");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("error:") && stderr.contains("WESL"),
        "stderr: {stderr}"
    );

    // 3. Unsupported storage buffer (NV fragment contract violation).
    let storage_err = dir.path().join("storage_buf.wgsl");
    fs::write(
        &storage_err,
        r#"
@group(0) @binding(0) var<storage, read> data: array<f32>;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(data[0], 0.0, 0.0, 1.0);
}
"#,
    )
    .expect("write storage_buf");
    let out = nv_bin()
        .args(["shader", "check", storage_err.to_str().unwrap()])
        .output()
        .expect("run storage_buf");
    assert!(!out.status.success(), "storage buffer must exit non-zero");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("error:") && stderr.contains("storage buffer"),
        "stderr: {stderr}"
    );
}

#[test]
fn shader_compile_emits_all_six_targets_bundle_and_depfile_and_roundtrips() {
    let dir = TempDir::new().expect("tempdir");
    let src_root = dir.path().join("shaders");
    fs::create_dir_all(src_root.join("utils")).expect("mkdir utils");
    let palette_path = src_root.join("utils").join("palette.wesl");
    let entry_path = src_root.join("card.wesl");
    fs::write(&palette_path, WESL_PALETTE).expect("write palette");
    fs::write(&entry_path, WESL_ENTRY).expect("write card");

    let out_dir = dir.path().join("dist").join("targets");
    let bundle_path = dir.path().join("dist").join("bundles").join("card.nvshader");
    let depfile_path = dir.path().join("dist").join("deps").join("card.d");

    let out = nv_bin()
        .args([
            "shader",
            "compile",
            entry_path.to_str().unwrap(),
            "--root",
            src_root.to_str().unwrap(),
            "--out-dir",
            out_dir.to_str().unwrap(),
            "--name",
            "hero_card",
            "--feature",
            "warm_theme=true",
            "--bundle",
            bundle_path.to_str().unwrap(),
            "--depfile",
            depfile_path.to_str().unwrap(),
        ])
        .output()
        .expect("run nv shader compile");
    assert!(
        out.status.success(),
        "expected compile success, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Verify all 6 target artifact files exist and are non-empty.
    let sksl_file = fs::read_to_string(out_dir.join("hero_card.sksl")).expect("read .sksl");
    let glsl_file =
        fs::read_to_string(out_dir.join("hero_card.frag.glsl")).expect("read .frag.glsl");
    let wgsl_file = fs::read_to_string(out_dir.join("hero_card.wgsl")).expect("read .wgsl");
    let metal_file = fs::read_to_string(out_dir.join("hero_card.metal")).expect("read .metal");
    let hlsl_file = fs::read_to_string(out_dir.join("hero_card.hlsl")).expect("read .hlsl");
    let spv_file = fs::read(out_dir.join("hero_card.spv")).expect("read .spv");
    assert!(!spv_file.is_empty() && spv_file.len().is_multiple_of(4));
    let (spv_chunks, _) = spv_file.as_chunks::<4>();
    let spv_words_from_file: Vec<u32> = spv_chunks
        .iter()
        .map(|&c| u32::from_le_bytes(c))
        .collect();

    // Decode .nvshader flat resource bundle via ShaderSource::validate + FlatResource::view.
    let bundle_bytes = fs::read(&bundle_path).expect("read .nvshader");
    let words = decode_shader_bundle_words(&bundle_bytes).expect("valid .nvshader words");
    assert!(ShaderSource::validate(&words));
    let validated = ValidatedWords::<ShaderSource>::try_new(&words).expect("validated words");
    let view = ShaderSource::view(validated);

    // Every single target in the bundle must match the emitted files byte-for-byte.
    assert_eq!(view.sksl(), Some(sksl_file.as_str()));
    assert_eq!(view.glsl_es300(), Some(glsl_file.as_str()));
    assert_eq!(view.wgsl(), Some(wgsl_file.as_str()));
    assert_eq!(view.msl(), Some(metal_file.as_str()));
    assert_eq!(view.hlsl(), Some(hlsl_file.as_str()));
    assert_eq!(view.spirv_words(), Some(spv_words_from_file.as_slice()));

    // Verify content hash in CLI stdout matches decoded ShaderSourceView::content_hash().
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    let expected_hash = format!("0x{:016x}", view.content_hash());
    assert!(
        stdout.contains(&expected_hash),
        "stdout missing content hash {expected_hash}:\n{stdout}"
    );

    // Verify Makefile depfile lists emitted targets and both resolved WESL files.
    let depfile = fs::read_to_string(&depfile_path).expect("read depfile");
    let canon_entry = fs::canonicalize(&entry_path).expect("canon entry");
    let canon_palette = fs::canonicalize(&palette_path).expect("canon palette");
    let (lhs, rhs) = depfile
        .split_once(": ")
        .expect("depfile target/dependency separator");
    assert!(lhs.contains("hero_card.sksl"), "depfile lhs: {lhs}");
    assert!(lhs.contains("card.nvshader"), "depfile lhs: {lhs}");
    let entry_str = canon_entry.display().to_string();
    let palette_str = canon_palette.display().to_string();
    let expected_entry = entry_str.strip_prefix(r"\\?\").unwrap_or(&entry_str);
    let expected_palette = palette_str.strip_prefix(r"\\?\").unwrap_or(&palette_str);
    assert!(
        rhs.contains(expected_entry),
        "depfile rhs missing entry `{expected_entry}`: {rhs}"
    );
    assert!(
        rhs.contains(expected_palette),
        "depfile rhs missing palette `{expected_palette}`: {rhs}"
    );
}

#[test]
fn shader_compile_target_subset_and_bundle_only_and_emit_bundle() {
    let dir = TempDir::new().expect("tempdir");
    let wgsl_path = dir.path().join("glow.wgsl");
    fs::write(&wgsl_path, VALID_WGSL).expect("write glow.wgsl");

    // 1. Target subset (`sksl,spirv`) + `--emit-bundle`.
    let sub_out = dir.path().join("subset");
    let report = run_shader_compile(&ShaderCompileArgs {
        entry: wgsl_path.clone(),
        out_dir: Some(sub_out.clone()),
        root: None,
        name: None,
        targets: "sksl,spirv".to_owned(),
        features: Vec::new(),
        bundle: None,
        emit_bundle: true,
        depfile: None,
    })
    .expect("subset compile");

    assert_eq!(report.emitted_files.len(), 2);
    assert!(sub_out.join("glow.sksl").is_file());
    assert!(sub_out.join("glow.spv").is_file());
    assert!(!sub_out.join("glow.frag.glsl").exists());
    assert!(!sub_out.join("glow.wgsl").exists());
    assert!(!sub_out.join("glow.metal").exists());
    assert!(!sub_out.join("glow.hlsl").exists());

    let emitted_bundle = sub_out.join("glow.nvshader");
    assert_eq!(report.bundle_path.as_deref(), Some(emitted_bundle.as_path()));
    let words = decode_shader_bundle_words(&fs::read(&emitted_bundle).unwrap()).unwrap();
    let view = ShaderSource::view(ValidatedWords::<ShaderSource>::try_new(&words).unwrap());
    assert!(view.has(ShaderLanguage::Sksl));
    assert!(view.has(ShaderLanguage::Spirv));
    assert!(!view.has(ShaderLanguage::GlslEs300));
    assert!(!view.has(ShaderLanguage::Wgsl));
    assert!(!view.has(ShaderLanguage::Msl));
    assert!(!view.has(ShaderLanguage::Hlsl));
    assert_eq!(view.content_hash(), report.check.content_hash_raw);

    // 2. `--bundle` without `--out-dir`.
    let standalone_bundle = dir.path().join("only.nvshader");
    let bundle_only = run_shader_compile(&ShaderCompileArgs {
        entry: wgsl_path.clone(),
        out_dir: None,
        root: None,
        name: None,
        targets: "all".to_owned(),
        features: Vec::new(),
        bundle: Some(standalone_bundle.clone()),
        emit_bundle: false,
        depfile: None,
    })
    .expect("bundle-only compile");
    assert!(bundle_only.emitted_files.is_empty());
    assert_eq!(bundle_only.bundle_path, Some(standalone_bundle.clone()));
    assert!(standalone_bundle.is_file());

    // 3. Neither `--out-dir` nor `--bundle` fails cleanly.
    let err = run_shader_compile(&ShaderCompileArgs {
        entry: wgsl_path,
        out_dir: None,
        root: None,
        name: None,
        targets: "all".to_owned(),
        features: Vec::new(),
        bundle: None,
        emit_bundle: false,
        depfile: None,
    })
    .expect_err("must require --out-dir or --bundle");
    assert!(err.contains("--out-dir") && err.contains("--bundle"));

    // 4. Relative entry under `--root` (entry path relative to root).
    let sub_root = dir.path().join("pkg_shaders");
    fs::create_dir_all(&sub_root).unwrap();
    fs::write(sub_root.join("rel.wgsl"), VALID_WGSL).unwrap();
    let rel_report = run_shader_check(&ShaderCheckArgs {
        entry: PathBuf::from("rel.wgsl"),
        root: Some(sub_root),
        targets: "wgsl".to_owned(),
        features: Vec::new(),
        json: false,
    })
    .expect("relative entry under --root");
    assert_eq!(rel_report.entry_point, "fs_main");
    assert_eq!(rel_report.targets.len(), 1);
    assert_eq!(rel_report.targets[0].language, "wgsl");
}

#[test]
fn shader_check_root_entry_precedence_wins_over_conflicting_cwd_file_and_dir() {
    let dir = TempDir::new().expect("tempdir");
    let cwd_dir = dir.path().join("cwd");
    let root_dir = dir.path().join("shaders_root");
    fs::create_dir_all(&cwd_dir).unwrap();
    fs::create_dir_all(&root_dir).unwrap();

    // Case 1: CWD has a directory with the exact same name as the relative shader under `--root`.
    fs::create_dir_all(cwd_dir.join("conflict_dir.wgsl")).unwrap();
    fs::write(root_dir.join("conflict_dir.wgsl"), VALID_WGSL).unwrap();
    let out_dir_conflict = nv_bin()
        .current_dir(&cwd_dir)
        .args([
            "shader",
            "check",
            "conflict_dir.wgsl",
            "--root",
            root_dir.to_str().unwrap(),
            "--targets",
            "wgsl",
        ])
        .output()
        .expect("run nv shader check with conflicting cwd dir");
    assert!(
        out_dir_conflict.status.success(),
        "expected `--root` shader to win over conflicting CWD dir, stderr: {}",
        String::from_utf8_lossy(&out_dir_conflict.stderr)
    );

    // Case 2: CWD has an invalid WGSL file with the same name while `--root` has the valid shader.
    fs::write(cwd_dir.join("conflict_file.wgsl"), "INVALID WGSL {{{{").unwrap();
    fs::write(root_dir.join("conflict_file.wgsl"), VALID_WGSL).unwrap();
    let out_file_conflict = nv_bin()
        .current_dir(&cwd_dir)
        .args([
            "shader",
            "check",
            "conflict_file.wgsl",
            "--root",
            root_dir.to_str().unwrap(),
            "--targets",
            "glsl_es300",
            "--json",
        ])
        .output()
        .expect("run nv shader check with conflicting cwd file");
    assert!(
        out_file_conflict.status.success(),
        "expected `--root` shader to win over conflicting CWD file, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&out_file_conflict.stdout),
        String::from_utf8_lossy(&out_file_conflict.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&out_file_conflict.stdout).expect("valid JSON output");
    assert_eq!(parsed["entry_point"], "fs_main");
    assert_eq!(parsed["targets"][0]["language"], "glsl-es300");
}

#[test]
fn shader_check_json_failure_emits_structured_json_error() {
    let dir = TempDir::new().expect("tempdir");
    let bad = dir.path().join("broken.wgsl");
    fs::write(&bad, "@fragment fn fs_main() -> @location(0) vec4<f32> { broken( }").unwrap();

    let out = nv_bin()
        .args(["shader", "check", bad.to_str().unwrap(), "--json"])
        .output()
        .expect("run nv shader check --json on invalid shader");
    assert!(
        !out.status.success(),
        "invalid shader must exit non-zero under --json"
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "expected structured JSON error on stdout, parse err: {e}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(parsed["ok"], serde_json::Value::Bool(false));
    let err_msg = parsed["error"].as_str().expect("error string field");
    assert!(!err_msg.is_empty(), "error message must be non-empty");
}
