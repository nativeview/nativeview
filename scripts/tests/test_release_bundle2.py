"""Unit tests for Greenfield Release Bundle 2 workflow and scripts."""

from __future__ import annotations

import http.server
import io
import json
import os
import re
import subprocess
import tarfile
import tempfile
import threading
import time
import unittest
from pathlib import Path

try:
    import yaml  # type: ignore[import-untyped]
except ModuleNotFoundError:  # pragma: no cover
    yaml = None

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
WORKFLOW_PATH = REPO_ROOT / ".github" / "workflows" / "release.yml"
SCRIPTS_DIR = REPO_ROOT / "scripts"
CHECK_VERSIONS = SCRIPTS_DIR / "check-release-versions.py"
PUBLISH_CRATES = SCRIPTS_DIR / "publish-crates.sh"
PUBLISH_NPM = SCRIPTS_DIR / "publish-npm.sh"
PUBLISH_PUB = SCRIPTS_DIR / "publish-pub.sh"
SMOKE_RELEASE = SCRIPTS_DIR / "smoke-release.sh"
SELF_TEST = Path(__file__).resolve()

BUNDLE2_FILES: tuple[Path, ...] = (
    WORKFLOW_PATH,
    CHECK_VERSIONS,
    PUBLISH_CRATES,
    PUBLISH_NPM,
    PUBLISH_PUB,
    SMOKE_RELEASE,
    SELF_TEST,
)


def _load_workflow() -> dict | None:
    if yaml is None:
        return None
    with WORKFLOW_PATH.open("r", encoding="utf-8") as fh:
        data = yaml.safe_load(fh)
    assert isinstance(data, dict)
    # PyYAML parses unquoted `on:` as boolean True in YAML 1.1.
    if True in data and "on" not in data:
        data["on"] = data.pop(True)
    return data


def _extract_run_blocks_stdlib(wf_text: str) -> list[str]:
    """Pure-stdlib extractor for YAML `run:` script bodies (works even without PyYAML)."""
    blocks: list[str] = []
    lines = wf_text.splitlines()
    idx = 0
    while idx < len(lines):
        m = re.match(r"^(\s*)run:\s*(.*)$", lines[idx])
        if not m:
            idx += 1
            continue
        indent = len(m.group(1))
        rest = m.group(2).strip()
        if rest in ("|", "|-", "|+", ">", ">-", ">+"):
            idx += 1
            body: list[str] = []
            while idx < len(lines):
                line = lines[idx]
                if line.strip() == "":
                    body.append("")
                    idx += 1
                    continue
                cur_indent = len(line) - len(line.lstrip(" "))
                if cur_indent <= indent:
                    break
                body.append(line)
                idx += 1
            blocks.append("\n".join(body))
        else:
            blocks.append(rest)
            idx += 1
    return blocks


def _needs_set(job: dict) -> set[str]:
    needs = job.get("needs", [])
    if isinstance(needs, str):
        return {needs}
    return set(needs)


def _build_legacy_boundary_regexes() -> tuple[re.Pattern[str], re.Pattern[str], re.Pattern[str]]:
    """Construct boundary-aware matchers for the retired 3-letter prefix without spelling it."""
    low = "".join(("n", "v", "e"))
    title = low.capitalize()
    upper = low.upper()
    # Matches exact lowercase, TitleCase, or ALL-CAPS at identifier/word boundaries,
    # avoiding ordinary English words (convert, inverse, envelope, convention, inventory, etc.).
    pat_low = re.compile(rf"(?<![A-Za-z]){low}(?![a-z])")
    pat_title = re.compile(rf"(?<![A-Z]){title}(?![a-z])")
    pat_upper = re.compile(rf"(?<![A-Za-z]){upper}(?![A-Za-z])")
    return pat_low, pat_title, pat_upper


def _make_tgz(dest: Path, files: dict[str, str]) -> None:
    with tarfile.open(dest, "w:gz") as tf:
        for rel_path, content in files.items():
            raw = content.encode("utf-8")
            info = tarfile.TarInfo(name=rel_path)
            info.size = len(raw)
            tf.addfile(info, io.BytesIO(raw))


