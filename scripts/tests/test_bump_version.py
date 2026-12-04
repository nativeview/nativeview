"""Unit tests for scripts/bump-version.py."""

from __future__ import annotations

import importlib.util
import json
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPTS_DIR = REPO_ROOT / "scripts"
BUMP_VERSION = SCRIPTS_DIR / "bump-version.py"
CHECK_VERSIONS = SCRIPTS_DIR / "check-release-versions.py"
SELF_TEST = Path(__file__).resolve()


def _load_crv():
    spec = importlib.util.spec_from_file_location("_test_crv", CHECK_VERSIONS)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


_CRV = _load_crv()


def _build_legacy_boundary_regexes() -> tuple[re.Pattern[str], re.Pattern[str], re.Pattern[str]]:
    low = "".join(("n", "v", "e"))
    title = low.capitalize()
    upper = low.upper()
    return (
        re.compile(rf"(?<![A-Za-z]){low}(?![a-z])"),
        re.compile(rf"(?<![A-Z]){title}(?![a-z])"),
        re.compile(rf"(?<![A-Za-z]){upper}(?![A-Za-z])"),
    )


def _snapshot_tree(root: Path) -> dict[str, str]:
    snap: dict[str, str] = {}
    for p in sorted(root.rglob("*")):
        if p.is_file():
            snap[p.relative_to(root).as_posix()] = p.read_text(encoding="utf-8")
    return snap


