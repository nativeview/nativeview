"""Regression tests for scripts/cmake-configure.sh: a build dir another source tree configured is
discarded before configuring, never reused (a shared $BUILD_ROOT across worktrees once built and
tested the other worktree's host-cxx headers)."""

from __future__ import annotations

import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
HELPER = SCRIPTS / "cmake-configure.sh"
BASH = "/bin/bash"
LISTS = "cmake_minimum_required(VERSION 3.20)\nproject(probe NONE)\n"


def _home_directory(build: Path) -> str:
    cache = (build / "CMakeCache.txt").read_text()
    match = re.search(r"^CMAKE_HOME_DIRECTORY:INTERNAL=(.*)$", cache, re.MULTILINE)
    assert match, "CMakeCache.txt without CMAKE_HOME_DIRECTORY"
    return match.group(1)


@unittest.skipUnless(shutil.which("cmake"), "cmake not on PATH")
class CmakeConfigureTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name).resolve()
        self.build = self.tmp / "build-root" / "host-cxx"
        for name in ("worktree-a", "worktree-b"):
            (self.tmp / name).mkdir()
            (self.tmp / name / "CMakeLists.txt").write_text(LISTS)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _configure(self, src: Path | str) -> subprocess.CompletedProcess[str]:
        script = f'set -euo pipefail; source "{HELPER}"; cmake_configure "$1" "$2"'
        return subprocess.run(
            [BASH, "-c", script, "cmake_configure", str(src), str(self.build)],
            capture_output=True, text=True, timeout=120, check=False,
        )

    def _marker(self) -> Path:
        marker = self.build / "kept.marker"
        marker.write_text("")
        return marker

    def test_fresh_build_dir_is_configured(self) -> None:
        result = self._configure(self.tmp / "worktree-a")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(Path(_home_directory(self.build)).resolve(), self.tmp / "worktree-a")
        self.assertNotIn("discarding", result.stderr)

    def test_same_source_keeps_the_build_dir(self) -> None:
        self.assertEqual(self._configure(self.tmp / "worktree-a").returncode, 0)
        marker = self._marker()
        result = self._configure(self.tmp / "worktree-a")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(marker.exists(), "a build dir of the same source must be reused")

    def test_same_source_through_a_symlink_keeps_the_build_dir(self) -> None:
        self.assertEqual(self._configure(self.tmp / "worktree-a").returncode, 0)
        marker = self._marker()
        link = self.tmp / "link-to-a"
        link.symlink_to(self.tmp / "worktree-a", target_is_directory=True)
        result = self._configure(link)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(marker.exists(), "a symlinked path to the same source is the same tree")

    def test_build_dir_of_another_worktree_is_discarded(self) -> None:
        self.assertEqual(self._configure(self.tmp / "worktree-a").returncode, 0)
        marker = self._marker()
        result = self._configure(self.tmp / "worktree-b")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("discarding it", result.stderr)
        self.assertFalse(marker.exists(), "the other worktree's build dir must not be reused")
        self.assertEqual(Path(_home_directory(self.build)).resolve(), self.tmp / "worktree-b")

    def test_build_dir_of_a_deleted_worktree_is_discarded(self) -> None:
        self.assertEqual(self._configure(self.tmp / "worktree-a").returncode, 0)
        shutil.rmtree(self.tmp / "worktree-a")
        result = self._configure(self.tmp / "worktree-b")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(Path(_home_directory(self.build)).resolve(), self.tmp / "worktree-b")

    def test_cache_without_a_source_dir_is_discarded(self) -> None:
        self.build.mkdir(parents=True)
        (self.build / "CMakeCache.txt").write_text("# truncated cache\n")
        result = self._configure(self.tmp / "worktree-b")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("<unknown source>", result.stderr)
        self.assertEqual(Path(_home_directory(self.build)).resolve(), self.tmp / "worktree-b")

    def test_configure_failure_is_returned(self) -> None:
        result = self._configure(self.tmp / "missing-source")
        self.assertNotEqual(result.returncode, 0)


class EveryCmakeSuiteUsesTheHelperTest(unittest.TestCase):
    def test_no_suite_calls_cmake_configure_directly(self) -> None:
        offenders = [
            f"{path.name}:{number}"
            for path in sorted(SCRIPTS.glob("*.sh"))
            if path != HELPER
            for number, line in enumerate(path.read_text().splitlines(), 1)
            if re.search(r"\bcmake\s+-S\b", line)
        ]
        self.assertEqual(offenders, [], "configure through cmake_configure (scripts/cmake-configure.sh)")


if __name__ == "__main__":
    unittest.main()
