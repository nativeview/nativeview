"""scripts/worktree_seed.py: a restored seed keeps the seed's mtime only on byte-identical files."""

from __future__ import annotations

import importlib.util
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "worktree_seed.py"
_spec = importlib.util.spec_from_file_location("worktree_seed", SCRIPT)
assert _spec and _spec.loader
seed = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(seed)

OLD_NS = 1_700_000_000_123_456_789


def _git(repo: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True)


class WorktreeSeedTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        root = Path(self._tmp.name)
        seed.SEED_ROOT = root / "seed"
        self.a, self.b = root / "a", root / "b"
        self.a.mkdir()
        _git(self.a, "init", "-q")
        _git(self.a, "config", "user.email", "t@t")
        _git(self.a, "config", "user.name", "t")
        for name in ("same.rs", "changed.rs"):
            (self.a / name).write_text("v1\n")
            os.utime(self.a / name, ns=(OLD_NS, OLD_NS))
        _git(self.a, "add", "-A")
        _git(self.a, "commit", "-q", "-m", "init")
        build = self.a / "target/debug"
        for part in seed.PARTS:
            (build / part).mkdir(parents=True)
        (build / "build/x-1").mkdir()
        (build / "build/x-1/output").write_text(f"cargo:rustc-link-search={self.a}/target/debug/build/x-1/out\n")
        (build / "deps/libx.rlib").write_text("rlib")
        _git(self.a, "worktree", "add", "-q", "--detach", str(self.b))
        (self.b / "changed.rs").write_text("v2\n")  # same blob? no: edited in the new worktree

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_save_restore_syncs_only_identical_files_and_retargets_outputs(self) -> None:
        self.assertEqual(seed.save(self.a, self.a / "target"), 0)
        before = os.lstat(self.b / "changed.rs").st_mtime_ns
        self.assertNotEqual(os.lstat(self.b / "same.rs").st_mtime_ns, OLD_NS)
        out_mtime = os.lstat(self.a / "target/debug/build/x-1/output").st_mtime_ns
        self.assertEqual(seed.restore(self.b, self.b / "target", False), 0)
        self.assertEqual(os.lstat(self.b / "target/debug/build/x-1/output").st_mtime_ns, out_mtime)
        self.assertEqual(os.lstat(self.b / "same.rs").st_mtime_ns, OLD_NS)
        self.assertEqual(os.lstat(self.b / "changed.rs").st_mtime_ns, before)
        out = (self.b / "target/debug/build/x-1/output").read_text()
        self.assertIn(f"{self.b}/target/debug/build/x-1/out", out)
        self.assertNotIn(str(self.a), out)
        self.assertEqual((self.b / "target/debug/deps/libx.rlib").read_text(), "rlib")

    def test_directory_mtime_follows_its_whole_subtree(self) -> None:
        for repo in (self.a,):
            (repo / "d").mkdir()
            (repo / "d/x.rs").write_text("x\n")
            (repo / "e").mkdir()
            (repo / "e/y.rs").write_text("y\n")
        _git(self.a, "add", "-A")
        _git(self.a, "commit", "-q", "-m", "dirs")
        for d in ("d", "e"):
            os.utime(self.a / d, ns=(OLD_NS, OLD_NS))
        _git(self.b, "checkout", "-q", "--detach", "master" if (self.a / ".git/refs/heads/master").exists() else "main")
        (self.b / "e/y.rs").write_text("changed\n")
        seed.save(self.a, self.a / "target")
        seed.restore(self.b, self.b / "target", False)
        self.assertEqual(os.lstat(self.b / "d").st_mtime_ns, OLD_NS)
        self.assertNotEqual(os.lstat(self.b / "e").st_mtime_ns, OLD_NS)

    def test_restore_leaves_an_existing_build_alone(self) -> None:
        seed.save(self.a, self.a / "target")
        (self.b / "target/debug/.fingerprint").mkdir(parents=True)
        (self.b / "target/debug/marker").write_text("keep")
        seed.restore(self.b, self.b / "target", False)
        self.assertTrue((self.b / "target/debug/marker").exists())
        self.assertFalse((self.b / "target/debug/deps").exists())

    def test_save_refuses_a_dirty_worktree(self) -> None:
        (self.a / "same.rs").write_text("dirty\n")
        self.assertEqual(seed.save(self.a, self.a / "target"), 1)

    def test_restore_without_seed_is_a_noop(self) -> None:
        self.assertEqual(seed.restore(self.b, self.b / "target", False), 0)
        self.assertFalse((self.b / "target").exists())


if __name__ == "__main__":
    unittest.main()
