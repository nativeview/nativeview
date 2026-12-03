"""Regression tests for scripts/land-check.sh (path → suite mapping, pre-push ref handling, lock, snapshot)."""

from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "land-check.sh"
BASH = "/bin/bash"
ZERO = "0" * 40
CXX = "host-cxx native-modules os-modules macos-shell ios-sim windows-shell windows-mingw qt-shell gtk-shell android-shell"
SWIFT = "host-swift swiftui-kit"


def _bash(body: str, cwd: Path | None = None, stdin: str = "", env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    """Runs `body` with land-check.sh sourced (its functions, not its CLI)."""
    return subprocess.run(
        [BASH, "-c", f'source "{SCRIPT}"\n{body}'],
        cwd=cwd, input=stdin, capture_output=True, text=True, env=env, timeout=60, check=False,
    )


def _git(cwd: Path, *args: str) -> str:
    env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t",
           "GIT_COMMITTER_EMAIL": "t@t"}
    return subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, env=env,
                          check=True).stdout.strip()


def _commit(repo: Path, rel: str, content: str) -> str:
    path = repo / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content)
    _git(repo, "add", "-A")
    _git(repo, "commit", "-q", "-m", rel)
    return _git(repo, "rev-parse", "HEAD")


class ConsumersOfTest(unittest.TestCase):
    def consumers(self, *paths: str) -> list[str]:
        out = subprocess.run([BASH, str(SCRIPT), "consumers-of", *paths], capture_output=True, text=True,
                             timeout=30, check=True)
        return out.stdout.split()

    def test_shared_host_paths(self) -> None:
        # 18b16bf53: a host-cxx type change must build apple-common's consumer (macos-shell).
        self.assertEqual(self.consumers("packages/core/host-cxx/include/nve/host/top_layer_scene.hpp"), CXX.split())
        self.assertEqual(self.consumers("hosts/apple-common/NveAppleTopLayer.mm"), ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("hosts/apple-common/Sources/NveAppleCore/nve_apple_image_core.m"),
                         ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("packages/core/host-swift/Sources/NveHost/Scene.swift"), SWIFT.split())
        self.assertEqual(self.consumers("cxx/cmake/NveRuntime.cmake"), CXX.split())
        self.assertEqual(self.consumers("cxx/os-modules/nve_os_modules_c_api.cpp"), ["os-modules"])
        self.assertEqual(self.consumers("cxx/os-modules/CMakeLists.txt"), ["os-modules"])

    def test_generated_abi_sources_reach_every_cxx_and_swift_host(self) -> None:
        for path in ("packages/core/abi/src/lib.rs", "packages/core/hybrid-spec/src/lib.rs",
                     "packages/core/codegen/src/main.rs", "packages/modules/haptics/src/spec.rs"):
            self.assertEqual(self.consumers(path), f"{CXX} {SWIFT}".split(), path)

    def test_module_native_sources(self) -> None:
        self.assertEqual(self.consumers("packages/modules/camera/apple/NveCamera.mm"),
                         ["native-modules", "macos-shell", "ios-sim"])
        self.assertEqual(self.consumers("packages/modules/blur/apple/CMakeLists.txt"),
                         ["macos-shell", "ios-sim"])
        self.assertEqual(self.consumers("packages/modules/clipboard/apple/NveClipboardApple.mm"),
                         ["os-modules", "macos-shell", "ios-sim"])
        self.assertEqual(self.consumers("packages/modules/clipboard/apple/Sources/NveClipboardAppleCore/nve_clipboard_apple_core.m"),
                         ["os-modules", "macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/clipboard/apple/Sources/NveClipboardApple/Host.swift"),
                         ["swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/desktop-menu/apple/Sources/NveDesktopMenuAppleCore/nve_desktop_menu_apple_core.m"),
                         ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/blur/apple/Sources/NveBlurAppleCore/nve_blur_apple_core.m"),
                         ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/webview/apple/Sources/NveWebViewAppleCore/nve_webview_apple_core.m"),
                         ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/video/apple/Sources/NveVideoAppleCore/nve_video_apple_core.m"),
                         ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/video/apple/NveVideoApple.mm"),
                         ["macos-shell", "ios-sim"])
        self.assertEqual(self.consumers("packages/modules/video/apple/Sources/NveVideoApple/AppleVideoHost.swift"),
                         ["swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/blur/Package.swift"), ["swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/webview/Package.swift"), ["swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/video/Package.swift"), ["swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/desktop-menu/linux/nve_desktop_menu_linux_sni_core.c"),
                         ["qt-shell", "gtk-shell"])
        self.assertEqual(self.consumers("packages/modules/desktop-menu/windows/nve_desktop_menu_win_core.c"),
                         ["windows-shell", "windows-mingw"])
        self.assertEqual(self.consumers("packages/modules/clipboard/Package.swift"), ["swiftui-kit"])
        self.assertEqual(self.consumers("packages/modules/clipboard/gtk/NveClipboardGtk.cpp"), ["gtk-shell"])
        self.assertEqual(self.consumers("packages/modules/secure-store/linux/NveSecureStoreLinux.cpp"),
                         ["os-modules", "qt-shell", "gtk-shell"])
        self.assertEqual(self.consumers("packages/modules/clipboard/qt/NveClipboardQt.cpp"), ["qt-shell"])
        self.assertEqual(self.consumers("packages/modules/clipboard/windows/NveClipboardWin.cpp"),
                         ["os-modules", "windows-shell", "windows-mingw", "qt-shell"])
        self.assertEqual(self.consumers("packages/modules/secure-store/windows/NveSecureStoreWin.cpp"),
                         ["os-modules", "windows-shell", "windows-mingw", "qt-shell"])
        self.assertEqual(self.consumers("packages/modules/filesystem/windows/NveFilesystemWin.cpp"),
                         ["os-modules", "windows-shell", "windows-mingw", "qt-shell"])
        self.assertEqual(self.consumers("packages/modules/filesystem/linux/NveFilesystemLinux.cpp"),
                         ["os-modules", "qt-shell", "gtk-shell"])
        self.assertEqual(self.consumers("packages/modules/system-env/windows/NveSystemEnvWin.cpp"),
                         ["os-modules", "windows-shell", "windows-mingw", "qt-shell"])
        self.assertEqual(self.consumers("packages/modules/linking/android/jni/NveLinkingAndroid.cpp"),
                         ["android-shell"])
        self.assertEqual(self.consumers("packages/modules/nitro-bridge/android/jni/CMakeLists.txt"),
                         ["android-shell"])
        self.assertEqual(self.consumers("packages/modules/clipboard/CMakeLists.txt"),
                         ["native-modules", "os-modules", "macos-shell", "windows-shell", "windows-mingw", "qt-shell", "gtk-shell"])
        self.assertEqual(self.consumers("packages/modules/canvas/cxx/include/x.hpp"), CXX.split())
        self.assertEqual(self.consumers("packages/modules/canvas/src/lib.rs"), [])

    def test_single_hosts(self) -> None:
        self.assertEqual(self.consumers("hosts/windows-shell/src/a.cpp"), ["windows-shell", "windows-mingw"])
        self.assertEqual(self.consumers("hosts/ios-shell/x.mm"), ["ios-sim"])
        self.assertEqual(self.consumers("hosts/swiftui-kit/Package.swift"), ["swiftui-kit"])
        self.assertEqual(self.consumers("hosts/android-shell/CMakeLists.txt"), ["android-shell"])
        self.assertEqual(self.consumers("hosts/web-shell/src/wasm_api.rs"), ["web-shell"])

    def test_rust_docs_and_prefix_lookalikes_have_no_consumers(self) -> None:
        self.assertEqual(self.consumers("docs/BACKLOG.md", "packages/core/engine/src/lib.rs",
                                        "packages/core/host-cxx-notes.md", "hosts/apple-commonx/a.mm",
                                        "examples/studio-workspace/tests/studio_layout_tests.rs"), [])

    def test_cli_never_reads_past_its_dispatch(self) -> None:
        # A gate run outlives edits to the script; bash must not read on into the rewritten file.
        with tempfile.TemporaryDirectory() as tmp:
            copy = Path(tmp) / "land-check.sh"
            copy.write_text(SCRIPT.read_text() + "\necho READ_PAST_DISPATCH\nexit 7\n")
            for args, status in ((["consumers-of", "hosts/ios-shell/a.mm"], 0), (["bogus"], 2)):
                out = subprocess.run([BASH, str(copy), *args], capture_output=True, text=True, timeout=30, check=False)
                self.assertNotIn("READ_PAST_DISPATCH", out.stdout + out.stderr, args)
                self.assertEqual(out.returncode, status, args)

    def test_deduplicated_in_run_order_and_spaces_in_paths(self) -> None:
        self.assertEqual(self.consumers("hosts/swiftui-kit/a b.swift", "hosts/macos-shell/x y.mm",
                                        "hosts/apple-common/z.mm", "hosts/ios-shell/q.mm"),
                         ["macos-shell", "ios-sim", "swiftui-kit"])
        self.assertEqual(self.consumers(), [])