class ReleaseWorkflowSpecTest(unittest.TestCase):
    def setUp(self) -> None:
        self.wf_text = WORKFLOW_PATH.read_text(encoding="utf-8")
        self.wf = _load_workflow()
        self.jobs = self.wf["jobs"] if self.wf is not None else {}

    def test_stdlib_structural_workflow_invariants(self) -> None:
        # P2-3: Always runs even on stdlib-only Python without PyYAML.
        self.assertIn("permissions: {}", self.wf_text)
        self.assertIn("'v[0-9]*.[0-9]*.[0-9]*'", self.wf_text)
        # P2-2: Zero direct ${{ ... }} expressions inside any `run:` block.
        run_blocks = _extract_run_blocks_stdlib(self.wf_text)
        self.assertGreater(len(run_blocks), 10)
        for block in run_blocks:
            self.assertNotIn("${{", block, f"Direct GitHub expression found in run block:\n{block}")

        # P2-1: Concurrency group normalizes leading 'v' for both tag push and workflow_dispatch.
        self.assertRegex(self.wf_text, r"group:\s*release-\$\{\{.*startsWith\(inputs\.version,\s*'v'\)")

        # P0-1: build-sdk passes --artifacts-dir dist/prebuilt-inputs explicitly.
        self.assertIn("--artifacts-dir dist/prebuilt-inputs", self.wf_text)

        # P0-2: XCFramework SHA-256 extracted via awk '{print $1}' and validated as 64-hex.
        self.assertNotIn("tr -d '[:space:]' < dist/xcframework/NvRuntime.xcframework.zip.sha256", self.wf_text)
        self.assertEqual(
            self.wf_text.count("awk '{print $1}' < dist/xcframework/NvRuntime.xcframework.zip.sha256"),
            2,
        )

        # P0-3: staticlib builds use cargo rustc --crate-type staticlib; Windows fails on missing binaries.
        self.assertGreaterEqual(
            self.wf_text.count("cargo rustc --locked --release -p nativeview-runtime"),
            3,
        )
        self.assertIn('throw "Missing expected Windows runtime binary: $src"', self.wf_text)
        self.assertIn('throw "Missing expected Windows accessibility binary: $src"', self.wf_text)

        # P0-4: SHA256SUMS.txt generated outside release-assets/ then moved in and verified with -c.
        self.assertIn("! -name 'SHA256SUMS.txt'", self.wf_text)
        self.assertIn("mv SHA256SUMS.txt release-assets/SHA256SUMS.txt", self.wf_text)
        self.assertIn("sha256sum -c SHA256SUMS.txt", self.wf_text)

        # P0-5: Flutter SDK action + flutter pub get in Stage 1 and publish-pub.
        self.assertGreaterEqual(self.wf_text.count("uses: subosito/flutter-action@v2"), 2)
        self.assertGreaterEqual(self.wf_text.count("flutter pub get"), 2)

        # P0-6: workspace npm ci before publish-npm.sh in verify-and-codegen, build-npm-stage, publish-npm.
        self.assertGreaterEqual(self.wf_text.count("npm ci --no-audit --no-fund"), 3)

        # P1-1: live workflow_dispatch requires ref_type == tag.
        self.assertIn('REF_TYPE: ${{ github.ref_type }}', self.wf_text)
        self.assertIn('[ "$DRY_RUN" != "true" ] && [ "$REF_TYPE" != "tag" ]', self.wf_text)

        # P1-2: checksums-manifest renamed so pattern: release-* never pulls stale checksums.
        self.assertNotIn("name: release-checksums", self.wf_text)
        self.assertIn("name: checksums-manifest", self.wf_text)

        # P1-3: nv-skia-shell built with explicit GPU features per OS.
        self.assertIn("--features skia-metal", self.wf_text)
        for feat in ("skia-vulkan", "skia-d3d"):
            self.assertIn(f"skia_feature: {feat}", self.wf_text)

        # P1-4: Stage 1 uses --strict and --full.
        self.assertIn('scripts/check-release-versions.py --version "$VERSION" --strict', self.wf_text)
        self.assertNotIn("check-upstream-dioxus", self.wf_text)

        # P1-5: Maven probes all 6 critical coordinates and uses 35 min timeout + SKIP_MAVEN_UPLOAD guard.
        for coord in (
            "nativeview-host-java",
            "nativeview-android-runtime",
            "nativeview-backend-android",
            "nativeview-backend-compose",
            "nativeview-widgets-android",
            "nativeview-standard-android",
        ):
            self.assertGreaterEqual(self.wf_text.count(coord), 2, f"missing Maven probe for {coord}")
        self.assertIn("MAX_SECONDS=2100", self.wf_text)
        self.assertIn("SKIP_MAVEN_UPLOAD", self.wf_text)

        # P1-6: Swift mirror distinguishes ls-remote exit 2, checks tree hash, uses git push --atomic.
        self.assertIn('[ "$LS_RC" -ne 0 ] && [ "$LS_RC" -ne 2 ]', self.wf_text)
        self.assertIn('STAGED_TREE="$(git write-tree)"', self.wf_text)
        self.assertIn('REMOTE_TREE="$(git rev-parse "refs/tags/${VERSION}^{tree}")"', self.wf_text)
        self.assertIn('git push --atomic origin HEAD "refs/tags/${VERSION}"', self.wf_text)

        # P2-5: Redundant npm-stage artifact upload removed.
        self.assertNotIn("name: npm-stage", self.wf_text)

        # Stage 1 fetches workspace crates before offline guppy metadata in arch-invariants,
        # verifies nativeview-physics in Layer-0, forwards NV_CRATES_PACE_SECONDS,
        # and supports optional NPM_BOOTSTRAP_TOKEN fallback in publish-npm.
        self.assertIn("cargo fetch --locked", self.wf_text)
        self.assertIn("nativeview-physics", self.wf_text)
        self.assertIn("crates_pace_seconds:", self.wf_text)
        self.assertIn("NV_CRATES_PACE_SECONDS: ${{ inputs.crates_pace_seconds || '0' }}", self.wf_text)
        self.assertIn("NPM_BOOTSTRAP_TOKEN: ${{ secrets.NPM_BOOTSTRAP_TOKEN }}", self.wf_text)
        self.assertIn('export NODE_AUTH_TOKEN="$NPM_BOOTSTRAP_TOKEN"', self.wf_text)

    def test_triggers_use_valid_fnmatch_glob_and_workflow_dispatch(self) -> None:
        if self.wf is None:
            self.skipTest("PyYAML not installed")
        triggers = self.wf["on"]
        tags = triggers["push"]["tags"]
        self.assertEqual(tags, ["v[0-9]*.[0-9]*.[0-9]*"])
        for tag_glob in tags:
            self.assertNotIn("+", tag_glob, "GitHub Actions tag glob must use fnmatch, never regex '+'")

        dispatch_inputs = triggers["workflow_dispatch"]["inputs"]
        self.assertIn("version", dispatch_inputs)
        self.assertTrue(dispatch_inputs["version"].get("required"))
        self.assertIn("dry_run", dispatch_inputs)
        self.assertIs(dispatch_inputs["dry_run"].get("default"), True)
        self.assertIn("crates_pace_seconds", dispatch_inputs)
        self.assertEqual(str(dispatch_inputs["crates_pace_seconds"].get("default")), "0")

    def test_root_permissions_deny_all_and_oidc_strictly_isolated(self) -> None:
        if self.wf is None:
            self.skipTest("PyYAML not installed")
        self.assertEqual(self.wf.get("permissions"), {})

        expected_oidc_jobs = {
            "github-release",
            "publish-crates",
            "publish-pub",
            "publish-npm",
        }
        actual_oidc_jobs = {
            name
            for name, job in self.jobs.items()
            if isinstance(job.get("permissions"), dict)
            and job["permissions"].get("id-token") == "write"
        }
        self.assertEqual(actual_oidc_jobs, expected_oidc_jobs)

        # Verify github-release also grants attestations: write and contents: write
        gh_perms = self.jobs["github-release"]["permissions"]
        self.assertEqual(gh_perms.get("contents"), "write")
        self.assertEqual(gh_perms.get("attestations"), "write")

        # Every non-github-release job must only have contents: read
        for name, job in self.jobs.items():
            if name == "github-release":
                continue
            perms = job.get("permissions", {})
            self.assertEqual(perms.get("contents"), "read", f"job {name} must use contents: read")
            self.assertNotIn("attestations", perms, f"job {name} should not request attestations")

    def test_stage4_environment_and_ordering_gates(self) -> None:
        if self.wf is None:
            self.skipTest("PyYAML not installed")
        # P1-1: github-release AND all Stage 4 jobs must be gated on environment: release.
        self.assertEqual(
            self.jobs["github-release"].get("environment"),
            "release",
            "github-release must be gated on environment: release",
        )
        stage4_jobs = (
            "publish-crates",
            "publish-maven",
            "publish-swift-mirror",
            "publish-pub",
            "publish-npm",
            "publish-homebrew",
        )
        for name in stage4_jobs:
            self.assertIn(name, self.jobs)
            self.assertEqual(
                self.jobs[name].get("environment"),
                "release",
                f"{name} must be gated on environment: release",
            )

        # P1-2: Every actions/upload-artifact@v4 step must set overwrite: true.
        upload_steps = 0
        for job_name, job in self.jobs.items():
            for step in job.get("steps", []):
                uses = step.get("uses", "")
                if uses.startswith("actions/upload-artifact@"):
                    upload_steps += 1
                    self.assertIs(
                        step.get("with", {}).get("overwrite"),
                        True,
                        f"{job_name} step {step.get('name')!r} missing overwrite: true",
                    )
        self.assertGreaterEqual(upload_steps, 6)

        # publish-npm must wait for github-release AND publish-maven
        npm_needs = _needs_set(self.jobs["publish-npm"])
        self.assertTrue({"github-release", "publish-maven"}.issubset(npm_needs))

        # publish-homebrew must wait for ALL 5 other Stage 4 registry jobs + github-release
        brew_needs = _needs_set(self.jobs["publish-homebrew"])
        required_brew_needs = {
            "github-release",
            "publish-crates",
            "publish-maven",
            "publish-swift-mirror",
            "publish-pub",
            "publish-npm",
        }
        self.assertTrue(
            required_brew_needs.issubset(brew_needs),
            f"publish-homebrew missing needs: {required_brew_needs - brew_needs}",
        )

        # smoke-release must wait for all Stage 4 jobs
        smoke_needs = _needs_set(self.jobs["smoke-release"])
        self.assertTrue(set(stage4_jobs).issubset(smoke_needs))

    def test_stage1_preflight_checks_present(self) -> None:
        if self.wf is None:
            self.skipTest("PyYAML not installed")
        stage1_text = "\n".join(
            step.get("run", "") for step in self.jobs["verify-and-codegen"]["steps"]
        )
        self.assertIn("scripts/check-release-versions.py", stage1_text)
        self.assertIn("cargo xtask codegen abi --check", stage1_text)
        self.assertIn("cargo fetch --locked", stage1_text)
        self.assertIn("cargo package --locked -p", stage1_text)
        self.assertNotIn("--no-verify", stage1_text)
        for crate in (
            "nativeview-abi-macros",
            "nativeview-hash",
            "nativeview-i18n",
            "nativeview-module-build",
            "nativeview-physics",
            "nativeview-timer",
        ):
            self.assertIn(crate, stage1_text)
        self.assertIn("scripts/publish-npm.sh", stage1_text)
        self.assertIn("scripts/publish-pub.sh", stage1_text)
        self.assertIn("NV_CRATES_PACE_SECONDS", self.wf_text)

    def test_android_sdk_and_stage3_to_5_hardening(self) -> None:
        # 1. Broken android-actions/setup-android@v3 completely removed in favor of preinstalled SDK setup.
        self.assertNotIn("android-actions/setup-android", self.wf_text)
        self.assertGreaterEqual(
            self.wf_text.count('SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}}"'),
            2,
        )
        self.assertGreaterEqual(self.wf_text.count('echo "ANDROID_HOME=${SDK_ROOT}"'), 2)
        self.assertGreaterEqual(self.wf_text.count('echo "ANDROID_SDK_ROOT=${SDK_ROOT}"'), 2)
        self.assertGreaterEqual(self.wf_text.count('yes | "$SDKMANAGER" --licenses >/dev/null || true'), 2)
        self.assertIn("platforms;android-36", self.wf_text)
        self.assertIn("build-tools;36.0.0", self.wf_text)
        self.assertIn("cmake;3.22.1", self.wf_text)

        # 2. Android 4-ABI loop builds & bundles libnativeview_image.so with explicit SONAME.
        self.assertIn(
            'cargo rustc --locked --release -p nativeview-image --features c-api --target "$target" --lib --crate-type cdylib -- -C link-arg=-Wl,-soname,libnativeview_image.so',
            self.wf_text,
        )
        self.assertIn(
            '-DNV_IMAGE_CACHE_PREBUILT_LIB="${PWD}/target/${target}/release/libnativeview_image.so"',
            self.wf_text,
        )
        self.assertIn(
            'cp "target/${target}/release/libnativeview_image.so" "${STAGE}/jniLibs/${abi}/"',
            self.wf_text,
        )
        android_rt_gradle = (REPO_ROOT / "gradle/android-runtime/build.gradle.kts").read_text(encoding="utf-8")
        self.assertIn("libnv_android_shell.so", android_rt_gradle)
        self.assertIn("libnativeview_image.so", android_rt_gradle)

        # 3. publish-npm avoids setup-node registry-url OIDC conflict and strips _authToken when bootstrap is unset.
        self.assertNotIn("registry-url: 'https://registry.npmjs.org'", self.wf_text)
        self.assertIn("grep -v '_authToken'", self.wf_text)

        # 4. publish-maven auto-decodes base64 GPG_SIGNING_KEY and uses --no-parallel.
        self.assertIn("-----BEGIN PGP PRIVATE KEY BLOCK-----", self.wf_text)
        self.assertIn("base64 --decode", self.wf_text)
        self.assertIn("publishAndReleaseToMavenCentral --no-daemon --no-parallel", self.wf_text)

        # 5. publish-swift-mirror and publish-homebrew pin unborn HEAD to refs/heads/main.
        self.assertEqual(self.wf_text.count("git symbolic-ref HEAD refs/heads/main"), 2)

        # Zero deprecated actions/setup-java@v4 anywhere; all JDK steps use @v5.
        self.assertNotIn("actions/setup-java@v4", self.wf_text)
        self.assertEqual(self.wf_text.count("actions/setup-java@v5"), 3)

        if self.wf is not None:
            # Verify JDK 17 in build-runtimes and JDK 21 in publish-maven remain configured on setup-java@v5.
            rt_steps = self.jobs["build-runtimes"]["steps"]
            self.assertTrue(
                any(
                    s.get("uses") == "actions/setup-java@v5" and str(s.get("with", {}).get("java-version")) == "17"
                    for s in rt_steps
                )
            )
            maven_steps = self.jobs["publish-maven"]["steps"]
            self.assertTrue(
                any(
                    s.get("uses") == "actions/setup-java@v5" and str(s.get("with", {}).get("java-version")) == "21"
                    for s in maven_steps
                )
            )
            npm_steps = self.jobs["publish-npm"]["steps"]
            for s in npm_steps:
                if s.get("uses") == "actions/setup-node@v4":
                    self.assertNotIn("registry-url", s.get("with", {}))

    def test_stage2_runner_consolidation_abi_reuse_and_caching(self) -> None:
        # Stdlib-safe checks (always run even without PyYAML).
        self.assertIn("name: generated-abi", self.wf_text)
        self.assertIn("dist/generated-abi/generated-abi.tar.gz", self.wf_text)
        for sentinel in (
            "nv_abi.generated.h",
            "nv_runtime_abi.generated.h",
            "NvRuntimeAbi.java",
            "nv_wire_c11.generated.h",
        ):
            self.assertIn(sentinel, self.wf_text)
        self.assertIn("--skip-codegen", self.wf_text)
        self.assertIn("$PSNativeCommandUseErrorActionPreference = $true", self.wf_text)

        if self.wf is None:
            self.skipTest("PyYAML not installed")

        # 1. Stage 2 native matrix collapsed from 12 runners -> 5 runners (build-apple + 4 build-runtimes).
        self.assertNotIn("build-cli", self.jobs)
        self.assertNotIn("build-xcframework", self.jobs)
        self.assertIn("build-apple", self.jobs)
        self.assertIn("build-runtimes", self.jobs)

        apple_job = self.jobs["build-apple"]
        self.assertEqual(apple_job.get("runs-on"), "macos-15")
        apple_steps = apple_job["steps"]
        apple_run_text = "\n".join(s.get("run", "") for s in apple_steps)
        self.assertIn("scripts/build-xcframework.sh --out dist/xcframework", apple_run_text)
        self.assertNotIn("cargo rustc", apple_run_text, "build-apple must reuse libnv_runtime.a from build-xcframework.sh")
        self.assertIn("cargo build --locked --release -p nativeview-cli -p nativeview-runtime-cdylib --target", apple_run_text)
        self.assertIn("cargo build --locked --release -p nativeview-skia-shell --target \"$TARGET\" --features skia-metal", apple_run_text)
        self.assertNotIn("cargo xtask codegen abi", apple_run_text)

        apple_toolchain = next(s for s in apple_steps if s.get("uses") == "dtolnay/rust-toolchain@stable")
        apple_targets = {t.strip() for t in apple_toolchain["with"]["targets"].split(",")}
        self.assertEqual(
            apple_targets,
            {
                "aarch64-apple-ios",
                "aarch64-apple-ios-sim",
                "x86_64-apple-ios",
                "aarch64-apple-darwin",
                "x86_64-apple-darwin",
            },
        )
        apple_cache = next(s for s in apple_steps if s.get("uses") == "Swatinem/rust-cache@v2")
        self.assertEqual(apple_cache["with"].get("key"), "apple-all")

        apple_uploads = {
            s["with"]["name"]
            for s in apple_steps
            if s.get("uses", "").startswith("actions/upload-artifact@")
        }
        self.assertEqual(
            apple_uploads,
            {
                "release-xcframework",
                "release-cli-aarch64-apple-darwin",
                "release-cli-x86_64-apple-darwin",
                "cli-bin-aarch64-apple-darwin",
                "cli-bin-x86_64-apple-darwin",
                "release-runtimes-aarch64-apple-darwin",
                "release-runtimes-x86_64-apple-darwin",
            },
        )

        # 2. build-runtimes has exactly 4 targets (Linux x64, Linux arm64, Windows x64, Android 4-ABI).
        rt_matrix = self.jobs["build-runtimes"]["strategy"]["matrix"]["include"]
        self.assertEqual(
            [(e["target"], e["os"]) for e in rt_matrix],
            [
                ("x86_64-unknown-linux-gnu", "ubuntu-22.04"),
                ("aarch64-unknown-linux-gnu", "ubuntu-22.04-arm"),
                ("x86_64-pc-windows-msvc", "windows-latest"),
                ("android-all", "ubuntu-22.04"),
            ],
        )
        rt_steps = self.jobs["build-runtimes"]["steps"]
        rt_uploads = {
            s["with"]["name"]: s.get("if")
            for s in rt_steps
            if s.get("uses", "").startswith("actions/upload-artifact@")
        }
        self.assertIn("release-runtimes-${{ matrix.target }}", rt_uploads)
        self.assertIn("cli-bin-${{ matrix.target }}", rt_uploads)
        self.assertEqual(rt_uploads["cli-bin-${{ matrix.target }}"], "matrix.kind != 'android'")

        # 3. Stage 1 uploads generated-abi; Stages 2-4 unpack it without rerunning xtask codegen.
        stage1_uploads = {
            s["with"]["name"]
            for s in self.jobs["verify-and-codegen"]["steps"]
            if s.get("uses", "").startswith("actions/upload-artifact@")
        }
        self.assertIn("generated-abi", stage1_uploads)

        abi_consumers = (
            "build-apple",
            "build-runtimes",
            "build-sdk",
            "build-npm-stage",
            "publish-maven",
            "publish-swift-mirror",
            "publish-pub",
            "publish-npm",
        )
        for job_name in abi_consumers:
            steps = self.jobs[job_name]["steps"]
            self.assertTrue(
                any(
                    s.get("uses", "").startswith("actions/download-artifact@")
                    and s.get("with", {}).get("name") == "generated-abi"
                    for s in steps
                ),
                f"{job_name} must download generated-abi artifact",
            )
            run_text = "\n".join(s.get("run", "") for s in steps)
            self.assertIn("tar -xzf dist/generated-abi/generated-abi.tar.gz", run_text, job_name)
            self.assertNotIn("cargo xtask codegen abi", run_text, job_name)

        # Packaging/publish jobs that don't run cargo must not install Rust or rust-cache.
        rust_free_jobs = (
            "build-sdk",
            "build-npm-stage",
            "publish-maven",
            "publish-swift-mirror",
            "publish-pub",
            "publish-npm",
        )
        for job_name in rust_free_jobs:
            uses_list = [s.get("uses", "") for s in self.jobs[job_name]["steps"]]
            self.assertFalse(
                any(u.startswith("dtolnay/rust-toolchain") for u in uses_list),
                f"{job_name} should not install Rust toolchain",
            )
            self.assertFalse(
                any(u.startswith("Swatinem/rust-cache") for u in uses_list),
                f"{job_name} should not configure rust-cache",
            )

        sdk_run = "\n".join(s.get("run", "") for s in self.jobs["build-sdk"]["steps"])
        self.assertIn("scripts/package-sdk.sh --version \"$VERSION\" --out dist/sdk --artifacts-dir dist/prebuilt-inputs --skip-codegen", sdk_run)

        # 4. Every remaining Swatinem/rust-cache@v2 step sets cache-on-failure: true and branch/tag save-if.
        rust_cache_steps = 0
        expected_save_if = (
            "${{ github.ref == 'refs/heads/main' "
            "|| startsWith(github.ref, 'refs/tags/v') "
            "|| startsWith(github.ref, 'refs/heads/ci/') }}"
        )
        for job_name, job in self.jobs.items():
            for step in job.get("steps", []):
                if step.get("uses") == "Swatinem/rust-cache@v2":
                    rust_cache_steps += 1
                    with_cfg = step.get("with", {})
                    self.assertIs(with_cfg.get("cache-on-failure"), True, f"{job_name} missing cache-on-failure: true")
                    self.assertEqual(with_cfg.get("save-if"), expected_save_if, f"{job_name} save-if mismatch")
        self.assertEqual(rust_cache_steps, 4)

        # 5. Downstream needs graph reflects build-apple + build-runtimes consolidation.
        self.assertEqual(_needs_set(self.jobs["build-sdk"]), {"verify-and-codegen", "build-apple", "build-runtimes"})
        self.assertEqual(_needs_set(self.jobs["build-npm-stage"]), {"verify-and-codegen", "build-apple", "build-runtimes"})
        self.assertEqual(
            _needs_set(self.jobs["github-release"]),
            {"verify-and-codegen", "build-apple", "build-runtimes", "build-sdk", "build-npm-stage"},
        )
        self.assertEqual(
            _needs_set(self.jobs["publish-swift-mirror"]),
            {"verify-and-codegen", "github-release", "build-apple"},
        )
        self.assertEqual(
            _needs_set(self.jobs["publish-npm"]),
            {"verify-and-codegen", "github-release", "publish-maven", "build-apple", "build-runtimes"},
        )


