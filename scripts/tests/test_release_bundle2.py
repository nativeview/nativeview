"""Unit tests for Greenfield Release Bundle 2 workflow and scripts."""

from __future__ import annotations

import io
import json
import re
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

import yaml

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


def _load_workflow() -> dict:
    with WORKFLOW_PATH.open("r", encoding="utf-8") as fh:
        data = yaml.safe_load(fh)
    assert isinstance(data, dict)
    # PyYAML parses unquoted `on:` as boolean True in YAML 1.1.
    if True in data and "on" not in data:
        data["on"] = data.pop(True)
    return data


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
        self.wf = _load_workflow()
        self.jobs = self.wf["jobs"]

    def test_triggers_use_valid_fnmatch_glob_and_workflow_dispatch(self) -> None:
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

    def test_root_permissions_deny_all_and_oidc_strictly_isolated(self) -> None:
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
        stage1_text = "\n".join(
            step.get("run", "") for step in self.jobs["verify-and-codegen"]["steps"]
        )
        self.assertIn("scripts/check-release-versions.py", stage1_text)
        self.assertIn("cargo xtask codegen abi --check", stage1_text)
        self.assertIn("scripts/check-upstream-dioxus.sh", stage1_text)
        self.assertIn("cargo package --locked -p", stage1_text)
        self.assertNotIn("--no-verify", stage1_text)
        for crate in (
            "nativeview-abi-macros",
            "nativeview-dioxus-macros",
            "nativeview-hash",
            "nativeview-i18n",
            "nativeview-module-build",
            "nativeview-timer",
        ):
            self.assertIn(crate, stage1_text)
        self.assertIn("scripts/publish-npm.sh", stage1_text)
        self.assertIn("scripts/publish-pub.sh", stage1_text)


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

        (root / "gradle.properties").write_text(f"version={version}\n", encoding="utf-8")
        pub_gradle = root / "gradle/publish-settings.gradle.kts"
        pub_gradle.parent.mkdir(parents=True, exist_ok=True)
        pub_gradle.write_text(f'val releaseVersion = "{version}"\n', encoding="utf-8")

        pub_paths = (
            "packages/core/host-dart/pubspec.yaml",
            "packages/backends/flutter/pubspec.yaml",
            "packages/modules/camera/dart/pubspec.yaml",
            "packages/modules/clipboard/dart/pubspec.yaml",
            "packages/modules/filesystem/dart/pubspec.yaml",
            "packages/modules/haptics/dart/pubspec.yaml",
            "packages/modules/linking/dart/pubspec.yaml",
            "packages/modules/secure-store/dart/pubspec.yaml",
            "packages/modules/svg/dart/pubspec.yaml",
            "packages/modules/system-env/dart/pubspec.yaml",
            "packages/modules/camera/flutter/pubspec.yaml",
            "packages/modules/svg/flutter/pubspec.yaml",
            "packages/packs/standard-flutter/pubspec.yaml",
        )
        for rel in pub_paths:
            p = root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(f"name: nativeview_test\nversion: {version}\n", encoding="utf-8")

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
            (root / "gradle.properties").write_text("version=0.2.0\n", encoding="utf-8")
            (root / "packages/core/host-dart/pubspec.yaml").write_text(
                "name: nativeview_host\nversion: 0.1.1\n", encoding="utf-8"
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
            self.assertIn("gradle.properties", res.stderr)
            self.assertIn("packages/core/host-dart/pubspec.yaml", res.stderr)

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

    def test_diamond_dag_ignores_dev_deps_and_unpublished_crates(self) -> None:
        metadata = {
            "workspace_members": ["id-a", "id-b", "id-c", "id-d", "id-internal"],
            "packages": [
                {
                    "id": "id-a",
                    "name": "nativeview-a",
                    "version": "0.1.0",
                    "publish": None,
                    # Dev-dependency cycle back to D and unpublished dev-dep must be ignored
                    "dependencies": [
                        {"name": "nativeview-d", "kind": "dev"},
                        {"name": "nativeview-internal", "kind": "dev"},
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
