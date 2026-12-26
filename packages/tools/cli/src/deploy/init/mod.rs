//! Reusable multi-OS GitHub Actions release workflow generator (`nv deploy init`).
//!
//! Scaffolds `.github/workflows/release.yml` calling `nv package` + `nv release` + `nv deploy`
//! tailored to the selected platforms and deployment channels, with pinned `nv` CLI bootstrap,
//! required platform packaging tools, non-colliding per-platform `dist-<platform>` artifact
//! downloads (`merge-multiple: false`), monotonic `--sequence "${GITHUB_RUN_NUMBER:-1}"`,
//! unified `dist/publish` staging, complete GitHub Secrets documentation, and zero shell
//! expression injection from untrusted workflow inputs or git refs.

mod steps;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::DeployChannel;

use steps::{write_nv_cli_bootstrap, write_platform_signing_setup, write_platform_toolchain_setup};

/// Default relative path written by `nv deploy init`.
pub(crate) const DEFAULT_WORKFLOW_REL_PATH: &str = ".github/workflows/release.yml";

/// Canonical set of supported packaging platforms for workflow generation.
pub(crate) const ALL_WORKFLOW_PLATFORMS: &[&str] =
    &["macos", "windows", "linux", "android", "ios", "web"];

/// Options customizing `.github/workflows/release.yml` generation (`nv deploy init`).
#[derive(Debug, Clone, Default)]
pub(crate) struct DeployInitOptions {
    /// Target platforms to package (empty defaults to all 6 platforms).
    pub platforms: Vec<String>,
    /// Deployment channels to run (empty defaults to `[DeployChannel::Github]`).
    pub channels: Vec<DeployChannel>,
    /// Overwrite an existing workflow file when `true`.
    pub force: bool,
    /// Optional human-readable app name shown in the workflow title.
    pub app_name: Option<String>,
    /// Optional custom output path (defaults to `<project_root>/.github/workflows/release.yml`).
    pub output_path: Option<PathBuf>,
}

fn normalize_platforms(raw: &[String]) -> Result<Vec<&'static str>, String> {
    if raw.is_empty() {
        return Ok(ALL_WORKFLOW_PLATFORMS.to_vec());
    }
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let trimmed = item.trim();
        let canonical = ALL_WORKFLOW_PLATFORMS
            .iter()
            .copied()
            .find(|p| p.eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| {
                format!(
                    "unsupported platform '{item}' for `nv deploy init` (expected one of: {})",
                    ALL_WORKFLOW_PLATFORMS.join(", ")
                )
            })?;
        if !out.contains(&canonical) {
            out.push(canonical);
        }
    }
    Ok(out)
}

fn normalize_channels(raw: &[DeployChannel]) -> Vec<DeployChannel> {
    if raw.is_empty() {
        return vec![DeployChannel::Github];
    }
    let mut out = Vec::with_capacity(raw.len());
    for &ch in raw {
        if !out.contains(&ch) {
            out.push(ch);
        }
    }
    out
}

/// Sanitizes an arbitrary application name for safe single-line YAML header emission, stripping
/// control characters/newlines and double-quoting whenever YAML-significant tokens appear.
fn format_yaml_workflow_name(raw_app_name: Option<&str>) -> String {
    let cleaned: String = raw_app_name
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    let title = if cleaned.is_empty() {
        "Release".to_owned()
    } else {
        format!("Release {cleaned}")
    };

    let needs_quoting = title.chars().any(|c| {
        matches!(
            c,
            ':' | '#' | '"' | '\'' | '{' | '}' | '[' | ']' | ',' | '&' | '*' | '!' | '|' | '>'
                | '%' | '@' | '`' | '\\'
        )
    });
    if needs_quoting {
        let escaped = title.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        title
    }
}