class SuiteMissingTest(unittest.TestCase):
    def missing(self, suite: str, path: str, os_name: str = "Darwin") -> str:
        body = (f'REPO_ROOT="{SCRIPT.parent.parent}"; land_source_suites; OS_NAME={os_name}; PATH="{path}"; '
                f'land_suite_missing {suite} || printf OK')
        return _bash(body).stdout

    def test_reports_missing_tools(self) -> None:
        empty = tempfile.mkdtemp()
        self.assertEqual(self.missing("host-swift", empty), "swift not found")
        self.assertEqual(self.missing("windows-shell", empty), "cmake not found")
        self.assertEqual(self.missing("host-cxx", empty), "cmake not found")
        self.assertEqual(self.missing("macos-shell", empty, "Linux"), "requires macOS")
        self.assertEqual(self.missing("ios-sim", empty, "Linux"), "requires macOS")
        self.assertIn("windows-shell builds it", self.missing("windows-mingw", empty, "MINGW64_NT-10.0"))
        self.assertEqual(self.missing("web-shell", empty), "rustup or wasm32-unknown-unknown target not found")
        self.assertEqual(self.missing("nope", empty), "unknown suite nope")


class GitRepoTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name).resolve()
        self.repo = self.tmp / "repo"
        self.repo.mkdir()
        _git(self.repo, "init", "-q", "-b", "main")
        self.c1 = _commit(self.repo, "docs/a.md", "1")
        self.c2 = _commit(self.repo, "hosts/apple-common/x.mm", "2")

    def tearDown(self) -> None:
        self._tmp.cleanup()