def _create_full_synthetic_repo(root: Path, version: str) -> None:
    numeric = version.split("-", 1)[0]

    # 1. Cargo root & members
    (root / "Cargo.toml").write_text(
        f"""[workspace]
resolver = "2"
members = [
    "packages/core/hash",
    "packages/core/dioxus",
    "packages/tools/test-support",
]

[workspace.package]
version = "{version}"
edition = "2024"

[workspace.dependencies]
nativeview = {{ version = "{version}", path = "packages/nativeview" }}
nativeview-test-support = {{ path = "packages/tools/test-support" }}
nativeview-hash = {{ version = "{version}", path = "packages/core/hash" }}
nativeview-dioxus = {{ version = "{version}", path = "packages/core/dioxus", default-features = false }}
serde = "1.0.229"
""",
        encoding="utf-8",
    )

    for rel, body in (
        (
            "packages/core/hash/Cargo.toml",
            '[package]\nname = "nativeview-hash"\nversion.workspace = true\n',
        ),
        (
            "packages/core/dioxus/Cargo.toml",
            f"""[package]
name = "nativeview-dioxus"
version.workspace = true

[dependencies]
nativeview-hash = {{ version = "{version}", path = "../hash", default-features = false }}

[dev-dependencies]
nativeview-test-support = {{ path = "../../tools/test-support" }}
""",
        ),
        (
            "packages/tools/test-support/Cargo.toml",
            '[package]\nname = "nativeview-test-support"\nversion.workspace = true\npublish = false\n',
        ),
    ):
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(body, encoding="utf-8")

    # 2. Wave 1 npm manifests + kit constants
    for rel in _CRV.WAVE1_NPM_MANIFESTS:
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        obj: dict[str, object] = {"name": "@nativeview/test", "version": version}
        if rel == "packages/tools/cli-npm/package.json":
            obj["name"] = "@nativeview/cli"
            obj["optionalDependencies"] = {
                "@nativeview/cli-darwin-arm64": version,
                "@nativeview/cli-linux-x64": version,
            }
        elif rel != "packages/core/host-ts/package.json":
            obj["dependencies"] = {
                "@nativeview/host": version,
                "external-lib": "^1.2.3",
            }
        p.write_text(json.dumps(obj, indent=2) + "\n", encoding="utf-8")

    (root / "hosts/rn-kit/src").mkdir(parents=True, exist_ok=True)
    (root / "hosts/rn-kit/src/index.ts").write_text(
        f"export const NV_REACT_NATIVE_KIT_VERSION = '{version}';\n",
        encoding="utf-8",
    )
    (root / "hosts/nitro-ui-kit/src").mkdir(parents=True, exist_ok=True)
    (root / "hosts/nitro-ui-kit/src/index.ts").write_text(
        f"export const NV_NITRO_UI_KIT_VERSION = '{version}';\n",
        encoding="utf-8",
    )
    (root / "hosts/nitro-ui-kit/cpp").mkdir(parents=True, exist_ok=True)
    (root / "hosts/nitro-ui-kit/cpp/HybridNvRuntimeKit.hpp").write_text(
        f'struct HybridNvRuntimeKit {{\n  static std::string getKitVersion() {{\n    return "{version}";\n  }}\n}};\n',
        encoding="utf-8",
    )

    # 3. Gradle manifests
    (root / "gradle").mkdir(parents=True, exist_ok=True)
    (root / "gradle/gradle.properties").write_text(
        f"# Release version\nnativeviewVersion={version}\norg.gradle.parallel=true\n",
        encoding="utf-8",
    )
    (root / "gradle/publish-settings.gradle.kts").write_text(
        'val wave1Artifacts = linkedMapOf(\n    "nativeview-host-java" to "packages/core/host-java",\n    "nativeview-charts-android" to "packages/modules/charts/android",\n)\n',
        encoding="utf-8",
    )
    (root / "gradle/publish-build.gradle.kts").write_text(
        f'val nvVersion = providers.gradleProperty("nativeviewVersion").getOrElse("{version}")\n',
        encoding="utf-8",
    )
    for rel, content in (
        (
            "packages/core/host-java/build.gradle.kts",
            f'version = providers.gradleProperty("nativeviewVersion").getOrElse("{version}")\n',
        ),
        (
            "packages/modules/charts/android/build.gradle.kts",
            f'group = "io.github.nativeview"\nversion = "{version}"\n',
        ),
        (
            "hosts/rn-kit/android/build.gradle",
            f'dependencies {{\n  api("io.github.nativeview:nativeview-host-java:{version}")\n  api("io.github.nativeview:nativeview-backend-android:${{nvVersion}}")\n}}\n',
        ),
        (
            "hosts/nitro-ui-kit/android/build.gradle",
            f'dependencies {{\n  api("io.github.nativeview:nativeview-android-runtime:{version}")\n}}\n',
        ),
        (
            "packages/modules/camera/flutter/android/build.gradle",
            f'dependencies {{\n  implementation("io.github.nativeview:nativeview-camera-android:{version}")\n}}\n',
        ),
    ):
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")

    # 4. Podspecs
    for rel, content in (
        (
            "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec",
            f"Pod::Spec.new do |s|\n  s.name    = 'nativeview_camera_flutter'\n  s.version = '{version}'\nend\n",
        ),
        (
            "packages/modules/camera/apple/NativeViewCameraAppleCore.podspec",
            f"Pod::Spec.new do |s|\n  s.name    = 'NativeViewCameraAppleCore'\n  s.version = '{version}'\nend\n",
        ),
        (
            "hosts/rn-kit/NativeViewReactNative.podspec",
            'Pod::Spec.new do |s|\n  s.name    = "NativeViewReactNative"\n  s.version = package["version"]\nend\n',
        ),
    ):
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")

    # 5. CMakeLists.txt
    (root / "CMakeLists.txt").write_text(
        f'cmake_minimum_required(VERSION 3.24)\nset(_nv_project_version "{numeric}")\nproject(nativeview VERSION ${{_nv_project_version}} LANGUAGES C CXX)\n',
        encoding="utf-8",
    )

    # 6. Dart/Flutter Pub Workspace + all 29 Wave 1 pubspecs + 1 unpublished workspace member
    extra_pub = "packages/modules/blur/dart/pubspec.yaml"
    ws_dirs = [Path(rel).parent.as_posix() for rel in (*_CRV.WAVE1_PUB_MANIFESTS, extra_pub)]
    (root / "pubspec.yaml").write_text(
        "name: _nativeview_workspace\npublish_to: none\n\nenvironment:\n  sdk: ^3.6.0\n\nworkspace:\n"
        + "".join(f"  - {d}\n" for d in ws_dirs),
        encoding="utf-8",
    )
    for rel in (*_CRV.WAVE1_PUB_MANIFESTS, extra_pub):
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        pkg_name = "nativeview_" + rel.replace("/pubspec.yaml", "").replace("/", "_").replace("-", "_")
        body = (
            f"name: {pkg_name}\n"
            "description: >-\n"
            "  Built on nativeview_host: ^0.1.0 prose that must stay intact.\n"
            f"version: {version}\n"
            "resolution: workspace\n"
        )
        if rel != "packages/core/host-dart/pubspec.yaml":
            body += (
                "\ndependencies:\n"
                f"  nativeview_host: ^{version}\n"
                "  meta: ^1.15.0\n"
                "\ndev_dependencies:\n"
                f"  nativeview_flutter_test_support: ^{version}\n"
            )
        p.write_text(body, encoding="utf-8")