fn required_secrets_doc(
    platforms: &[&str],
    channels: &[DeployChannel],
) -> Vec<(&'static str, &'static str)> {
    let has_native_desktop =
        platforms.iter().any(|p| matches!(*p, "macos" | "windows" | "linux"));
    let signing_key_desc = if has_native_desktop {
        "Ed25519 PKCS#8 private key (PEM or base64) used by `nv release sign` & `nv release manifest`"
    } else {
        "Ed25519 PKCS#8 private key (PEM or base64) used by `nv release sign`"
    };
    let mut docs: Vec<(&'static str, &'static str)> =
        vec![("NV_RELEASE_SIGNING_KEY", signing_key_desc)];

    if platforms.contains(&"macos") || platforms.contains(&"ios") {
        docs.push((
            "NV_APPLE_CERT_P12_BASE64",
            "Base64-encoded Apple Developer ID / Distribution .p12 signing certificate",
        ));
        docs.push(("NV_APPLE_CERT_PASSWORD", "Password for the Apple .p12 signing certificate"));
        docs.push((
            "NV_SIGN_APPLE_IDENTITY",
            "Apple codesign identity (e.g. `Developer ID Application: ...` or `Apple Distribution: ...`)",
        ));
        docs.push(("NV_SIGN_APPLE_TEAM_ID", "Apple Developer 10-character Team ID"));
    }
    if platforms.contains(&"windows") {
        docs.push((
            "NV_WINDOWS_PFX_BASE64",
            "Base64-encoded Windows Authenticode .pfx signing certificate (decoded to `NV_SIGN_WINDOWS_PFX`)",
        ));
        docs.push((
            "NV_SIGN_WINDOWS_PFX_PASS",
            "Password for the Windows Authenticode .pfx certificate",
        ));
    }
    if platforms.contains(&"android") {
        docs.push((
            "NV_ANDROID_KEYSTORE_BASE64",
            "Base64-encoded Android release upload keystore (decoded to `NV_SIGN_ANDROID_KEYSTORE`)",
        ));
        docs.push(("NV_SIGN_ANDROID_KEY_ALIAS", "Android release signing key alias"));
        docs.push(("NV_SIGN_ANDROID_STORE_PASS", "Android release keystore password"));
        docs.push(("NV_SIGN_ANDROID_KEY_PASS", "Android release signing key password"));
    }

    if channels.contains(&DeployChannel::Github) {
        docs.push((
            "GITHUB_TOKEN",
            "Automatically provided by GitHub Actions (requires `contents: write` permission)",
        ));
    }
    if channels.contains(&DeployChannel::S3) {
        docs.push(("NV_S3_BUCKET", "Target S3 / Cloudflare R2 bucket name"));
        docs.push(("NV_S3_ENDPOINT", "S3-compatible endpoint URL (e.g. R2 or MinIO endpoint)"));
        docs.push(("NV_S3_REGION", "S3 region (e.g. `us-east-1` or `auto` for Cloudflare R2)"));
        docs.push(("NV_S3_ACCESS_KEY_ID", "S3 / R2 Access Key ID"));
        docs.push(("NV_S3_SECRET_ACCESS_KEY", "S3 / R2 Secret Access Key"));
    }
    if channels.contains(&DeployChannel::Apple) {
        docs.push((
            "NV_ASC_KEY_P8_BASE64",
            "Base64-encoded App Store Connect API .p8 private key",
        ));
        docs.push(("NV_ASC_KEY_ID", "App Store Connect API Key ID"));
        docs.push(("NV_ASC_ISSUER_ID", "App Store Connect API Issuer UUID"));
    }
    if channels.contains(&DeployChannel::GooglePlay) {
        docs.push((
            "NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON",
            "Google Play service account JSON (raw or base64-encoded)",
        ));
    }
    if channels.contains(&DeployChannel::MicrosoftStore) {
        docs.push(("NV_MS_STORE_TENANT_ID", "Microsoft Entra ID tenant UUID"));
        docs.push(("NV_MS_STORE_CLIENT_ID", "Microsoft Entra ID application client ID"));
        docs.push(("NV_MS_STORE_CLIENT_SECRET", "Microsoft Entra ID client secret"));
        docs.push(("NV_MS_STORE_APP_ID", "Microsoft Partner Center Store application ID"));
    }

    docs
}

fn runner_for_platform(platform: &str) -> &'static str {
    match platform {
        "macos" | "ios" => "macos-15",
        "windows" => "windows-latest",
        _ => "ubuntu-latest",
    }
}

