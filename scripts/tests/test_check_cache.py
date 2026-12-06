"""Regression tests for scripts/check-cache.sh (stage result cache, load-aware jobs) and
scripts/check_affected.py (--quick workspace test selection)."""

from __future__ import annotations

import importlib.util
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
CACHE = SCRIPTS / "check-cache.sh"
BASH = "/bin/bash"  # macOS ships bash 3.2 there: the helpers must stay 3.2-compatible

_spec = importlib.util.spec_from_file_location("check_affected", SCRIPTS / "check_affected.py")
assert _spec and _spec.loader
check_affected = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(check_affected)


def _git(repo: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True).stdout


class StageCacheTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self._tmp.name) / "repo"
        self.repo.mkdir()
        _git(self.repo, "init", "-q", "-b", "main")
        _git(self.repo, "config", "user.email", "t@example.invalid")
        _git(self.repo, "config", "user.name", "t")
        self._write(".gitignore", "target/\nignored.txt\n")
        self._write("src/lib.rs", "fn a() {}\n")
        _git(self.repo, "add", "-A")
        _git(self.repo, "commit", "-q", "-m", "base")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _write(self, rel: str, text: str = "x\n") -> None:
        path = self.repo / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def _bash(self, body: str, quick: int = 1, use_cache: int = 1) -> str:
        script = (
            "set -euo pipefail\n"
            f'REPO_ROOT="{self.repo}"; CARGO_TARGET_ROOT="{self.repo}/target"\n'
            f'BUILD_ROOT="{self.repo}/target/build"; mkdir -p "$BUILD_ROOT"; QUICK_MODE={quick}\n'
            f'source "{CACHE}"\nUSE_CACHE={use_cache}\ncache_init\n'
            + body
        )
        out = subprocess.run([BASH, "-c", script], cwd=self.repo, capture_output=True, text=True, timeout=60, check=False)
        self.assertEqual(out.returncode, 0, out.stderr)
        return out.stdout

    def _tree(self) -> str:
        return self._bash('echo "$TREE_SNAPSHOT"').strip()

    def _key(self, stage: str = "Rust Clippy", mode: str = "quick") -> str:
        return self._bash(f'stage_key "{stage}" {mode}').strip()

    def _pass(self, stage: str, quick: int = 1) -> None:
        self._bash(f'stage_passed "{stage}"; cache_commit', quick=quick)

    def _cached(self, stage: str, quick: int = 1) -> bool:
        return self._bash(f'if stage_cached "{stage}"; then echo HIT; else echo MISS; fi', quick=quick).strip() == "HIT"

    def test_snapshot_covers_uncommitted_and_untracked_but_not_ignored_files(self) -> None:
        clean = self._tree()
        self.assertEqual(clean, _git(self.repo, "rev-parse", "HEAD^{tree}").strip())
        self._write("ignored.txt", "noise\n")
        self._write("target/out.o", "noise\n")
        self.assertEqual(self._tree(), clean)
        self._write("src/lib.rs", "fn b() {}\n")
        edited = self._tree()
        self.assertNotEqual(edited, clean)
        self._write("src/new.rs", "fn c() {}\n")
        self.assertNotEqual(self._tree(), edited)

    def test_snapshot_leaves_the_real_index_alone(self) -> None:
        self._write("src/new.rs")
        self._tree()
        self.assertEqual(_git(self.repo, "status", "--porcelain"), "?? src/new.rs\n")

    def test_key_is_stable_and_changes_with_every_input(self) -> None:
        key = self._key()
        self.assertEqual(self._key(), key)
        self.assertNotEqual(self._key(stage="Rust workspace"), key)
        self.assertNotEqual(self._key(mode="full"), key)
        self._write("src/lib.rs", "fn changed() {}\n")
        self.assertNotEqual(self._key(), key)
        self.assertNotEqual(
            self._bash('export RUSTFLAGS="-Cdebug-assertions"; ENV_FINGERPRINT="$(env_fingerprint | git hash-object --stdin)"; stage_key "Rust Clippy" quick').strip(),
            self._bash('stage_key "Rust Clippy" quick').strip(),
        )

    def test_pass_is_reused_until_the_tree_changes(self) -> None:
        self.assertFalse(self._cached("Rust Clippy"))
        self._pass("Rust Clippy")
        self.assertTrue(self._cached("Rust Clippy"))
        self.assertFalse(self._cached("Rust workspace"))
        self._write("src/lib.rs", "fn changed() {}\n")
        self.assertFalse(self._cached("Rust Clippy"))
        self._write("src/lib.rs", "fn a() {}\n")  # back to the green content
        self.assertTrue(self._cached("Rust Clippy"))

    def test_quick_accepts_a_full_pass_but_full_never_a_quick_pass(self) -> None:
        self._pass("Rust workspace", quick=1)
        self.assertFalse(self._cached("Rust workspace", quick=0))
        self._pass("Arch invariants", quick=0)
        self.assertTrue(self._cached("Arch invariants", quick=1))
        self.assertTrue(self._cached("Arch invariants", quick=0))

    def test_no_cache_and_codegen_always_run(self) -> None:
        self._pass("Rust Clippy")
        self.assertEqual(self._bash('if stage_cached "Rust Clippy"; then echo HIT; else echo MISS; fi', use_cache=0).strip(), "MISS")
        self._pass("ABI codegen parity")
        self.assertFalse(self._cached("ABI codegen parity"))

    def test_nothing_recorded_when_the_tree_changes_during_the_gate(self) -> None:
        out = self._bash(f'stage_passed "Rust Clippy"; echo edit > "{self.repo}/src/lib.rs"; cache_commit 2>&1')
        self.assertIn("worktree changed while the gate ran", out)
        self._write("src/lib.rs", "fn a() {}\n")
        self.assertFalse(self._cached("Rust Clippy"))

    def test_last_green_tree_tracks_the_latest_pass(self) -> None:
        self.assertEqual(self._bash('stage_last_green_tree "Rust workspace" || echo NONE').strip(), "NONE")
        self._pass("Rust workspace")
        first = self._tree()
        self.assertEqual(self._bash('stage_last_green_tree "Rust workspace"').strip(), first)

    def test_gate_jobs_stays_within_cpus_and_keeps_a_floor(self) -> None:
        jobs = int(self._bash("gate_jobs").strip())
        cpus = int(subprocess.run(["getconf", "_NPROCESSORS_ONLN"], capture_output=True, text=True).stdout)
        self.assertGreaterEqual(jobs, min(4, cpus))
        self.assertLessEqual(jobs, max(cpus, 4))
        self.assertEqual(self._bash('CARGO_BUILD_JOBS=3; apply_gate_jobs; echo "$CARGO_BUILD_JOBS"').strip(), "3")