class HookTest(GitRepoTest):
    """`land_hook` with `land_run` stubbed: which pushes are checked, and against which base."""

    def hook(self, stdin: str, run_status: int = 0) -> subprocess.CompletedProcess[str]:
        body = f'land_run() {{ echo "RUN $1 base=$2"; return {run_status}; }}\nland_hook origin'
        return _bash(body, cwd=self.repo, stdin=stdin)

    def test_only_main_is_checked(self) -> None:
        out = self.hook(f"refs/heads/x {self.c2} refs/heads/feature {ZERO}\n"
                        f"refs/tags/v1 {self.c2} refs/tags/v1 {ZERO}\n")
        self.assertEqual(out.returncode, 0)
        self.assertEqual(out.stdout, "")

    def test_known_remote_tip_is_the_base(self) -> None:
        out = self.hook(f"refs/heads/main {self.c2} refs/heads/main {self.c1}\n")
        self.assertEqual(out.stdout.strip(), f"RUN {self.c2} base={self.c1}")

    def test_unknown_remote_tip_falls_back_to_tracking_merge_base(self) -> None:
        _git(self.repo, "update-ref", "refs/remotes/origin/main", self.c1)
        out = self.hook(f"HEAD {self.c2} refs/heads/main {'1' * 40}\n")
        self.assertEqual(out.stdout.strip(), f"RUN {self.c2} base={self.c1}")

    def test_new_main_without_tracking_ref_checks_everything(self) -> None:
        out = self.hook(f"refs/heads/main {self.c2} refs/heads/main {ZERO}\n")
        self.assertEqual(out.stdout.strip(), f"RUN {self.c2} base=")

    def test_deletion_and_noop_pushes_are_skipped(self) -> None:
        out = self.hook(f"(delete) {ZERO} refs/heads/main {self.c1}\n"
                        f"refs/heads/main {self.c1} refs/heads/main {self.c1}\n")
        self.assertEqual(out.stdout, "")

    def test_failure_refuses_the_push(self) -> None:
        out = self.hook(f"refs/heads/main {self.c2} refs/heads/main {self.c1}\n", run_status=1)
        self.assertEqual(out.returncode, 1)
        self.assertIn("push to main refused", out.stderr)

    def test_plan_selects_changed_consumers(self) -> None:
        body = (f'REPO_ROOT="{SCRIPT.parent.parent}"; land_source_suites; OS_NAME=Darwin\n'
                f'land_suite_missing() {{ [ "$1" = ios-sim ] && printf "no sdk"; }}\n'
                f'land_plan {self.c1} {self.c2}; printf "run=[%s]\\nskip=[%s]" "$LAND_RUN" "$LAND_SKIP"')
        self.assertEqual(_bash(body, cwd=self.repo).stdout, "run=[ macos-shell swiftui-kit]\nskip=[ios-sim: no sdk\n]")
        body = body.replace(f"land_plan {self.c1}", "land_plan ''")
        self.assertIn("run=[ host-cxx native-modules os-modules macos-shell windows-shell", _bash(body, cwd=self.repo).stdout)