class BumpVersionTest(unittest.TestCase):
    def _run_bump(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["python3", str(BUMP_VERSION), *args],
            capture_output=True,
            text=True,
            check=False,
        )

    def _run_check(self, repo_root: Path, version: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [
                "python3",
                str(CHECK_VERSIONS),
                "--version",
                version,
                "--repo-root",
                str(repo_root),
                "--strict",
            ],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_rejects_invalid_semver_and_missing_repo_root(self) -> None:
        for bad in ("v0.1.0", "0.1", "01.2.3", "0.1.0+build.1", "not-a-version"):
            res = self._run_bump("--version", bad, "--dry-run")
            self.assertEqual(res.returncode, 2, f"expected exit 2 for {bad!r}: {res.stderr}")

        res_missing = self._run_bump("--version", "0.1.0", "--repo-root", "/nonexistent/nv/path")
        self.assertEqual(res_missing.returncode, 2)

    def test_synthetic_round_trip_with_strict_version_check(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _create_full_synthetic_repo(root, "0.1.0")
            initial_snapshot = _snapshot_tree(root)

            # Verify initial state passes both --check and strict check-release-versions.
            self.assertEqual(
                self._run_bump("--version", "0.1.0", "--repo-root", str(root), "--check").returncode,
                0,
            )
            self.assertEqual(self._run_check(root, "0.1.0").returncode, 0)

            for target_ver, expected_cmake in (
                ("0.1.0-rc.1", "0.1.0"),
                ("0.2.0", "0.2.0"),
                ("0.1.0", "0.1.0"),
            ):
                bump = self._run_bump("--version", target_ver, "--repo-root", str(root))
                self.assertEqual(bump.returncode, 0, f"bump to {target_ver} failed:\n{bump.stderr}\n{bump.stdout}")

                # Strict cross-ecosystem verification must pass.
                chk = self._run_check(root, target_ver)
                self.assertEqual(chk.returncode, 0, f"strict check failed for {target_ver}:\n{chk.stderr}\n{chk.stdout}")

                # --check must now succeed for target_ver.
                self.assertEqual(
                    self._run_bump("--version", target_ver, "--repo-root", str(root), "--check").returncode,
                    0,
                )

                # Cargo: publish=false dev-only crates must NEVER gain version = "...".
                root_cargo = (root / "Cargo.toml").read_text(encoding="utf-8")
                self.assertIn(f'version = "{target_ver}"', root_cargo)
                self.assertIn('nativeview-test-support = { path = "packages/tools/test-support" }', root_cargo)
                self.assertIn(f'nativeview-hash = {{ version = "{target_ver}", path = "packages/core/hash" }}', root_cargo)
                self.assertIn('serde = "1.0.229"', root_cargo)

                member_cargo = (root / "packages/core/dioxus/Cargo.toml").read_text(encoding="utf-8")
                self.assertIn(
                    f'nativeview-hash = {{ version = "{target_ver}", path = "../hash", default-features = false }}',
                    member_cargo,
                )
                self.assertIn('nativeview-test-support = { path = "../../tools/test-support" }', member_cargo)

                # npm: version & internal @nativeview/* pins updated, external untouched.
                cli_pkg = json.loads((root / "packages/tools/cli-npm/package.json").read_text(encoding="utf-8"))
                self.assertEqual(cli_pkg["version"], target_ver)
                self.assertEqual(cli_pkg["optionalDependencies"]["@nativeview/cli-darwin-arm64"], target_ver)
                web_pkg = json.loads((root / "hosts/web-kit/package.json").read_text(encoding="utf-8"))
                self.assertEqual(web_pkg["dependencies"]["@nativeview/host"], target_ver)
                self.assertEqual(web_pkg["dependencies"]["external-lib"], "^1.2.3")

                # Gradle & kit constants
                self.assertIn(f"nativeviewVersion={target_ver}", (root / "gradle/gradle.properties").read_text(encoding="utf-8"))
                self.assertIn(f'api("io.github.nativeview:nativeview-host-java:{target_ver}")', (root / "hosts/rn-kit/android/build.gradle").read_text(encoding="utf-8"))
                self.assertIn('api("io.github.nativeview:nativeview-backend-android:${nvVersion}")', (root / "hosts/rn-kit/android/build.gradle").read_text(encoding="utf-8"))
                self.assertIn(f'implementation("io.github.nativeview:nativeview-camera-android:{target_ver}")', (root / "packages/modules/camera/flutter/android/build.gradle").read_text(encoding="utf-8"))

                # Podspecs: literal versions updated, dynamic package["version"] preserved.
                self.assertIn(f"s.version = '{target_ver}'", (root / "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec").read_text(encoding="utf-8"))
                self.assertIn('s.version = package["version"]', (root / "hosts/rn-kit/NativeViewReactNative.podspec").read_text(encoding="utf-8"))

                # CMakeLists.txt: prerelease stripped to numeric MAJOR.MINOR.PATCH.
                cmake = (root / "CMakeLists.txt").read_text(encoding="utf-8")
                self.assertIn(f'set(_nv_project_version "{expected_cmake}")', cmake)
                self.assertNotIn("-rc.1", cmake)

                # Pubspecs: version & internal nativeview_* deps updated; description prose & external deps untouched.
                flutter_pub = (root / "packages/backends/flutter/pubspec.yaml").read_text(encoding="utf-8")
                self.assertIn(f"version: {target_ver}\n", flutter_pub)
                self.assertIn(f"  nativeview_host: ^{target_ver}\n", flutter_pub)
                self.assertIn(f"  nativeview_flutter_test_support: ^{target_ver}\n", flutter_pub)
                self.assertIn("  meta: ^1.15.0\n", flutter_pub)
                self.assertIn("  Built on nativeview_host: ^0.1.0 prose that must stay intact.\n", flutter_pub)

                # Additional Dart workspace member also updated.
                blur_pub = (root / "packages/modules/blur/dart/pubspec.yaml").read_text(encoding="utf-8")
                self.assertIn(f"version: {target_ver}\n", blur_pub)
                self.assertIn(f"  nativeview_host: ^{target_ver}\n", blur_pub)

            # Final round-trip back to 0.1.0 must match initial snapshot byte-for-byte.
            self.assertEqual(_snapshot_tree(root), initial_snapshot)

    def test_cmake_literal_project_version_strips_prerelease(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "CMakeLists.txt").write_text(
                "cmake_minimum_required(VERSION 3.24)\nproject(nativeview VERSION 0.1.0 LANGUAGES C CXX)\n",
                encoding="utf-8",
            )
            res = self._run_bump("--version", "0.2.3-rc.2", "--repo-root", str(root))
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn(
                "project(nativeview VERSION 0.2.3 LANGUAGES C CXX)",
                (root / "CMakeLists.txt").read_text(encoding="utf-8"),
            )

    def test_dry_run_and_check_never_mutate_files(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _create_full_synthetic_repo(root, "0.1.0")
            before = _snapshot_tree(root)

            dry = self._run_bump("--version", "0.2.0", "--repo-root", str(root), "--dry-run")
            self.assertEqual(dry.returncode, 0, dry.stderr)
            self.assertIn("[dry-run]", dry.stdout)
            self.assertEqual(_snapshot_tree(root), before)

            chk_fail = self._run_bump("--version", "0.2.0", "--repo-root", str(root), "--check")
            self.assertEqual(chk_fail.returncode, 1)
            self.assertIn("out of sync", chk_fail.stderr)
            self.assertEqual(_snapshot_tree(root), before)

    def test_live_repo_manifest_copy_round_trip(self) -> None:
        """Copy all version-bearing manifests from live repo into a temp dir and round-trip."""
        spec = importlib.util.spec_from_file_location("_test_bump_mod", BUMP_VERSION)
        assert spec is not None and spec.loader is not None
        bump_mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(bump_mod)

        plans = bump_mod.plan_updates(REPO_ROOT, "0.1.0")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # Copy root pubspec.yaml + gradle/publish-settings.gradle.kts so discovery matches live repo.
            for extra in ("pubspec.yaml", "gradle/publish-settings.gradle.kts"):
                src = REPO_ROOT / extra
                if src.is_file():
                    dst = root / extra
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(src, dst)
            for p in plans:
                src = REPO_ROOT / p.rel_path
                dst = root / p.rel_path
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dst)

            initial = _snapshot_tree(root)
            for ver in ("0.1.0-rc.1", "0.2.0", "0.1.0"):
                r = self._run_bump("--version", ver, "--repo-root", str(root))
                self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
                c = self._run_check(root, ver)
                self.assertEqual(c.returncode, 0, c.stderr + c.stdout)
            self.assertEqual(_snapshot_tree(root), initial)

    def test_zero_legacy_prefix_in_bump_script_and_tests(self) -> None:
        patterns = _build_legacy_boundary_regexes()
        violations: list[str] = []
        for path in (BUMP_VERSION, SELF_TEST):
            rel = path.relative_to(REPO_ROOT).as_posix()
            for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                for pat in patterns:
                    m = pat.search(line)
                    if m:
                        violations.append(f"{rel}:{lineno}: {m.group(0)!r}")
        self.assertEqual(violations, [], "Legacy prefix found:\n" + "\n".join(violations))


if __name__ == "__main__":
    unittest.main()
