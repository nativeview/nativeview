"""Regression tests for scripts/check-select.sh: `--quick` platform-suite selection and the
background lane of scripts/check-all.sh."""

from __future__ import annotations

import re
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
SELECT = SCRIPTS / "check-select.sh"
CHECK_ALL = SCRIPTS / "check-all.sh"
BASH = "/bin/bash"  # macOS ships bash 3.2 there: the helpers must stay 3.2-compatible

PRELUDE = f"""
set -euo pipefail
record_result() {{ printf 'RECORD|%s|%s|%s|%s\\n' "$@"; }}
banner() {{ printf 'BANNER|%s\\n' "$1"; }}
stage_cached() {{ return 1; }}
stage_passed() {{ :; }}
source "{SELECT}"
"""


def _git(repo: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True)


class CheckSelectTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self._tmp.name) / "repo"
        self.repo.mkdir()
        _git(self.repo, "init", "-q", "-b", "main")
        _git(self.repo, "config", "user.email", "t@example.invalid")
        _git(self.repo, "config", "user.name", "t")
        self._write("README.md", "base\n")
        _git(self.repo, "add", "-A")
        _git(self.repo, "commit", "-q", "-m", "base")
        _git(self.repo, "branch", "base")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _write(self, rel: str, text: str = "x\n") -> None:
        path = self.repo / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def _commit(self, *rels: str) -> None:
        for rel in rels:
            self._write(rel)
        _git(self.repo, "add", "-A")
        _git(self.repo, "commit", "-q", "-m", "change")

    def _bash(self, body: str, quick: int = 1, with_suites: str = "", base: str = "base") -> subprocess.CompletedProcess[str]:
        script = (
            f'REPO_ROOT="{self.repo}"; BUILD_ROOT="{self.repo}/.build"; mkdir -p "$BUILD_ROOT"\n'
            f'QUICK_MODE={quick}; WITH_SUITES="{with_suites}"; DIFF_BASE="{base}"\n'
            + PRELUDE
            + 'changed_files >/dev/null\n'
            + body
        )
        # cwd holds files matching the globs: they must reach `case` unexpanded.
        return subprocess.run([BASH, "-c", script], cwd=self.repo, capture_output=True, text=True, timeout=60, check=False)

    def _selected(self, suite: str, **kw: object) -> bool:
        out = self._bash(f'if quick_skip {suite} "Suite {suite}"; then echo SKIPPED; else echo RUN; fi\n', **kw)  # type: ignore[arg-type]
        self.assertEqual(out.returncode, 0, out.stderr)
        last = out.stdout.strip().splitlines()[-1]
        self.assertIn(last, ("SKIPPED", "RUN"))
        if last == "SKIPPED":
            self.assertIn(f"RECORD|Suite {suite}|SKIP|-|", out.stdout)
        return last == "RUN"

    def test_no_diff_skips_every_platform_suite(self) -> None:
        for suite in ("android", "swiftui", "windows", "flutter", "skia", "scaffold", "bench"):
            self.assertFalse(self._selected(suite), suite)

    def test_committed_change_selects_only_its_owners(self) -> None:
        self._commit("packages/backends/compose/src/Foo.kt")
        self.assertTrue(self._selected("android"))
        self.assertFalse(self._selected("swiftui"))
        self.assertFalse(self._selected("windows"))

    def test_uncommitted_and_untracked_changes_count(self) -> None:
        self._commit("hosts/qt-shell/main.cpp")
        _git(self.repo, "branch", "-f", "base")  # committed change is now part of the base
        self.assertFalse(self._selected("qt"))
        self._write("hosts/qt-shell/main.cpp", "edited\n")  # tracked, uncommitted
        self.assertTrue(self._selected("qt"))
        self._write("packages/modules/svg/apple/New.swift")  # untracked
        self.assertTrue(self._selected("swiftui"))
        self.assertTrue(self._selected("macos"))

    def test_shared_cxx_and_module_leaf_globs(self) -> None:
        self._commit("cxx/include/nv/host.hpp", "packages/modules/canvas/windows/paint.cpp")
        for suite in ("windows", "qt", "gtk", "macos", "native-modules"):
            self.assertTrue(self._selected(suite), suite)
        self.assertFalse(self._selected("flutter"))

    def test_paths_with_spaces(self) -> None:
        self._commit("packages/backends/flutter/lib/a b.dart")
        self.assertTrue(self._selected("flutter"))

    def test_with_forces_suites(self) -> None:
        self.assertTrue(self._selected("android", with_suites="swiftui,android"))
        self.assertFalse(self._selected("windows", with_suites="swiftui,android"))
        self.assertTrue(self._selected("windows", with_suites="all"))

    def test_full_mode_never_skips(self) -> None:
        self.assertTrue(self._selected("android", quick=0))

    def test_unknown_ids_fail_loudly(self) -> None:
        out = self._bash('quick_skip andriod "Typo"; echo UNREACHED\n')
        self.assertEqual(out.returncode, 2)
        self.assertIn("unknown suite id 'andriod'", out.stderr)
        self.assertNotIn("RECORD", out.stdout)
        out = self._bash('validate_with_suites "android,nope"; echo UNREACHED\n')
        self.assertEqual(out.returncode, 2)
        self.assertNotIn("UNREACHED", out.stdout)
        out = self._bash('validate_with_suites "android,all,"; echo FINE\n')
        self.assertIn("FINE", out.stdout)

    def test_missing_base_fails_closed(self) -> None:
        out = self._bash('if quick_skip windows A; then echo SKIPPED; else echo RUN; fi\n', base="no-such-ref")
        self.assertIn("no merge-base with no-such-ref", out.stderr)
        self.assertEqual(out.stdout.strip().splitlines()[-1], "RUN")

    def test_move_selects_the_suite_owning_the_old_path(self) -> None:
        self._commit("packages/backends/windows/src/win.cpp")
        _git(self.repo, "branch", "-f", "base")
        _git(self.repo, "mv", "packages/backends/windows/src/win.cpp", "win.cpp")
        _git(self.repo, "commit", "-q", "-m", "move")
        self.assertTrue(self._selected("windows"))

    def test_non_ascii_paths(self) -> None:
        self._commit("packages/backends/swiftui/Sources/Größe.swift")
        self.assertTrue(self._selected("swiftui"))

    def test_module_package_manifest_and_skia_leaf(self) -> None:
        self._commit("packages/modules/svg/Package.swift", "packages/modules/svg/skia/src/lib.rs")
        self.assertTrue(self._selected("swiftui"))
        self.assertTrue(self._selected("skia"))
        self.assertFalse(self._selected("android"))

    def test_core_change_selects_wasm_but_not_desktop_hosts(self) -> None:
        self._commit("packages/core/engine/src/lib.rs")
        self.assertTrue(self._selected("wasm"))
        self.assertFalse(self._selected("windows"))

    def test_host_ts_change_does_not_select_wasm(self) -> None:
        self._commit("packages/core/host-ts/test/draw_list.test.ts")
        self.assertFalse(self._selected("wasm"))

    def test_noglob_state_is_restored(self) -> None:
        self._commit("packages/backends/compose/src/Foo.kt")
        out = self._bash('suite_affected_by android >/dev/null; case "$-" in *f*) echo NOGLOB;; *) echo GLOB;; esac\n'
                         'set -f; suite_affected_by android >/dev/null; case "$-" in *f*) echo NOGLOB;; *) echo GLOB;; esac\n')
        self.assertEqual(out.stdout.split(), ["GLOB", "NOGLOB"])

    def test_kill_tree_stops_every_descendant(self) -> None:
        # A suite shell -> a build driver -> a compiler, like run_suite -> cargo -> rustc.
        out = self._bash(
            '( bash -c \'sleep 300 & echo $! > "$0/grandchild"; wait\' "$BUILD_ROOT" ) &\n'
            "suite=$!\n"
            'for _ in $(seq 50); do [ -s "$BUILD_ROOT/grandchild" ] && break; sleep 0.1; done\n'
            'grandchild="$(cat "$BUILD_ROOT/grandchild")"\n'
            'kill_tree "$suite"; sleep 0.3\n'
            'kill -0 "$grandchild" 2>/dev/null && echo ALIVE || echo GONE\n'
            'kill -0 "$suite" 2>/dev/null && echo ALIVE || echo GONE\n'
        )
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(out.stdout.split(), ["GONE", "GONE"])

    def test_background_lane_records_status_and_time(self) -> None:
        out = self._bash(
            'ok() { echo fine; }; bad() { echo broken; false; echo not-reached; }\n'
            'run_suite_bg Good ok note; run_suite_bg Bad bad; join_bg_suites\n'
        )
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertRegex(out.stdout, r"RECORD\|Good\|PASS\|\d+s\|note")
        self.assertRegex(out.stdout, r"RECORD\|Bad\|FAIL\|\d+s\|exit code 1")
        self.assertIn("broken", out.stdout)
        self.assertNotIn("not-reached", out.stdout)  # errexit inside the suite

    def test_every_quick_skip_id_in_check_all_is_known(self) -> None:
        ids = set(re.findall(r'quick_skip "?([a-z0-9-]+)"? ', CHECK_ALL.read_text()))
        ids |= {f"host-{rt}" for rt in ("swift", "java", "dart")}  # built from `host-$host_rt`
        self.assertGreaterEqual(len(ids), 20)
        for suite in sorted(ids):
            out = self._bash(f"suite_paths {suite} >/dev/null && echo OK\n")
            self.assertIn("OK", out.stdout, f"{suite}: {out.stderr}")


if __name__ == "__main__":
    unittest.main()
