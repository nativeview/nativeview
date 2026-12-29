"""Exercise the actual reusable workflow with a disposable caller and no network."""

import itertools
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import yaml


WORKFLOW = Path(__file__).parents[1] / "workflows/ios-release.yml"
DOC = yaml.load(WORKFLOW.read_text(), Loader=yaml.BaseLoader)
STEPS = DOC["jobs"]["ios-release"]["steps"]
SHA = "1234abcd" * 5


def step(step_id):
    return next(s for s in STEPS if s.get("id") == step_id)


class Release(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.repo = self.root / "caller"
        self.repo.mkdir()
        self.output = self.root / "outputs"
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(GITHUB_WORKSPACE=str(self.repo), GITHUB_OUTPUT=str(self.output))
        subprocess.run(["git", "init", "-q"], cwd=self.repo, check=True, env=self.env)

    def resolve(self, ok=True, **inputs):
        self.output.write_text("")
        resolver = step("resolve")
        defaults = DOC["on"]["workflow_call"]["inputs"]
        env = self.env.copy()
        for key, expression in resolver["env"].items():
            name = expression.removeprefix("${{ inputs.").removesuffix(" }}")
            env[key] = defaults[name]["default"]
        result = subprocess.run(
            ["bash", "-c", resolver["run"]], cwd=self.repo, env=env | inputs,
            text=True, capture_output=True,
        )
        self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
        if not ok:
            self.assertEqual(self.output.read_text(), "")
            self.assertTrue(result.stderr.startswith("::error::"), result.stderr)
            self.assertNotIn("Traceback", result.stderr)
        return dict(line.split("=", 1) for line in self.output.read_text().splitlines())

    def test_workspace_uses_resolved_lock_revision(self):
        workspace = self.repo / "apps" / "ios"
        workspace.mkdir(parents=True)
        (workspace / "Cargo.lock").write_text(
            '[[package]]\nname="nativeview-ui"\n'
            f'source="git+https://github.com/nativeview/nativeview.git?rev=1234abcd#{SHA}"\n'
        )
        outputs = self.resolve(INPUT_WORKSPACE_DIR="./apps/ios/")
        self.assertEqual(outputs["workspace"], "apps/ios")
        self.assertEqual(outputs["sdk-ref"], SHA)
        self.assertEqual(outputs["sdk-root"], "vendor/nativeview")

    def test_explicit_ref_overrides_checkout_without_cleaning_the_caller(self):
        (self.repo / "Cargo.toml").touch()
        (self.repo / "Cargo.lock").write_text("invalid")
        for ref in (SHA, "main", "release/1.2-rc.3", "refs/tags/v1.0", "test_branch"):
            with self.subTest(ref=ref):
                result = self.resolve(INPUT_SDK_REF=ref, INPUT_SDK_ROOT=".")
                self.assertEqual(result["sdk-ref"], ref)
                self.assertNotEqual(result["sdk-root"], ".")
        (self.repo / ".nv-ios-sdk").mkdir()
        self.resolve(ok=False, INPUT_SDK_REF="main", INPUT_SDK_ROOT=".")

    def test_root_checkout_and_unrelated_submodules(self):
        (self.repo / ".gitmodules").write_text('[submodule "other"]\npath = other\n')
        sdk = self.repo / "vendor/nativeview"
        sdk.mkdir(parents=True)
        (sdk / "Cargo.toml").touch()
        for initialize in ("true", "false"):
            self.assertEqual(self.resolve(INPUT_INIT_SUBMODULE=initialize),
                             {"workspace": ".", "sdk-root": "vendor/nativeview", "sdk-ref": ""})
        (sdk / "Cargo.toml").unlink()
        (self.repo / "Cargo.lock").write_text(
            f'[[package]]\nname="nativeview"\nsource="git+ssh://git@github.com/nativeview/nativeview#{SHA}"\n'
            f'[[package]]\nname="nativeview-view"\nsource="git+https://github.com/nativeview/nativeview#{SHA}"\n'
        )
        self.assertEqual(self.resolve()["sdk-ref"], SHA)

    def test_root_submodule_initializes_only_the_gitlink(self):
        # A synthetic index entry and stub only for the network operation.
        subprocess.run(["git", "update-index", "--add", "--cacheinfo", f"160000,{SHA},vendor/nativeview"],
                       cwd=self.repo, check=True, env=self.env)
        git = self.root / "git"
        git.write_text('#!/bin/sh\nif [ "$1" = submodule ]; then echo "$@" > init; else exec "$REAL_GIT" "$@"; fi\n')
        git.chmod(0o755)
        self.env.update(REAL_GIT=shutil.which("git"), PATH=str(self.root) + os.pathsep + self.env["PATH"])
        self.assertEqual(self.resolve(INPUT_SDK_REF=SHA)["sdk-ref"], SHA)
        self.resolve(ok=False, INPUT_INIT_SUBMODULE="false")
        self.assertFalse((self.repo / "init").exists())
        for populated in (False, True):
            if populated:
                sdk = self.repo / "vendor/nativeview"
                sdk.mkdir(parents=True)
                (sdk / "Cargo.toml").touch()
            self.assertEqual(self.resolve()["sdk-ref"], "")
            self.assertEqual((self.repo / "init").read_text().strip(),
                             "submodule update --init --depth 1 -- vendor/nativeview")
            (self.repo / "init").unlink()

    def test_no_guessing_from_missing_foreign_or_conflicting_pins(self):
        self.resolve(ok=False)
        source = "git+https://github.com/nativeview/nativeview"
        package = '[[package]]\nname="nativeview"\nsource="{}"\n'
        for contents in ("", "bad TOML", package.format(f"{source}#abc"),
                         package.format(f"{source}?rev={SHA}"),
                         package.format(f"{source}-fork#{SHA}"),
                         package.format(f"{source}#{SHA}") + package.format(f"{source}#{'f' * 40}")):
            with self.subTest(contents=contents):
                (self.repo / "Cargo.lock").write_text(contents)
                self.resolve(ok=False)

    def test_malformed_lockfile_packages_report_workflow_errors(self):
        for contents in ("package = 1", "[package]\nname = 'nativeview'", "package = [42]",
                         "[[package]]", "[[package]]\nname = 1",
                         "[[package]]\nname = 'nativeview'\nsource = []",
                         "[[package]]\nname = 'other'\nsource = 7"):
            with self.subTest(contents=contents):
                (self.repo / "Cargo.lock").write_text(contents)
                self.resolve(ok=False)

    def test_symlink_loops_fail_at_target_and_ancestor(self):
        (self.repo / "loop").symlink_to("loop")
        for path in ["loop", "loop/child"]:
            for key in ["INPUT_WORKSPACE_DIR", "INPUT_APP_DIR", "INPUT_SDK_ROOT"]:
                with self.subTest(path=path, key=key):
                    self.resolve(ok=False, INPUT_SDK_REF=SHA, **{key: path})

    def test_reject_unsafe_paths_and_refs(self):
        (self.repo / "escape").symlink_to(self.root, target_is_directory=True)
        bad = ["../", "a/../b", "/tmp", "a\\b", "foo:bar", "a\nsdk-root=x", "$(id)", "a;id", "-x", "a*"]
        for path in [*bad, "", "escape", ".git", "run|id", "./ spaced/", "vendor/../vendor", "vendor/ /sdk"]:
            with self.subTest(path=path):
                self.resolve(ok=False, INPUT_WORKSPACE_DIR=path, INPUT_SDK_REF=SHA)
                self.resolve(ok=False, INPUT_SDK_ROOT=path, INPUT_SDK_REF=SHA)
        for ref in [*bad, "a..b", "a//b", "v.lock", "with spaces", "refs/tags/", "v^", "a@{1}"]:
            with self.subTest(ref=ref):
                self.resolve(ok=False, INPUT_SDK_REF=ref)
        (self.repo / "apps").mkdir()
        for path in ["../other", "escape", "/tmp", "--upload"]:
            with self.subTest(app=path):
                self.resolve(ok=False, INPUT_WORKSPACE_DIR="apps" if path != "escape" else ".",
                             INPUT_APP_DIR=path, INPUT_SDK_REF=SHA)

    def test_build_uses_workspace_and_resolved_sdk(self):
        build = step("build")
        work = self.repo / "mobile app"
        work.mkdir()
        sdk = self.repo / "vendor/nativeview"
        sdk.mkdir(parents=True)
        (sdk / "Cargo.toml").touch()
        app = "apps/Clip/Cargo.toml"
        resolved = self.resolve(INPUT_WORKSPACE_DIR=work.name, INPUT_APP_DIR=app)
        self.assertEqual(build["working-directory"], "${{ steps.resolve.outputs.workspace }}")
        self.assertEqual(build["env"]["SDK_ABS"], "${{ steps.setup.outputs.sdk-root }}")
        command = 'nv() { printf "%s\\n" "$PWD" "$@" > "$GITHUB_OUTPUT"; }\n' + build["run"]
        base = [str(work), "build", app, "-p", "test", "--target", "ios", "--release",
                "--team", "TEAM", "--build-number", "8", "--sdk-root", str(sdk)]
        for creds, upload, submit in itertools.product(("false", "true"), repeat=3):
            with self.subTest(creds=creds, upload=upload, submit=submit):
                env = dict(self.env, INPUT_APP_DIR=app, INPUT_PACKAGE="test", INPUT_TEAM_ID="TEAM",
                           SDK_ABS=str(sdk), DEFAULT_BUILD_NUM="8", INPUT_BUILD_NUMBER="",
                           INPUT_UPLOAD=upload, INPUT_SUBMIT=submit, INPUT_EXTRA_ARGS="--features app",
                           CREDS_AVAILABLE=creds)
                self.output.write_text("")
                subprocess.run(["bash", "-c", command], cwd=self.repo / resolved["workspace"],
                               env=env, check=True, stdout=subprocess.DEVNULL)
                if creds == "false":
                    flags = ["--xcode-only"]
                elif submit == "true":
                    flags = ["--archive", "--submit"]
                elif upload == "true":
                    flags = ["--archive", "--upload"]
                else:
                    flags = ["--archive", "--export", "app-store-connect"]
                self.assertEqual(self.output.read_text().splitlines(), base + flags + ["--features", "app"])

    def test_toolchain_selection_uses_only_the_first_line_and_fails_closed(self):
        selection = next(s for s in STEPS if "rustup show active-toolchain" in s.get("run", ""))
        command = 'rustup() { printf "%s" "$REPLY"; return "$STATUS"; }\n' + selection["run"]
        for reply, status, expected in [
            ("stable-aarch64-apple-darwin (default)\n", 0, "stable-aarch64-apple-darwin"),
            ("nightly\nUNRELATED=1\n", 0, "nightly"),
            ("", 0, None), ("\nnightly", 0, None), ("partial", 1, None),
        ]:
            with self.subTest(reply=reply, status=status):
                self.output.write_text("")
                result = subprocess.run(
                    ["bash", "-c", command], cwd=self.repo,
                    env=dict(self.env, GITHUB_ENV=str(self.output), REPLY=reply, STATUS=str(status)),
                    text=True, capture_output=True,
                )
                self.assertEqual(result.returncode == 0, expected is not None, result.stdout + result.stderr)
                self.assertEqual(self.output.read_text(), f"RUSTUP_TOOLCHAIN={expected}\n" if expected else "")

    def test_cache_restore_and_save_use_the_workspace(self):
        restore = step("restore-app-cache")["with"]
        save = next(s["with"] for s in STEPS if s.get("uses") == "actions/cache/save@v4")
        self.assertEqual(save["path"], restore["path"])
        for path in restore["path"].splitlines():
            if "target/" in path:
                self.assertTrue(path.startswith("${{ steps.resolve.outputs.workspace }}/target/"))
        self.assertIn("steps.resolve.outputs.workspace", restore["key"])
        for name in ("key", "restore-keys"):
            for pattern in ("'rust-toolchain.toml'", "'rust-toolchain'",
                            "format('{0}/rust-toolchain', steps.resolve.outputs.workspace)",
                            "format('{0}/rust-toolchain.toml', steps.resolve.outputs.workspace)",
                            "format('{0}/Cargo.lock', steps.resolve.outputs.workspace)"):
                self.assertIn(pattern, restore[name])
        self.assertIn("restore-app-cache.outputs.cache-primary-key", save["key"])

    def test_pinned_checkout_routes_only_resolved_values_into_setup(self):
        pinned = next(s for s in STEPS if s.get("with", {}).get("repository") == "nativeview/nativeview")
        self.assertEqual(pinned["if"], "steps.resolve.outputs.sdk-ref != ''")
        self.assertEqual(pinned["with"]["ref"], "${{ steps.resolve.outputs.sdk-ref }}")
        self.assertEqual(pinned["with"]["path"], "${{ steps.resolve.outputs.sdk-root }}")
        self.assertEqual(step("setup")["with"]["sdk-root"], pinned["with"]["path"])

    def test_inputs_and_bash_syntax(self):
        inputs = DOC["on"]["workflow_call"]["inputs"]
        for name, default in [("workspace-dir", "."), ("sdk-ref", "")]:
            self.assertEqual(inputs[name]["default"], default)
            self.assertEqual(inputs[name]["required"], "false")
        for s in STEPS:
            if "run" in s:
                with self.subTest(step=s["name"]):
                    self.assertNotIn("${{", s["run"])
                    subprocess.run(["bash", "-n"], input=s["run"], text=True, check=True)


if __name__ == "__main__":
    unittest.main()