class AffectedPackagesTest(unittest.TestCase):
    DIRS = {"crates/core": "core", "crates/ui": "ui", "crates/app": "app", "crates/tool": "tool",
            "crates/core/nested": "nested"}
    DEPS = {"core": set(), "ui": {"core"}, "app": {"ui"}, "tool": set(), "nested": set()}

    def _affected(self, *files: str) -> list[str] | None:
        return check_affected.affected(list(files), self.DIRS, self.DEPS)

    def test_reverse_dependency_closure(self) -> None:
        self.assertEqual(self._affected("crates/core/src/lib.rs"), ["app", "core", "ui"])
        self.assertEqual(self._affected("crates/app/tests/t.rs"), ["app"])
        self.assertEqual(self._affected("crates/tool/Cargo.toml", "crates/ui/src/a.rs"), ["app", "tool", "ui"])

    def test_deepest_package_owns_a_file(self) -> None:
        self.assertEqual(self._affected("crates/core/nested/src/lib.rs"), ["nested"])

    def test_files_outside_every_package_and_empty_diffs_select_all(self) -> None:
        self.assertIsNone(self._affected("Cargo.lock"))
        self.assertIsNone(self._affected("docs/architecture.md", "crates/ui/src/a.rs"))
        self.assertIsNone(self._affected("crates/README.md"))
        self.assertIsNone(self._affected())

    def test_changed_files_diff_trees_with_renames_split(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _git(repo, "init", "-q", "-b", "main")
            (repo / "crates/ui/src").mkdir(parents=True)
            (repo / "crates/ui/src/a.rs").write_text("fn a() {}\n" * 20)
            _git(repo, "add", "-A")
            _git(repo, "-c", "user.email=t@e.invalid", "-c", "user.name=t", "commit", "-q", "-m", "a")
            base = _git(repo, "rev-parse", "HEAD^{tree}").strip()
            _git(repo, "mv", "crates/ui/src/a.rs", "crates/tool_ä.rs")
            tree = _git(repo, "write-tree").strip()
            self.assertEqual(sorted(check_affected.changed_files(str(repo), base, tree)),
                             ["crates/tool_ä.rs", "crates/ui/src/a.rs"])


if __name__ == "__main__":
    unittest.main()