/// Renders a production-ready multi-OS `.github/workflows/release.yml` document.
pub(crate) fn render_release_workflow(opts: &DeployInitOptions) -> Result<String, String> {
    let platforms = normalize_platforms(&opts.platforms)?;
    let channels = normalize_channels(&opts.channels);
    let secrets_doc = required_secrets_doc(&platforms, &channels);
    let workflow_name = format_yaml_workflow_name(opts.app_name.as_deref());

    let mut out = String::with_capacity(6144);
    let _ = writeln!(out, "# Generated by `nv deploy init` (Native View Engine).");
    let _ = writeln!(out, "#");
    let _ = writeln!(out, "# Platforms: {}", platforms.join(", "));
    let _ = writeln!(
        out,
        "# Channels:  {}",
        channels.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", ")
    );
    let _ = writeln!(out, "#");
    let _ = writeln!(out, "# Required GitHub Repository Secrets:");
    for (name, desc) in &secrets_doc {
        let _ = writeln!(out, "#   - {name}: {desc}");
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "name: {workflow_name}");
    let _ = writeln!(out);
    let _ = writeln!(out, "on:");
    let _ = writeln!(out, "  push:");
    let _ = writeln!(out, "    tags:");
    let _ = writeln!(out, "      - \"v*.*.*\"");
    let _ = writeln!(out, "  workflow_dispatch:");
    let _ = writeln!(out, "    inputs:");
    let _ = writeln!(out, "      version:");
    let _ = writeln!(out, "        description: \"Release version override (without leading v)\"");
    let _ = writeln!(out, "        type: string");
    let _ = writeln!(out, "        required: false");
    let _ = writeln!(out, "      dry_run:");
    let _ = writeln!(out, "        description: \"Plan deployment without publishing (--dry-run)\"");
    let _ = writeln!(out, "        type: boolean");
    let _ = writeln!(out, "        default: false");
    let _ = writeln!(out);

    let _ = writeln!(out, "permissions:");
    let _ = writeln!(out, "  contents: write");
    let _ = writeln!(out);

    let _ = writeln!(out, "concurrency:");
    let _ = writeln!(out, "  group: release-${{{{ github.ref }}}}");
    let _ = writeln!(out, "  cancel-in-progress: false");
    let _ = writeln!(out);

    let _ = writeln!(out, "jobs:");

    let mut package_job_ids = Vec::with_capacity(platforms.len());
    for &platform in &platforms {
        let job_id = format!("package-{platform}");
        let runner = runner_for_platform(platform);
        package_job_ids.push(job_id.clone());

        let _ = writeln!(out, "  {job_id}:");
        let _ = writeln!(out, "    name: Package ({platform})");
        let _ = writeln!(out, "    runs-on: {runner}");
        let _ = writeln!(out, "    steps:");
        let _ = writeln!(out, "      - name: Checkout repository");
        let _ = writeln!(out, "        uses: actions/checkout@v4");
        let _ = writeln!(out, "      - name: Install Rust toolchain");
        let _ = writeln!(out, "        uses: dtolnay/rust-toolchain@stable");
        write_platform_toolchain_setup(&mut out, platform);
        write_nv_cli_bootstrap(&mut out);
        write_platform_signing_setup(&mut out, platform);
        let _ = writeln!(out, "      - name: Package {platform} artifacts");
        let _ = writeln!(out, "        shell: bash");
        if matches!(platform, "macos" | "ios" | "windows" | "android") {
            let _ = writeln!(out, "        env:");
            match platform {
                "macos" | "ios" => {
                    let _ = writeln!(
                        out,
                        "          NV_SIGN_APPLE_IDENTITY: ${{{{ secrets.NV_SIGN_APPLE_IDENTITY }}}}"
                    );
                    let _ = writeln!(
                        out,
                        "          NV_SIGN_APPLE_TEAM_ID: ${{{{ secrets.NV_SIGN_APPLE_TEAM_ID }}}}"
                    );
                }
                "windows" => {
                    let _ = writeln!(
                        out,
                        "          NV_SIGN_WINDOWS_PFX_PASS: ${{{{ secrets.NV_SIGN_WINDOWS_PFX_PASS }}}}"
                    );
                }
                "android" => {
                    let _ = writeln!(
                        out,
                        "          NV_SIGN_ANDROID_KEY_ALIAS: ${{{{ secrets.NV_SIGN_ANDROID_KEY_ALIAS }}}}"
                    );
                    let _ = writeln!(
                        out,
                        "          NV_SIGN_ANDROID_STORE_PASS: ${{{{ secrets.NV_SIGN_ANDROID_STORE_PASS }}}}"
                    );
                    let _ = writeln!(
                        out,
                        "          NV_SIGN_ANDROID_KEY_PASS: ${{{{ secrets.NV_SIGN_ANDROID_KEY_PASS }}}}"
                    );
                }
                _ => {}
            }
        }
        let _ = writeln!(
            out,
            "        run: nv package --target {platform} --release --out dist/{platform}"
        );
        let _ = writeln!(out, "      - name: Upload {platform} artifacts");
        let _ = writeln!(out, "        uses: actions/upload-artifact@v4");
        let _ = writeln!(out, "        with:");
        let _ = writeln!(out, "          name: dist-{platform}");
        let _ = writeln!(out, "          path: dist/{platform}");
        let _ = writeln!(out, "          if-no-files-found: error");
        let _ = writeln!(out);
    }

    let deploy_runner = if channels.contains(&DeployChannel::Apple) {
        "macos-15"
    } else {
        "ubuntu-latest"
    };
    let needs_list = package_job_ids.join(", ");
    let artifact_flags = platforms
        .iter()
        .map(|p| format!("--artifacts dist/{p}"))
        .collect::<Vec<_>>()
        .join(" ");
    let platform_loop_list = platforms.join(" ");

    let _ = writeln!(out, "  release-and-deploy:");
    let _ = writeln!(out, "    name: Release & Deploy");
    let _ = writeln!(out, "    needs: [{needs_list}]");
    let _ = writeln!(out, "    runs-on: {deploy_runner}");
    let _ = writeln!(out, "    steps:");
    let _ = writeln!(out, "      - name: Checkout repository");
    let _ = writeln!(out, "        uses: actions/checkout@v4");
    let _ = writeln!(out, "      - name: Install Rust toolchain");
    let _ = writeln!(out, "        uses: dtolnay/rust-toolchain@stable");
    write_nv_cli_bootstrap(&mut out);
    let _ = writeln!(out, "      - name: Download packaged artifacts");
    let _ = writeln!(out, "        uses: actions/download-artifact@v4");
    let _ = writeln!(out, "        with:");
    let _ = writeln!(out, "          pattern: dist-*");
    let _ = writeln!(out, "          path: dist-raw");
    let _ = writeln!(out, "          merge-multiple: false");
    let _ = writeln!(out, "      - name: Stage per-platform directories and publish staging dir");
    let _ = writeln!(out, "        shell: bash");
    let _ = writeln!(out, "        run: |");
    let _ = writeln!(out, "          set -euo pipefail");
    let _ = writeln!(out, "          mkdir -p dist dist/publish");
    let _ = writeln!(out, "          for p in {platform_loop_list}; do");
    let _ = writeln!(out, "            mv \"dist-raw/dist-$p\" \"dist/$p\"");
    let _ = writeln!(out, "            if [ -d \"dist/$p/pwa\" ]; then");
    let _ = writeln!(out, "              while IFS= read -r -d '' f; do");
    let _ = writeln!(out, "                rel=\"${{f#dist/$p/}}\"");
    let _ = writeln!(out, "                if [ -e \"dist/publish/$rel\" ]; then");
    let _ = writeln!(
        out,
        "                  echo \"error: duplicate artifact filename '$rel' while staging dist/$p\" >&2"
    );
    let _ = writeln!(out, "                  exit 1");
    let _ = writeln!(out, "                fi");
    let _ = writeln!(out, "                mkdir -p \"$(dirname \"dist/publish/$rel\")\"");
    let _ = writeln!(out, "                cp -p \"$f\" \"dist/publish/$rel\"");
    let _ = writeln!(out, "              done < <(find \"dist/$p/pwa\" -type f -print0)");
    let _ = writeln!(out, "            fi");
    let _ = writeln!(out, "            while IFS= read -r -d '' f; do");
    let _ = writeln!(out, "              base=\"$(basename \"$f\")\"");
    let _ = writeln!(out, "              if [ -e \"dist/publish/$base\" ]; then");
    let _ = writeln!(
        out,
        "                echo \"error: duplicate artifact filename '$base' while staging dist/$p\" >&2"
    );
    let _ = writeln!(out, "                exit 1");
    let _ = writeln!(out, "              fi");
    let _ = writeln!(out, "              cp -p \"$f\" \"dist/publish/$base\"");
    let _ = writeln!(
        out,
        "            done < <(find \"dist/$p\" -type f ! -name 'package-artifacts.json' ! -name 'nv-build-inventory.json' ! -path '*.app/*' ! -path '*.xcarchive/*' ! -path '*/pwa/*' -print0)"
    );
    let _ = writeln!(out, "          done");

    if channels.contains(&DeployChannel::Apple) {
        let _ = writeln!(out, "      - name: Decode App Store Connect API key");
        let _ = writeln!(out, "        shell: bash");
        let _ = writeln!(out, "        env:");
        let _ = writeln!(
            out,
            "          NV_ASC_KEY_P8_BASE64: ${{{{ secrets.NV_ASC_KEY_P8_BASE64 }}}}"
        );
        let _ = writeln!(out, "          NV_ASC_KEY_ID: ${{{{ secrets.NV_ASC_KEY_ID }}}}");
        let _ = writeln!(out, "        run: |");
        let _ = writeln!(out, "          set -euo pipefail");
        let _ = writeln!(out, "          umask 077");
        let _ = writeln!(out, "          key_path=\"$RUNNER_TEMP/AuthKey_${{NV_ASC_KEY_ID}}.p8\"");
        let _ = writeln!(
            out,
            "          printf '%s' \"$NV_ASC_KEY_P8_BASE64\" | base64 --decode > \"$key_path\""
        );
        let _ = writeln!(out, "          chmod 0600 \"$key_path\"");
        let _ = writeln!(out, "          echo \"NV_ASC_KEY_PATH=$key_path\" >> \"$GITHUB_ENV\"");
    }

    let has_native_updater_platform = platforms
        .iter()
        .any(|p| matches!(*p, "macos" | "windows" | "linux"));

    let _ = writeln!(out, "      - name: Sign release artifacts and generate feeds");
    let _ = writeln!(out, "        shell: bash");
    let _ = writeln!(out, "        env:");
    let _ = writeln!(
        out,
        "          NV_RELEASE_SIGNING_KEY: ${{{{ secrets.NV_RELEASE_SIGNING_KEY }}}}"
    );
    if has_native_updater_platform {
        let _ = writeln!(out, "          INPUT_VERSION: ${{{{ inputs.version }}}}");
        let _ = writeln!(out, "          GITHUB_REF_NAME: ${{{{ github.ref_name }}}}");
        let _ = writeln!(out, "          GITHUB_RUN_NUMBER: ${{{{ github.run_number }}}}");
    }
    let _ = writeln!(out, "        run: |");
    let _ = writeln!(out, "          set -euo pipefail");
    let _ = writeln!(out, "          nv release sign --dir dist/publish");
    if has_native_updater_platform {
        let sw_flag = if platforms.contains(&"web") {
            " --sw-manifest dist/web/pwa"
        } else {
            ""
        };
        let _ = writeln!(out, "          VERSION=\"${{INPUT_VERSION:-$GITHUB_REF_NAME}}\"");
        let _ = writeln!(out, "          VERSION=\"${{VERSION#v}}\"");
        let _ = writeln!(
            out,
            "          nv release manifest {artifact_flags}{sw_flag} --version \"$VERSION\" --sequence \"${{GITHUB_RUN_NUMBER:-1}}\" --out-dir dist/publish"
        );
    }

    let _ = writeln!(out, "      - name: Deploy to configured channels");
    let _ = writeln!(out, "        shell: bash");
    let _ = writeln!(out, "        env:");
    let _ = writeln!(out, "          INPUT_VERSION: ${{{{ inputs.version }}}}");
    let _ = writeln!(out, "          GITHUB_REF_NAME: ${{{{ github.ref_name }}}}");
    let _ = writeln!(out, "          INPUT_DRY_RUN: ${{{{ inputs.dry_run }}}}");
    if channels.contains(&DeployChannel::Github) {
        let _ = writeln!(out, "          GITHUB_TOKEN: ${{{{ secrets.GITHUB_TOKEN }}}}");
    }
    if channels.contains(&DeployChannel::S3) {
        let _ = writeln!(out, "          NV_S3_BUCKET: ${{{{ secrets.NV_S3_BUCKET }}}}");
        let _ = writeln!(out, "          NV_S3_ENDPOINT: ${{{{ secrets.NV_S3_ENDPOINT }}}}");
        let _ = writeln!(out, "          NV_S3_REGION: ${{{{ secrets.NV_S3_REGION }}}}");
        let _ = writeln!(
            out,
            "          NV_S3_ACCESS_KEY_ID: ${{{{ secrets.NV_S3_ACCESS_KEY_ID }}}}"
        );
        let _ = writeln!(
            out,
            "          NV_S3_SECRET_ACCESS_KEY: ${{{{ secrets.NV_S3_SECRET_ACCESS_KEY }}}}"
        );
    }
    if channels.contains(&DeployChannel::Apple) {
        let _ = writeln!(out, "          NV_ASC_KEY_ID: ${{{{ secrets.NV_ASC_KEY_ID }}}}");
        let _ = writeln!(out, "          NV_ASC_ISSUER_ID: ${{{{ secrets.NV_ASC_ISSUER_ID }}}}");
    }
    if channels.contains(&DeployChannel::GooglePlay) {
        let _ = writeln!(
            out,
            "          NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON: ${{{{ secrets.NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON }}}}"
        );
    }
    if channels.contains(&DeployChannel::MicrosoftStore) {
        let _ = writeln!(
            out,
            "          NV_MS_STORE_TENANT_ID: ${{{{ secrets.NV_MS_STORE_TENANT_ID }}}}"
        );
        let _ = writeln!(
            out,
            "          NV_MS_STORE_CLIENT_ID: ${{{{ secrets.NV_MS_STORE_CLIENT_ID }}}}"
        );
        let _ = writeln!(
            out,
            "          NV_MS_STORE_CLIENT_SECRET: ${{{{ secrets.NV_MS_STORE_CLIENT_SECRET }}}}"
        );
        let _ = writeln!(out, "          NV_MS_STORE_APP_ID: ${{{{ secrets.NV_MS_STORE_APP_ID }}}}");
    }

    let _ = writeln!(out, "        run: |");
    let _ = writeln!(out, "          set -euo pipefail");
    let _ = writeln!(out, "          VERSION=\"${{INPUT_VERSION:-$GITHUB_REF_NAME}}\"");
    let _ = writeln!(out, "          VERSION=\"${{VERSION#v}}\"");
    let _ = writeln!(out, "          EXTRA_ARGS=()");
    let _ = writeln!(out, "          if [ \"${{INPUT_DRY_RUN:-}}\" = \"true\" ]; then");
    let _ = writeln!(out, "            EXTRA_ARGS+=(--dry-run)");
    let _ = writeln!(out, "          fi");
    for ch in &channels {
        let _ = writeln!(
            out,
            "          nv deploy {} --artifacts dist/publish --version \"$VERSION\" \"${{EXTRA_ARGS[@]}}\"",
            ch.as_str()
        );
    }

    Ok(out)
}

/// Writes the rendered `.github/workflows/release.yml` into `project_root` (refusing to overwrite
/// an existing file unless `opts.force` is `true`).
pub(crate) fn write_release_workflow(
    project_root: &Path,
    opts: &DeployInitOptions,
) -> Result<PathBuf, String> {
    let dest = match opts.output_path.as_deref() {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => project_root.join(p),
        None => project_root.join(DEFAULT_WORKFLOW_REL_PATH),
    };
    if dest.exists() && !opts.force {
        return Err(format!(
            "workflow file already exists at '{}' (pass --force to overwrite)",
            dest.display()
        ));
    }
    let rendered = render_release_workflow(opts)?;
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(&dest, rendered.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", dest.display()))?;
    Ok(dest)
}