class CheckReleaseVersionsTest(unittest.TestCase):
    def _create_synthetic_repo(self, root: Path, version: str) -> None:
        (root / "Cargo.toml").write_text(
            f'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "{version}"\n',
            encoding="utf-8",
        )
        npm_paths = (
            "packages/core/host-ts/package.json",
            "hosts/web-kit/package.json",
            "hosts/rn-kit/package.json",
            "hosts/nitro-ui-kit/package.json",
            "packages/tools/cli-npm/package.json",
            "packages/modules/app-scene/js/package.json",
            "packages/modules/camera/js/package.json",
            "packages/modules/clipboard/js/package.json",
            "packages/modules/haptics/js/package.json",
            "packages/modules/linking/js/package.json",
            "packages/modules/system-env/js/package.json",
        )
        for rel in npm_paths:
            p = root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(json.dumps({"name": "@nativeview/test", "version": version}), encoding="utf-8")

        gradle_props = root / "gradle/gradle.properties"
        gradle_props.parent.mkdir(parents=True, exist_ok=True)
        gradle_props.write_text(f"nativeviewVersion={version}\n", encoding="utf-8")

        pub_paths = (
            "packages/core/host-dart/pubspec.yaml",
            "packages/modules/media-fit/dart/pubspec.yaml",
            "packages/backends/flutter/pubspec.yaml",
            "packages/modules/camera/dart/pubspec.yaml",
            "packages/modules/charts/dart/pubspec.yaml",
            "packages/modules/clipboard/dart/pubspec.yaml",
            "packages/modules/date-text/dart/pubspec.yaml",
            "packages/modules/filesystem/dart/pubspec.yaml",
            "packages/modules/gauge/dart/pubspec.yaml",
            "packages/modules/haptics/dart/pubspec.yaml",
            "packages/modules/image/dart/pubspec.yaml",
            "packages/modules/linking/dart/pubspec.yaml",
            "packages/modules/progress/dart/pubspec.yaml",
            "packages/modules/secure-store/dart/pubspec.yaml",
            "packages/modules/svg/dart/pubspec.yaml",
            "packages/modules/system-env/dart/pubspec.yaml",
            "packages/modules/text-input/dart/pubspec.yaml",
            "packages/modules/toggle/dart/pubspec.yaml",
            "packages/modules/camera/flutter/pubspec.yaml",
            "packages/modules/charts/flutter/pubspec.yaml",
            "packages/modules/date-text/flutter/pubspec.yaml",
            "packages/modules/gauge/flutter/pubspec.yaml",
            "packages/modules/image/flutter/pubspec.yaml",
            "packages/modules/progress/flutter/pubspec.yaml",
            "packages/modules/svg/flutter/pubspec.yaml",
            "packages/modules/text-input/flutter/pubspec.yaml",
            "packages/modules/toggle/flutter/pubspec.yaml",
            "packages/tools/test-support/flutter/pubspec.yaml",
            "packages/packs/standard-flutter/pubspec.yaml",
        )
        for rel in pub_paths:
            p = root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(f"name: nativeview_test\nversion: {version}\n", encoding="utf-8")

        cam_pod = root / "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec"
        cam_pod.parent.mkdir(parents=True, exist_ok=True)
        cam_pod.write_text(f"Pod::Spec.new do |s|\n  s.version = '{version}'\nend\n", encoding="utf-8")

    def test_passes_on_matching_synthetic_fixture(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._create_synthetic_repo(root, "0.1.0-rc.1")
            res = subprocess.run(
                ["python3", str(CHECK_VERSIONS), "--version", "0.1.0-rc.1", "--repo-root", str(root), "--strict"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
            self.assertIn("PASSED", res.stdout)

    def test_catches_mismatches_with_diff_table(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._create_synthetic_repo(root, "0.1.0")
            # Introduce mismatches across npm, gradle, and pubspec
            (root / "hosts/web-kit/package.json").write_text(
                json.dumps({"name": "@nativeview/web", "version": "0.0.9"}), encoding="utf-8"
            )
            (root / "gradle/gradle.properties").write_text("nativeviewVersion=0.2.0\n", encoding="utf-8")
            (root / "packages/core/host-dart/pubspec.yaml").write_text(
                "name: nativeview_host\nversion: 0.1.1\n", encoding="utf-8"
            )
            (root / "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec").write_text(
                "Pod::Spec.new do |s|\n  s.version = '0.9.9'\nend\n", encoding="utf-8"
            )
            res = subprocess.run(
                ["python3", str(CHECK_VERSIONS), "--version", "0.1.0", "--repo-root", str(root)],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 1)
            self.assertIn("MISMATCH", res.stderr)
            self.assertIn("hosts/web-kit/package.json", res.stderr)
            self.assertIn("gradle/gradle.properties", res.stderr)
            self.assertIn("packages/core/host-dart/pubspec.yaml", res.stderr)
            self.assertIn("packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec", res.stderr)

    def test_rejects_invalid_semver(self) -> None:
        for bad in ("v0.1.0", "0.1", "01.2.3", "not-a-version"):
            res = subprocess.run(
                ["python3", str(CHECK_VERSIONS), "--version", bad],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 2, f"expected exit 2 for {bad!r}")

    def test_strict_mode_fails_on_missing_wave1_manifests(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text(
                '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.1.0"\n',
                encoding="utf-8",
            )
            res = subprocess.run(
                ["python3", str(CHECK_VERSIONS), "--version", "0.1.0", "--repo-root", str(root), "--strict"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 1)
            self.assertIn("MISSING", res.stderr)

    def test_validates_gradle_property_get_or_else_versions(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._create_synthetic_repo(root, "0.1.0")
            (root / "gradle/publish-settings.gradle.kts").write_text(
                'val wave1Artifacts = linkedMapOf(\n    "nativeview-svg-android" to "packages/modules/svg/android",\n)\n',
                encoding="utf-8",
            )
            (root / "gradle/publish-build.gradle.kts").write_text(
                'val nvVersion = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")\n',
                encoding="utf-8",
            )
            svg_gradle = root / "packages/modules/svg/android/build.gradle.kts"
            svg_gradle.parent.mkdir(parents=True, exist_ok=True)
            svg_gradle.write_text(
                'version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")\n',
                encoding="utf-8",
            )

            ok = subprocess.run(
                ["python3", str(CHECK_VERSIONS), "--version", "0.1.0", "--repo-root", str(root), "--strict"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr + ok.stdout)
            self.assertIn("packages/modules/svg/android/build.gradle.kts", ok.stdout)

            svg_gradle.write_text(
                'version = providers.gradleProperty("nativeviewVersion").getOrElse("0.0.9")\n',
                encoding="utf-8",
            )
            bad = subprocess.run(
                ["python3", str(CHECK_VERSIONS), "--version", "0.1.0", "--repo-root", str(root), "--strict"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(bad.returncode, 1)
            self.assertIn("packages/modules/svg/android/build.gradle.kts", bad.stderr)


class PublishCratesTopoSortTest(unittest.TestCase):
    def _run_topo(self, metadata: dict, version: str | None = None) -> subprocess.CompletedProcess[str]:
        cmd = ["bash", str(PUBLISH_CRATES), "--topo-sort-stdin"]
        if version is not None:
            cmd.extend(["--version", version])
        return subprocess.run(
            cmd,
            input=json.dumps(metadata),
            capture_output=True,
            text=True,
            check=False,
        )

    def test_diamond_dag_ignores_path_only_dev_deps_and_unpublished_crates(self) -> None:
        metadata = {
            "workspace_members": ["id-a", "id-b", "id-c", "id-d", "id-internal"],
            "packages": [
                {
                    "id": "id-a",
                    "name": "nativeview-a",
                    "version": "0.1.0",
                    "publish": None,
                    # Path-only dev-deps (stripped on publish) may cycle back to D or be unpublished
                    "dependencies": [
                        {"name": "nativeview-d", "kind": "dev", "req": "*"},
                        {"name": "nativeview-internal", "kind": "dev", "req": "*"},
                    ],
                },
                {
                    "id": "id-b",
                    "name": "nativeview-b",
                    "version": "0.1.0",
                    "publish": ["crates-io"],
                    "dependencies": [{"name": "nativeview-a", "kind": None}],
                },
                {
                    "id": "id-c",
                    "name": "nativeview-c",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [{"name": "nativeview-a", "kind": "build"}],
                },
                {
                    "id": "id-d",
                    "name": "nativeview-d",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [
                        {"name": "nativeview-b", "kind": None},
                        {"name": "nativeview-c", "kind": None},
                    ],
                },
                {
                    "id": "id-internal",
                    "name": "nativeview-internal",
                    "version": "0.1.0",
                    "publish": [],
                    "dependencies": [{"name": "nativeview-d", "kind": None}],
                },
            ],
        }
        res = self._run_topo(metadata, version="0.1.0")
        self.assertEqual(res.returncode, 0, res.stderr)
        layers = json.loads(res.stdout)
        self.assertEqual(
            layers,
            [
                ["nativeview-a"],
                ["nativeview-b", "nativeview-c"],
                ["nativeview-d"],
            ],
        )

    def test_versioned_dev_dep_is_published_first(self) -> None:
        # `nativeview-view-macros` dev-depends on `nativeview-engine = { version, path }`;
        # cargo keeps it in the published manifest, so engine must be on crates.io first.
        metadata = {
            "workspace_members": ["id-m", "id-e"],
            "packages": [
                {
                    "id": "id-m",
                    "name": "nativeview-m",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [{"name": "nativeview-e", "kind": "dev", "req": "^0.1.0"}],
                },
                {
                    "id": "id-e",
                    "name": "nativeview-e",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [],
                },
            ],
        }
        res = self._run_topo(metadata)
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertEqual(json.loads(res.stdout), [["nativeview-e"], ["nativeview-m"]])

    def test_versioned_dev_dep_on_unpublished_crate_fails(self) -> None:
        metadata = {
            "workspace_members": ["id-m", "id-internal"],
            "packages": [
                {
                    "id": "id-m",
                    "name": "nativeview-m",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [
                        {"name": "nativeview-internal", "kind": "dev", "req": "^0.1.0"}
                    ],
                },
                {
                    "id": "id-internal",
                    "name": "nativeview-internal",
                    "version": "0.1.0",
                    "publish": [],
                    "dependencies": [],
                },
            ],
        }
        res = self._run_topo(metadata)
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("nativeview-m --(dev)--> nativeview-internal", res.stderr)

    def test_detects_dependency_cycle(self) -> None:
        metadata = {
            "workspace_members": ["id-x", "id-y"],
            "packages": [
                {
                    "id": "id-x",
                    "name": "nativeview-x",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [{"name": "nativeview-y", "kind": None}],
                },
                {
                    "id": "id-y",
                    "name": "nativeview-y",
                    "version": "0.1.0",
                    "publish": None,
                    "dependencies": [{"name": "nativeview-x", "kind": None}],
                },
            ],
        }
        res = self._run_topo(metadata)
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("cycle", res.stderr.lower())

    def test_sparse_index_url_rules(self) -> None:
        cases = {
            "a": "https://index.crates.io/1/a",
            "ab": "https://index.crates.io/2/ab",
            "abc": "https://index.crates.io/3/a/abc",
            "nativeview": "https://index.crates.io/na/ti/nativeview",
        }
        for crate, expected in cases.items():
            res = subprocess.run(
                ["bash", str(PUBLISH_CRATES), "--sparse-url", crate],
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertEqual(res.stdout.strip(), expected)

    def test_oidc_token_refresh_honors_interval_and_bootstrap_override(self) -> None:
        # P1-7: Verify GitHub OIDC -> crates.io trusted_publishing/tokens exchange.
        requests_seen: list[tuple[str, str]] = []

        class MockHandler(http.server.BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                requests_seen.append(("GET", self.path))
                if self.headers.get("Authorization") != "bearer mock-actions-token":
                    self.send_response(403)
                    self.end_headers()
                    return
                body = json.dumps({"value": "mock-oidc-jwt"}).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)

            def do_POST(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                payload = json.loads(self.rfile.read(length).decode("utf-8"))
                requests_seen.append(("POST", self.path))
                if payload.get("jwt") != "mock-oidc-jwt":
                    self.send_response(400)
                    self.end_headers()
                    return
                body = json.dumps({"token": "fresh-crates-token"}).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, _format: str, *_args: object) -> None:
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), MockHandler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            base_env = {
                **os.environ,
                "ACTIONS_ID_TOKEN_REQUEST_URL": f"http://127.0.0.1:{port}/oidc?run=1",
                "ACTIONS_ID_TOKEN_REQUEST_TOKEN": "mock-actions-token",
                "NV_CRATES_OIDC_TOKEN_URL": f"http://127.0.0.1:{port}/api/v1/trusted_publishing/tokens",
                "NV_OIDC_REFRESH_SECONDS": "1200",
                "CARGO_REGISTRY_TOKEN": "old-token",
                "CRATES_IO_BOOTSTRAP_TOKEN": "",
            }
            # 1. Stale token (>= 1200s) must trigger refresh.
            stale_env = {**base_env, "NV_OIDC_MINTED_AT": str(int(time.time()) - 1300)}
            res = subprocess.run(
                ["bash", str(PUBLISH_CRATES), "--refresh-oidc-once"],
                capture_output=True, text=True, check=False, env=stale_env,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn("REFRESHED=true", res.stdout)
            self.assertNotIn("fresh-crates-token", res.stdout + res.stderr)
            self.assertIn(("GET", "/oidc?run=1&audience=crates.io"), requests_seen)
            self.assertIn(("POST", "/api/v1/trusted_publishing/tokens"), requests_seen)

            # 2. Fresh token (< 1200s) must NOT refresh.
            requests_seen.clear()
            fresh_env = {**base_env, "NV_OIDC_MINTED_AT": str(int(time.time()))}
            res2 = subprocess.run(
                ["bash", str(PUBLISH_CRATES), "--refresh-oidc-once"],
                capture_output=True, text=True, check=False, env=fresh_env,
            )
            self.assertEqual(res2.returncode, 0, res2.stderr)
            self.assertIn("REFRESHED=false", res2.stdout)
            self.assertEqual(requests_seen, [])

            # 3. Bootstrap token present must skip OIDC refresh even if stale.
            boot_env = {**stale_env, "CRATES_IO_BOOTSTRAP_TOKEN": "bootstrap-secret"}
            res3 = subprocess.run(
                ["bash", str(PUBLISH_CRATES), "--refresh-oidc-once"],
                capture_output=True, text=True, check=False, env=boot_env,
            )
            self.assertEqual(res3.returncode, 0, res3.stderr)
            self.assertIn("REFRESHED=false", res3.stdout)
            self.assertEqual(requests_seen, [])
        finally:
            server.shutdown()
            server.server_close()

    def test_pace_seconds_cli_parsing_and_behavior(self) -> None:
        # 1. Invalid CLI / env values must exit 2.
        for bad_args, extra_env in (
            (["--version", "0.1.0", "--pace-seconds", "-5"], {}),
            (["--version", "0.1.0", "--pace-seconds", "abc"], {}),
            (["--version", "0.1.0"], {"NV_CRATES_PACE_SECONDS": "not-an-int"}),
        ):
            res = subprocess.run(
                ["bash", str(PUBLISH_CRATES), *bad_args],
                capture_output=True,
                text=True,
                check=False,
                env={**os.environ, **extra_env},
            )
            self.assertEqual(res.returncode, 2, f"expected exit 2 for {bad_args} / {extra_env}")
            self.assertIn("pace-seconds", res.stderr)

        # 2. Verify runtime pacing behavior with mock cargo, curl, sleep, and local OIDC server.
        oidc_calls: list[tuple[str, str]] = []

        class OidcHandler(http.server.BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                oidc_calls.append(("GET", self.path))
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps({"value": "mock-jwt"}).encode("utf-8"))

            def do_POST(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                _ = self.rfile.read(length)
                oidc_calls.append(("POST", self.path))
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps({"token": "refreshed-token"}).encode("utf-8"))

            def log_message(self, _format: str, *_args: object) -> None:
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), OidcHandler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory() as tmp:
                tmp_path = Path(tmp)
                mock_bin = tmp_path / "bin"
                mock_bin.mkdir()
                events_log = tmp_path / "events.log"
                state_dir = tmp_path / "published"
                state_dir.mkdir()
                metadata_file = tmp_path / "meta.json"
                metadata_file.write_text(
                    json.dumps(
                        {
                            "workspace_members": ["id-a", "id-b", "id-r", "id-c"],
                            "packages": [
                                {
                                    "id": "id-a",
                                    "name": "nativeview-a",
                                    "version": "0.1.0",
                                    "publish": None,
                                    "dependencies": [],
                                },
                                {
                                    "id": "id-b",
                                    "name": "nativeview-b",
                                    "version": "0.1.0",
                                    "publish": None,
                                    "dependencies": [],
                                },
                                {
                                    "id": "id-r",
                                    "name": "nativeview-r",
                                    "version": "0.1.0",
                                    "publish": None,
                                    "dependencies": [],
                                },
                                {
                                    "id": "id-c",
                                    "name": "nativeview-c",
                                    "version": "0.1.0",
                                    "publish": None,
                                    "dependencies": [{"name": "nativeview-a", "kind": None}],
                                },
                            ],
                        }
                    ),
                    encoding="utf-8",
                )

                # Mock cargo: metadata, publish (race-skips nativeview-r), and package.
                cargo_mock = mock_bin / "cargo"
                cargo_mock.write_text(
                    f"""#!/usr/bin/env bash
set -euo pipefail
sub="${{1:-}}"
if [ "$sub" = "metadata" ]; then
  cat "{metadata_file}"
  exit 0
fi
if [ "$sub" = "package" ]; then
  if [ "${{2:-}}" = "--help" ]; then
    echo "--no-verify"
    exit 0
  fi
  echo "package $*" >> "{events_log}"
  exit 0
fi
if [ "$sub" = "publish" ]; then
  crate=""
  while [ $# -gt 0 ]; do
    if [ "$1" = "-p" ]; then crate="$2"; shift 2; continue; fi
    shift
  done
  if [ "$crate" = "nativeview-r" ]; then
    echo "error: crate version `0.1.0` already exists on crates.io index" >&2
    exit 101
  fi
  echo "publish $crate" >> "{events_log}"
  touch "{state_dir}/$crate"
  exit 0
fi
exit 0
""",
                    encoding="utf-8",
                )
                cargo_mock.chmod(0o755)

                # Mock curl: intercept index.crates.io, forward OIDC calls to real curl.
                real_curl = "/usr/bin/curl"
                curl_mock = mock_bin / "curl"
                curl_mock.write_text(
                    f"""#!/usr/bin/env bash
set -euo pipefail
url=""
for arg in "$@"; do
  case "$arg" in
    http://*|https://*) url="$arg" ;;
  esac
done
if [[ "$url" == https://index.crates.io/* ]]; then
  crate="${{url##*/}}"
  if [ -f "{state_dir}/$crate" ]; then
    printf '{{"name":"%s","vers":"0.1.0"}}\\n' "$crate"
  fi
  exit 0
fi
exec "{real_curl}" "$@"
""",
                    encoding="utf-8",
                )
                curl_mock.chmod(0o755)

                # Mock sleep: record duration and return immediately.
                sleep_mock = mock_bin / "sleep"
                sleep_mock.write_text(
                    f"""#!/usr/bin/env bash
echo "sleep $*" >> "{events_log}"
exit 0
""",
                    encoding="utf-8",
                )
                sleep_mock.chmod(0o755)

                # Pre-mark nativeview-b as already in crates.io sparse index.
                (state_dir / "nativeview-b").write_text("", encoding="utf-8")

                run_env = {
                    **os.environ,
                    "PATH": f"{mock_bin}:{os.environ.get('PATH', '')}",
                    "ACTIONS_ID_TOKEN_REQUEST_URL": f"http://127.0.0.1:{port}/oidc",
                    "ACTIONS_ID_TOKEN_REQUEST_TOKEN": "mock-actions-token",
                    "NV_CRATES_OIDC_TOKEN_URL": f"http://127.0.0.1:{port}/tokens",
                    "NV_OIDC_REFRESH_SECONDS": "0",
                    "NV_OIDC_MINTED_AT": str(int(time.time()) - 10),
                    "CARGO_REGISTRY_TOKEN": "initial-token",
                    "CRATES_IO_BOOTSTRAP_TOKEN": "",
                }

                # Live mode with --pace-seconds 17:
                # - nativeview-a published -> sleeps 17 and refreshes OIDC token
                # - nativeview-b skipped (sparse index) -> no sleep
                # - nativeview-r race-skipped (already exists) -> no sleep
                # - nativeview-c published (last crate in queue) -> no sleep
                res = subprocess.run(
                    ["bash", str(PUBLISH_CRATES), "--version", "0.1.0", "--pace-seconds", "17"],
                    capture_output=True,
                    text=True,
                    check=False,
                    env=run_env,
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                # Final layer (nativeview-c) must also wait for sparse-index visibility before returning.
                self.assertIn("[indexed] nativeview-c@0.1.0 is visible in crates.io sparse index.", res.stdout)
                events = events_log.read_text(encoding="utf-8").splitlines()
                self.assertEqual(
                    events,
                    [
                        "publish nativeview-a",
                        "sleep 17",
                        "publish nativeview-c",
                    ],
                )
                # OIDC refresh happened after sleeping (at least 3 refreshes: Layer 0, post-sleep, Layer 1).
                self.assertGreaterEqual(len([c for c in oidc_calls if c[0] == "POST"]), 3)

                # Env var NV_CRATES_PACE_SECONDS=23 works when CLI flag is omitted.
                events_log.unlink()
                (state_dir / "nativeview-a").unlink(missing_ok=True)
                (state_dir / "nativeview-c").unlink(missing_ok=True)
                res_env = subprocess.run(
                    ["bash", str(PUBLISH_CRATES), "--version", "0.1.0"],
                    capture_output=True,
                    text=True,
                    check=False,
                    env={**run_env, "NV_CRATES_PACE_SECONDS": "23"},
                )
                self.assertEqual(res_env.returncode, 0, res_env.stderr + res_env.stdout)
                self.assertEqual(
                    events_log.read_text(encoding="utf-8").splitlines(),
                    [
                        "publish nativeview-a",
                        "sleep 23",
                        "publish nativeview-c",
                    ],
                )

                # CLI --pace-seconds 0 overrides NV_CRATES_PACE_SECONDS=23 -> zero sleeps.
                events_log.unlink()
                (state_dir / "nativeview-a").unlink(missing_ok=True)
                (state_dir / "nativeview-c").unlink(missing_ok=True)
                res_override = subprocess.run(
                    ["bash", str(PUBLISH_CRATES), "--version", "0.1.0", "--pace-seconds", "0"],
                    capture_output=True,
                    text=True,
                    check=False,
                    env={**run_env, "NV_CRATES_PACE_SECONDS": "23"},
                )
                self.assertEqual(res_override.returncode, 0, res_override.stderr + res_override.stdout)
                self.assertEqual(
                    events_log.read_text(encoding="utf-8").splitlines(),
                    [
                        "publish nativeview-a",
                        "publish nativeview-c",
                    ],
                )

                # --dry-run skips all pacing sleeps even when --pace-seconds > 0.
                events_log.unlink()
                res_dry = subprocess.run(
                    ["bash", str(PUBLISH_CRATES), "--version", "0.1.0", "--dry-run", "--pace-seconds", "17"],
                    capture_output=True,
                    text=True,
                    check=False,
                    env=run_env,
                )
                self.assertEqual(res_dry.returncode, 0, res_dry.stderr + res_dry.stdout)
                dry_events = events_log.read_text(encoding="utf-8").splitlines()
                self.assertFalse(any(e.startswith("sleep ") for e in dry_events), dry_events)
        finally:
            server.shutdown()
            server.server_close()


class PublishersAndSmokeHelpersTest(unittest.TestCase):
    def test_npm_tarball_hygiene_rejects_relative_escapes_and_accepts_clean(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            clean_tgz = Path(tmp) / "clean.tgz"
            _make_tgz(
                clean_tgz,
                {
                    "package/package.json": json.dumps(
                        {
                            "name": "@nativeview/web",
                            "version": "0.1.0",
                            "exports": {".": "./dist/index.js"},
                        }
                    ),
                    "package/dist/index.js": "export * from '@nativeview/host';\n",
                },
            )
            ok = subprocess.run(
                ["bash", str(PUBLISH_NPM), "--verify-tarball", str(clean_tgz), "--version", "0.1.0"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)

            bad_tgz = Path(tmp) / "bad.tgz"
            _make_tgz(
                bad_tgz,
                {
                    "package/package.json": json.dumps(
                        {
                            "name": "@nativeview/web",
                            "version": "0.1.0",
                            "exports": {".": "./dist/index.js"},
                        }
                    ),
                    "package/dist/index.js": "export * from '../../../packages/core/host-ts/src/codecs.js';\n",
                },
            )
            bad = subprocess.run(
                ["bash", str(PUBLISH_NPM), "--verify-tarball", str(bad_tgz), "--version", "0.1.0"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(bad.returncode, 0)
            self.assertIn("../../", bad.stderr)

            # P0-6: Guarded nativeviewLocalDev block in .gradle is allowed; unguarded or else-branch is rejected.
            guarded_gradle_tgz = Path(tmp) / "guarded-gradle.tgz"
            _make_tgz(
                guarded_gradle_tgz,
                {
                    "package/package.json": json.dumps(
                        {
                            "name": "@nativeview/nitro-ui",
                            "version": "0.1.0",
                            "exports": {".": "./dist/index.js"},
                        }
                    ),
                    "package/dist/index.js": "export const ok = true;\n",
                    "package/android/build.gradle": (
                        'if (findProperty("nativeviewLocalDev")?.toString()?.toBoolean()) {\n'
                        '  def nvRepoRoot = new File(buildscript.sourceFile.parentFile, "../../..").canonicalFile\n'
                        '  android.sourceSets.main.java.srcDirs(new File(nvRepoRoot, "packages/core/host-java/src/main/java"))\n'
                        '} else {\n'
                        '  dependencies { api("io.github.nativeview:nativeview-host-java:0.1.0") }\n'
                        '}\n'
                    ),
                },
            )
            ok_gradle = subprocess.run(
                ["bash", str(PUBLISH_NPM), "--verify-tarball", str(guarded_gradle_tgz), "--version", "0.1.0"],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(ok_gradle.returncode, 0, ok_gradle.stderr)

            unguarded_gradle_tgz = Path(tmp) / "unguarded-gradle.tgz"
            _make_tgz(
                unguarded_gradle_tgz,
                {
                    "package/package.json": json.dumps(
                        {
                            "name": "@nativeview/nitro-ui",
                            "version": "0.1.0",
                            "exports": {".": "./dist/index.js"},
                        }
                    ),
                    "package/dist/index.js": "export const ok = true;\n",
                    "package/android/build.gradle": (
                        'def nvRepoRoot = new File(buildscript.sourceFile.parentFile, "../../..").canonicalFile\n'
                    ),
                },
            )
            bad_gradle = subprocess.run(
                ["bash", str(PUBLISH_NPM), "--verify-tarball", str(unguarded_gradle_tgz), "--version", "0.1.0"],
                capture_output=True, text=True, check=False,
            )
            self.assertNotEqual(bad_gradle.returncode, 0)
            self.assertIn("../../", bad_gradle.stderr)

            else_escape_tgz = Path(tmp) / "else-escape-gradle.tgz"
            _make_tgz(
                else_escape_tgz,
                {
                    "package/package.json": json.dumps(
                        {
                            "name": "@nativeview/nitro-ui",
                            "version": "0.1.0",
                            "exports": {".": "./dist/index.js"},
                        }
                    ),
                    "package/dist/index.js": "export const ok = true;\n",
                    "package/android/build.gradle": (
                        'if (findProperty("nativeviewLocalDev")?.toString()?.toBoolean()) {\n'
                        '  println("dev")\n'
                        '} else {\n'
                        '  def badRoot = new File(buildscript.sourceFile.parentFile, "../../..").canonicalFile\n'
                        '}\n'
                    ),
                },
            )
            bad_else = subprocess.run(
                ["bash", str(PUBLISH_NPM), "--verify-tarball", str(else_escape_tgz), "--version", "0.1.0"],
                capture_output=True, text=True, check=False,
            )
            self.assertNotEqual(bad_else.returncode, 0)
            self.assertIn("../../", bad_else.stderr)

    def test_npm_stamps_xcframework_sha_in_temp_staging_copy_only(self) -> None:
        # P0-1, P0-2 & P2-4: verify Package.swift / podspec checksum stamping + ios/nv-host staging
        # without mutating source tree, and verify tsc fallback uses `npx --yes -p typescript@5.8 tsc`.
        npm_script_text = PUBLISH_NPM.read_text(encoding="utf-8")
        self.assertIn("npx --yes -p typescript@5.8 tsc", npm_script_text)

        sha = "a1b2c3d4" * 8
        with tempfile.TemporaryDirectory() as tmp:
            mock_repo = Path(tmp) / "repo"
            for rel, body in (
                ("packages/backends/apple/NvUiKitSurfaceView.h", "#pragma once\n"),
                ("packages/backends/apple/NvAppleComponentViewBase.h", "#pragma once\n"),
                ("packages/backends/apple/Sources/NativeViewAppleCore/nv_apple_text_core.m", "// ok\n"),
                ("hosts/ios-shell/RCTNvComponentView.h", "#pragma once\n"),
                ("hosts/ios-shell/RCTNvComponentView.mm", "// ok\n"),
                ("packages/core/host-cxx/include/nv/host/api.h", "#pragma once\n"),
                ("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h", "#pragma once\n"),
                ("packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h", "#pragma once\n"),
                ("packages/core/host-swift/Sources/NativeViewHost/SceneReader.swift", "public enum SceneReader {}\n"),
                ("packages/modules/canvas/cxx/include/nv/canvas/excluded.h", "// L1 excluded\n"),
            ):
                f = mock_repo / rel
                f.parent.mkdir(parents=True, exist_ok=True)
                f.write_text(body, encoding="utf-8")

            nitro_src = Path(tmp) / "nitro-src"
            nitro_src.mkdir()
            orig_pkg_swift = (
                '// swift-tools-version: 6.0\n'
                '// Comment mentioning .binaryTarget(name: "NvRuntime", url:checksum:) must NOT match.\n'
                'var targets: [Target] = [\n'
                '  .binaryTarget(name: "NvRuntime", path: "ios/NvRuntime.xcframework"),\n'
                ']\n'
            )
            (nitro_src / "Package.swift").write_text(orig_pkg_swift, encoding="utf-8")
            nitro_dst = Path(tmp) / "nitro-staged"

            res = subprocess.run(
                [
                    "bash", str(PUBLISH_NPM),
                    "--version", "0.1.0",
                    "--repo-root", str(mock_repo),
                    "--xcframework-sha256", sha,
                    "--stage-package", f"@nativeview/nitro-ui:{nitro_src}:{nitro_dst}",
                ],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            # Working tree must remain untouched.
            self.assertEqual((nitro_src / "Package.swift").read_text(encoding="utf-8"), orig_pkg_swift)
            staged_swift = (nitro_dst / "Package.swift").read_text(encoding="utf-8")
            self.assertNotIn('path: "ios/NvRuntime.xcframework"', staged_swift)
            self.assertIn(
                'url: "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip"',
                staged_swift,
            )
            self.assertIn(f'checksum: "{sha}"', staged_swift)
            self.assertTrue((nitro_dst / "ios/nv-host/public-headers/RCTNvComponentView.h").is_file())
            self.assertTrue((nitro_dst / "ios/nv-host/host-swift/SceneReader.swift").is_file())
            self.assertFalse((nitro_dst / "ios/nv-host/include/nv/canvas/excluded.h").exists())

            # @nativeview/rn podspec checksum stamping + ios/nv-host staging.
            rn_src = Path(tmp) / "rn-src"
            rn_src.mkdir()
            orig_podspec = 'NV_XCFRAMEWORK_SHA256 = "<NV_XCFRAMEWORK_SHA256>"\n'
            (rn_src / "NativeViewReactNative.podspec").write_text(orig_podspec, encoding="utf-8")
            rn_dst = Path(tmp) / "rn-staged"
            res_rn = subprocess.run(
                [
                    "bash", str(PUBLISH_NPM),
                    "--version", "0.1.0",
                    "--repo-root", str(mock_repo),
                    "--xcframework-sha256", sha,
                    "--stage-package", f"@nativeview/rn:{rn_src}:{rn_dst}",
                ],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(res_rn.returncode, 0, res_rn.stderr)
            self.assertEqual(
                (rn_src / "NativeViewReactNative.podspec").read_text(encoding="utf-8"),
                orig_podspec,
            )
            self.assertEqual(
                (rn_dst / "NativeViewReactNative.podspec").read_text(encoding="utf-8"),
                f'NV_XCFRAMEWORK_SHA256 = "{sha}"\n',
            )
            self.assertTrue((rn_dst / "ios/nv-host/ios-shell/RCTNvComponentView.h").is_file())
            self.assertTrue((rn_dst / "ios/nv-host/include/nv/generated/nv_abi.generated.h").is_file())
            self.assertFalse((rn_dst / "ios/nv-host/include/nv/canvas/excluded.h").exists())

            # Malformed NV_XCFRAMEWORK_SHA256 (e.g. with trailing filename) must fail even in --dry-run.
            bad_sha = subprocess.run(
                [
                    "bash", str(PUBLISH_NPM),
                    "--version", "0.1.0",
                    "--dry-run",
                    "--repo-root", str(mock_repo),
                    "--xcframework-sha256", f"{sha}  NvRuntime.xcframework.zip",
                    "--stage-package", f"@nativeview/nitro-ui:{nitro_src}:{Path(tmp) / 'bad-dst'}",
                ],
                capture_output=True, text=True, check=False,
            )
            self.assertNotEqual(bad_sha.returncode, 0)
            self.assertIn("invalid NV_XCFRAMEWORK_SHA256", bad_sha.stderr)

            # Missing NV_XCFRAMEWORK_SHA256 must fail in live mode (no --dry-run).
            missing_live = subprocess.run(
                [
                    "bash", str(PUBLISH_NPM),
                    "--version", "0.1.0",
                    "--repo-root", str(mock_repo),
                    "--stage-package", f"@nativeview/nitro-ui:{nitro_src}:{Path(tmp) / 'missing-dst'}",
                ],
                capture_output=True, text=True, check=False,
                env={k: v for k, v in os.environ.items() if k != "NV_XCFRAMEWORK_SHA256"},
            )
            self.assertNotEqual(missing_live.returncode, 0)
            self.assertIn("NV_XCFRAMEWORK_SHA256", missing_live.stderr)

    def test_pub_tool_selection_and_29_wave1_packages(self) -> None:
        # P0-5: flutter pub publish for sdk: flutter packages vs dart pub publish for pure-Dart packages.
        with tempfile.TemporaryDirectory() as tmp:
            dart_pkg = Path(tmp) / "pure_dart"
            dart_pkg.mkdir()
            (dart_pkg / "pubspec.yaml").write_text(
                "name: nativeview_host\nversion: 0.1.0\nenvironment:\n  sdk: ^3.6.0\n",
                encoding="utf-8",
            )
            flutter_pkg = Path(tmp) / "flutter_pkg"
            flutter_pkg.mkdir()
            (flutter_pkg / "pubspec.yaml").write_text(
                "name: nativeview_image_flutter\nversion: 0.1.0\ndependencies:\n  flutter:\n    sdk: flutter\n",
                encoding="utf-8",
            )
            r_dart = subprocess.run(
                ["bash", str(PUBLISH_PUB), "--pub-tool", str(dart_pkg)],
                capture_output=True, text=True, check=True,
            )
            self.assertEqual(r_dart.stdout.strip(), "dart")
            r_flutter = subprocess.run(
                ["bash", str(PUBLISH_PUB), "--pub-tool", str(flutter_pkg)],
                capture_output=True, text=True, check=True,
            )
            self.assertEqual(r_flutter.stdout.strip(), "flutter")

        pub_text = PUBLISH_PUB.read_text(encoding="utf-8")
        self.assertIn("29 packages across 5 layers", pub_text)
        for pkg in (
            "nativeview_media_fit_dart",
            "nativeview_flutter_test_support",
            "nativeview_charts_dart",
            "nativeview_date_text_dart",
            "nativeview_gauge_dart",
            "nativeview_image_dart",
            "nativeview_progress_dart",
            "nativeview_text_input_dart",
            "nativeview_toggle_dart",
            "nativeview_charts_flutter",
            "nativeview_date_text_flutter",
            "nativeview_gauge_flutter",
            "nativeview_image_flutter",
            "nativeview_progress_flutter",
            "nativeview_text_input_flutter",
            "nativeview_toggle_flutter",
        ):
            self.assertIn(f'"{pkg}:', pub_text)

    def test_pubignore_validator_blocks_generated_ignores_outside_test(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            ok_dir = Path(tmp) / "ok_pkg"
            ok_dir.mkdir()
            (ok_dir / ".pubignore").write_text(
                "build/\n.dart_tool/\ntest/**/*.generated.dart\ntest/goldens/\n",
                encoding="utf-8",
            )
            ok = subprocess.run(
                ["bash", str(PUBLISH_PUB), "--check-pubignore", str(ok_dir)],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)

            bad_dir = Path(tmp) / "bad_pkg"
            bad_dir.mkdir()
            (bad_dir / ".pubignore").write_text("*.generated.*\nbuild/\n", encoding="utf-8")
            bad = subprocess.run(
                ["bash", str(PUBLISH_PUB), "--check-pubignore", str(bad_dir)],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(bad.returncode, 0)
            self.assertIn("*.generated.*", bad.stderr)

    def test_smoke_release_dry_run_covers_all_seven_channels(self) -> None:
        res = subprocess.run(
            ["bash", str(SMOKE_RELEASE), "--version", "0.1.0", "--channel", "all", "--dry-run"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        for ch in ("crates", "npm", "swift", "maven", "pub", "cmake", "homebrew"):
            self.assertIn(f"[channel: {ch}]", res.stdout)

        # P0-9 & P2-6: SceneReader class name, -DNV_RUNTIME_SKIP_CARGO=ON, and '*' strip in SHA256SUMS lookup.
        smoke_text = SMOKE_RELEASE.read_text(encoding="utf-8")
        self.assertIn("print(SceneReader);", smoke_text)
        self.assertNotIn("NvSceneReader", smoke_text)
        self.assertIn("-DNV_RUNTIME_SKIP_CARGO=ON", smoke_text)
        self.assertIn(r'sub(/^\*/, "", file)', smoke_text)

    def test_publish_scripts_wait_for_final_layer_visibility(self) -> None:
        crates_text = PUBLISH_CRATES.read_text(encoding="utf-8")
        self.assertNotIn('[ $(( idx + 1 )) -lt "$LAYER_COUNT" ]', crates_text)
        self.assertIn('wait_for_sparse_index "$crate" "$VERSION"', crates_text)

        npm_text = PUBLISH_NPM.read_text(encoding="utf-8")
        layer2_idx = npm_text.index("# Layer 2:")
        layer2_tail = npm_text[layer2_idx:]
        self.assertIn("wait_for_npm_visibility", layer2_tail)
        for pkg in ("@nativeview/cli", "@nativeview/rn", "@nativeview/nitro-ui"):
            self.assertIn(f'"{pkg}"', layer2_tail)

        pub_text = PUBLISH_PUB.read_text(encoding="utf-8")
        # CI must fail fast instead of blocking on an interactive login for a never-published package.
        self.assertIn('[ "${GITHUB_ACTIONS:-}" = "true" ] && ! pub_package_exists "$pkg_name"', pub_text)
        self.assertNotIn('[ "$layer_num" -lt 4 ]', pub_text)
        self.assertIn('wait_for_pub_visibility "$pkg_name" "$VERSION"', pub_text)


class ZeroLegacyPrefixTest(unittest.TestCase):
    def test_zero_legacy_prefix_across_all_bundle2_files(self) -> None:
        pat_low, pat_title, pat_upper = _build_legacy_boundary_regexes()
        violations: list[str] = []

        for path in BUNDLE2_FILES:
            rel = path.relative_to(REPO_ROOT).as_posix()
            for pat in (pat_low, pat_title, pat_upper):
                if pat.search(rel):
                    violations.append(f"path violation: {rel}")

            text = path.read_text(encoding="utf-8")
            for lineno, line in enumerate(text.splitlines(), 1):
                for pat in (pat_low, pat_title, pat_upper):
                    m = pat.search(line)
                    if m:
                        violations.append(f"{rel}:{lineno}: matched {m.group(0)!r} in {line.strip()!r}")

        self.assertEqual(violations, [], "Legacy prefix found:\n" + "\n".join(violations))


if __name__ == "__main__":
    unittest.main()