class PrePushHookTest(GitRepoTest):
    """`scripts/hooks/pre-push` feeds the same ref lines to the placement guard and the landing gate."""

    HOOK = SCRIPT.parent / "hooks" / "pre-push"

    def push(self, stdin: str, cargo_status: int = 0, land_status: int = 0) -> subprocess.CompletedProcess[str]:
        (self.repo / "scripts").mkdir(exist_ok=True)
        land = self.repo / "scripts" / "land-check.sh"
        land.write_text(f'#!/bin/sh\necho "land $*"; sed "s/^/land-ref /"; exit {land_status}\n')
        land.chmod(0o755)
        bin_dir = self.tmp / "bin"
        bin_dir.mkdir(exist_ok=True)
        cargo = bin_dir / "cargo"
        cargo.write_text(f'#!/bin/sh\necho "cargo $NVE_PLACEMENT_BASE..$NVE_PLACEMENT_HEAD"; exit {cargo_status}\n')
        cargo.chmod(0o755)
        env = {**os.environ, "PATH": f"{bin_dir}:{os.environ['PATH']}"}
        return subprocess.run([str(self.HOOK), "origin", "git@x:y.git"], cwd=self.repo, input=stdin,
                              capture_output=True, text=True, env=env, timeout=30, check=False)

    def test_both_gates_get_the_refs(self) -> None:
        line = f"refs/heads/main {self.c2} refs/heads/main {self.c1}"
        out = self.push(line + "\n")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(out.stdout.splitlines(),
                         [f"cargo {self.c1}..{self.c2}", "land hook origin git@x:y.git", f"land-ref {line}"])

    def test_either_gate_refuses_the_push_and_both_run(self) -> None:
        line = f"refs/heads/main {self.c2} refs/heads/main {self.c1}\n"
        out = self.push(line, cargo_status=1)
        self.assertEqual(out.returncode, 1)
        self.assertIn("land hook", out.stdout)
        self.assertEqual(self.push(line, land_status=1).returncode, 1)

    def test_other_branches_skip_the_placement_guard(self) -> None:
        out = self.push(f"refs/heads/x {self.c2} refs/heads/x {ZERO}\n")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertNotIn("cargo", out.stdout)


class SnapshotAndLockTest(GitRepoTest):
    def test_snapshot_follows_the_commit_and_ignores_inherited_git_dir(self) -> None:
        snap = self.tmp / "snap"
        other = self.tmp / "other"
        other.mkdir()
        _git(other, "init", "-q")
        (other / "keep.txt").write_text("dirty")
        # A hook inherits GIT_DIR; sourcing land-check.sh must drop it before `git -C <snapshot>`.
        env = {**os.environ, "GIT_DIR": str(other / ".git"), "GIT_WORK_TREE": str(other)}
        out = _bash(f'land_snapshot "{snap}" {self.c1} && land_snapshot "{snap}" {self.c2}', cwd=self.repo, env=env)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(_git(snap, "rev-parse", "HEAD"), self.c2)
        self.assertTrue((snap / "hosts/apple-common/x.mm").exists())
        self.assertEqual((other / "keep.txt").read_text(), "dirty")
        # Tracked edits in the snapshot are discarded; a broken snapshot is recreated.
        (snap / "docs/a.md").write_text("edited")
        _bash(f'land_snapshot "{snap}" {self.c2}', cwd=self.repo)
        self.assertEqual((snap / "docs/a.md").read_text(), "1")
        (snap / ".git").unlink()
        out = _bash(f'land_snapshot "{snap}" {self.c1}', cwd=self.repo)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn("recreating", out.stderr)
        self.assertEqual(_git(snap, "rev-parse", "HEAD"), self.c1)

    def test_lock_steals_from_dead_holder(self) -> None:
        lock = self.tmp / "lock"
        lock.mkdir()
        dead = subprocess.run([BASH, "-c", "echo $$"], capture_output=True, text=True, check=True).stdout.strip()
        (lock / "pid").write_text(dead)
        out = _bash(f'land_lock "{lock}" && cat "{lock}/pid" && echo " $$"')
        pid, shell = out.stdout.split()
        self.assertEqual(pid, shell)
        self.assertIn("stale lock", out.stderr)

    def test_lock_steals_old_pidless_lock_and_waits_for_live_holder(self) -> None:
        lock = self.tmp / "lock"
        lock.mkdir()
        os.utime(lock, (0, 0))
        self.assertEqual(_bash(f'land_lock "{lock}"').returncode, 0)
        holder = subprocess.Popen(["sleep", "30"])
        try:
            (lock / "pid").write_text(str(holder.pid))
            with self.assertRaises(subprocess.TimeoutExpired):
                subprocess.run([BASH, "-c", f'source "{SCRIPT}"; land_lock "{lock}"'], capture_output=True,
                               timeout=3, check=False)
        finally:
            holder.kill()
            holder.wait()
        self.assertEqual(_bash(f'land_lock "{lock}"').returncode, 0)


if __name__ == "__main__":
    unittest.main()
