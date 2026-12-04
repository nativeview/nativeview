"""Self-contained unit tests for Greenfield Release Bundle 1 scripts."""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
HOMEBREW_SCRIPT = SCRIPTS_DIR / "update-homebrew-formula.py"
SWIFT_MIRROR_SCRIPT = SCRIPTS_DIR / "stage-swift-mirror.py"
PACKAGE_SDK_SCRIPT = SCRIPTS_DIR / "package-sdk.sh"
BUILD_XCF_SCRIPT = SCRIPTS_DIR / "build-xcframework.sh"
INSTALLER_SH_SCRIPT = SCRIPTS_DIR / "installers/nativeview-installer.sh"
INSTALLER_PS1_SCRIPT = SCRIPTS_DIR / "installers/nativeview-installer.ps1"
UPSTREAM_DIOXUS_SCRIPT = SCRIPTS_DIR / "check-upstream-dioxus.sh"

BUNDLE1_FILES: tuple[Path, ...] = (
    PACKAGE_SDK_SCRIPT,
    BUILD_XCF_SCRIPT,
    SWIFT_MIRROR_SCRIPT,
    INSTALLER_SH_SCRIPT,
    INSTALLER_PS1_SCRIPT,
    HOMEBREW_SCRIPT,
    UPSTREAM_DIOXUS_SCRIPT,
    Path(__file__).resolve(),
)

# Dynamically constructed retired 3-letter prefix so this test file also contains zero literal hits.
_LEGACY_LOW = "n" + "ve"
_LEGACY_CAP = "N" + "ve"
_LEGACY_UP = "N" + "VE"

CNV_ABI_HEADERS: tuple[str, ...] = (
    "nv_abi.generated.h",
    "nv_tables.generated.h",
    "nv_runtime_abi.generated.h",
    "nv_wire_c11.generated.h",
    "nv_app_scene_policy.generated.h",
)

EXPECTED_WAVE1_SWIFT_PRODUCTS: tuple[str, ...] = (
    "CNvAbi",
    "NativeViewHost",
    "NativeViewHostAbi",
    "NativeViewAppleCore",
    "NativeViewSwiftUI",
    "NativeViewAppSceneApple",
    "NativeViewAppleImageCore",
    "NativeViewCameraApple",
    "NativeViewCameraAppleCore",
    "NativeViewChartsApple",
    "NativeViewClipboardApple",
    "NativeViewDateTextApple",
    "NativeViewDesktopMenuApple",
    "NativeViewFilesystemApple",
    "NativeViewGaugeApple",
    "NativeViewHapticsApple",
    "NativeViewImageApple",
    "NativeViewImageSwiftUI",
    "NativeViewLinkingApple",
    "NativeViewLinkingTables",
    "NativeViewMediaFit",
    "NativeViewProgressApple",
    "NativeViewSecureStoreApple",
    "NativeViewSvgApple",
    "NativeViewSvgAppleCore",
    "NativeViewSvgSwiftUI",
    "NativeViewSystemEnvApple",
    "NativeViewTextInputApple",
    "NativeViewTextInputSwiftUI",
    "NativeViewToggleApple",
    "NativeViewWidgetsHostApple",
    "NativeViewWidgetsProviderApple",
    "NativeViewStandardSwift",
)


def _find_legacy_prefix_hits(text: str) -> list[str]:
    """Boundary-aware scan matching docs/design/rename-spec.md §2."""
    hits: list[str] = []
    for token, kind in ((_LEGACY_LOW, "low"), (_LEGACY_CAP, "cap"), (_LEGACY_UP, "up")):
        start = 0
        while True:
            idx = text.find(token, start)
            if idx == -1:
                break
            end = idx + len(token)
            prev_ch = text[idx - 1] if idx > 0 else ""
            next_ch = text[end] if end < len(text) else ""
            if kind == "up":
                ok = ((not prev_ch.isalpha()) or prev_ch in ("D", "C")) and (not next_ch.isalpha())
            elif kind == "cap":
                ok = ((not prev_ch.isalpha()) or prev_ch.islower() or prev_ch in ("C", "T", "m")) and (not next_ch.islower())
            else:
                ok = (not prev_ch.isalpha()) and prev_ch != "\\" and (not next_ch.islower())
            if ok:
                hits.append(text[max(0, idx - 12) : min(len(text), end + 12)])
            start = end
    return hits


def _create_mock_swift_repo(root: Path) -> None:
    """Create a canonical post-rename synthetic monorepo tree for SwiftPM mirror tests."""
    gen_dir = root / "packages/core/host-cxx/include/nv/generated"
    gen_dir.mkdir(parents=True)
    for hdr in CNV_ABI_HEADERS:
        (gen_dir / hdr).write_text(f"#pragma once\n#define NV_ABI_VERSION 1\n", encoding="utf-8")

    source_dirs = [
        "packages/core/host-swift/Sources/NativeViewHost",
        "packages/core/host-swift/Sources/NativeViewHostAbi",
        "packages/backends/apple/Sources/NativeViewAppleCore/include",
        "packages/backends/swiftui/Sources/NativeViewSwiftUI",
        "packages/modules/svg/apple/Sources/NativeViewSvgAppleCore/include",
        "packages/modules/svg/apple/Sources/NativeViewSvgApple",
        "packages/modules/svg/swiftui/Sources/NativeViewSvgSwiftUI",
        "packages/modules/widgets/apple/Sources/NativeViewWidgetsHostApple",
        "packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple",
        "packages/modules/adaptive-paint/apple/Sources/NativeViewAdaptivePaintApple",
        "packages/modules/linking/apple/Sources/NativeViewLinkingTables",
        "packages/modules/media-fit/apple/Sources/NativeViewMediaFit",
        "packages/modules/image/apple/Sources/NativeViewAppleImageCore/include",
        "packages/modules/image/apple/Sources/NativeViewImageApple",
        "packages/modules/image/swiftui/Sources/NativeViewImageSwiftUI",
        "packages/modules/text-input/apple/Sources/NativeViewTextInputApple",
        "packages/modules/text-input/swiftui/Sources/NativeViewTextInputSwiftUI",
        "packages/packs/standard-swift/Sources/NativeViewStandardSwift",
    ]
    for mod, pascal in (
        ("app-scene", "AppScene"), ("camera", "Camera"), ("clipboard", "Clipboard"),
        ("desktop-menu", "DesktopMenu"), ("filesystem", "Filesystem"), ("haptics", "Haptics"),
        ("linking", "Linking"), ("secure-store", "SecureStore"), ("system-env", "SystemEnv"),
    ):
        source_dirs.append(f"packages/modules/{mod}/apple/Sources/NativeView{pascal}AppleCore")
        source_dirs.append(f"packages/modules/{mod}/apple/Sources/NativeView{pascal}Apple")
    for mod, pascal in (
        ("charts", "Charts"), ("date-text", "DateText"), ("gauge", "Gauge"),
        ("progress", "Progress"), ("toggle", "Toggle"),
    ):
        source_dirs.append(f"packages/modules/{mod}/apple/Sources/NativeView{pascal}Apple")
        source_dirs.append(f"packages/modules/{mod}/swiftui/Sources/NativeView{pascal}SwiftUI")

    for rel in source_dirs:
        d = root / rel
        d.mkdir(parents=True, exist_ok=True)
        if rel.endswith("/include"):
            (d / "stub.h").write_text("#pragma once\n", encoding="utf-8")
            (d.parent / "stub.m").write_text('#include "stub.h"\n', encoding="utf-8")
        else:
            (d / "Stub.swift").write_text("public enum Stub {}\n", encoding="utf-8")

    (root / "packages/modules/linking/apple/Sources/NativeViewLinkingApple/LinkingHybridSpec.generated.swift").write_text(
        "public let nvLinkingServiceId: UInt32 = 0x0013\n", encoding="utf-8"
    )
    hybrid_mods = (
        ("app-scene", "AppScene", "app_scene", "NV_MOD_APP_SCENE_SERVICE_ID", (
            "nv_app_scene_surface_policy.generated.h",
            "app_scene_policy.h",
        )),
        ("camera", "Camera", "camera", "NV_MOD_CAMERA_SERVICE_ID", (
            "nv_camera_policy.generated.h",
        )),
        ("clipboard", "Clipboard", "clipboard", "NV_MOD_CLIPBOARD_SERVICE_ID", ()),
        ("desktop-menu", "DesktopMenu", "desktop_menu", "NV_MOD_DESKTOP_MENU_SERVICE_ID", ()),
        ("filesystem", "Filesystem", "filesystem", "NV_MOD_FILESYSTEM_SERVICE_ID", ()),
        ("haptics", "Haptics", "haptics", "NV_MOD_HAPTICS_SERVICE_ID", ()),
        ("linking", "Linking", "linking", "NV_MOD_LINKING_SERVICE_ID", ()),
        ("secure-store", "SecureStore", "secure_store", "NV_MOD_SECURE_STORE_SERVICE_ID", ()),
        ("system-env", "SystemEnv", "system_env", "NV_MOD_SYSTEM_ENV_SERVICE_ID", ()),
    )
    for mod, pascal, snake, macro, extras in hybrid_mods:
        hdr_dir = root / f"packages/modules/{mod}/cxx/include/nv/{snake}"
        hdr_dir.mkdir(parents=True, exist_ok=True)
        (hdr_dir / f"{pascal}HybridAbi.generated.h").write_text(
            f"#pragma once\n#define {macro} 0x0010u\n", encoding="utf-8"
        )
        (hdr_dir / f"{pascal}HybridWire.generated.h").write_text(
            "#pragma once\n", encoding="utf-8"
        )
        for extra in extras:
            (hdr_dir / extra).write_text("#pragma once\n", encoding="utf-8")

    widgets_abi_dir = root / "packages/modules/widgets/cxx/include/nv/widgets"
    widgets_abi_dir.mkdir(parents=True, exist_ok=True)
    (widgets_abi_dir / "WidgetsHybridAbi.generated.h").write_text(
        "#pragma once\n#define NV_MOD_WIDGETS_HOST_SERVICE_ID 0x001Du\n", encoding="utf-8"
    )
    widgets_inc = root / "packages/modules/widgets/include"
    widgets_inc.mkdir(parents=True)
    (widgets_inc / "nv_widgets_scene.h").write_text("#pragma once\n", encoding="utf-8")

    for l1 in ("webview", "video", "canvas", "blur"):
        l1_dir = root / f"packages/modules/{l1}/apple/Sources/NativeView{l1.title()}Apple"
        l1_dir.mkdir(parents=True)
        (l1_dir / "L1.swift").write_text("public enum ExcludedL1 {}\n", encoding="utf-8")

    (root / "LICENSE.md").write_text("MIT License\n", encoding="utf-8")


class HomebrewFormulaUpdaterTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _write_checksums(self, ext: str = ".tar.xz", omit: set[str] | None = None) -> Path:
        omit = omit or set()
        entries = [
            ("aarch64-apple-darwin", "a" * 64),
            ("x86_64-apple-darwin", "b" * 64),
            ("aarch64-unknown-linux-gnu", "c" * 64),
            ("x86_64-unknown-linux-gnu", "d" * 64),
        ]
        sums = self.tmp / "SHA256SUMS.txt"
        sums.write_text(
            "\n".join(f"{sha}  nv-v0.1.0-{triple}{ext}" for triple, sha in entries if triple not in omit) + "\n",
            encoding="utf-8",
        )
        return sums

    def _run(self, sums: Path, out: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(HOMEBREW_SCRIPT), "--version", "0.1.0", "--checksums", str(sums), "--out", str(out)],
            capture_output=True, text=True, check=False,
        )

    def test_renders_all_four_platforms_and_is_idempotent(self) -> None:
        sums = self._write_checksums(".tar.xz")
        out = self.tmp / "Formula/nativeview.rb"
        res1 = self._run(sums, out)
        self.assertEqual(res1.returncode, 0, msg=res1.stderr)
        content1 = out.read_text(encoding="utf-8")

        self.assertIn("class Nativeview < Formula", content1)
        self.assertIn('version "0.1.0"', content1)
        self.assertIn('license any_of: ["MIT", "Apache-2.0"]', content1)
        for triple, ch in (
            ("aarch64-apple-darwin", "a"),
            ("x86_64-apple-darwin", "b"),
            ("aarch64-unknown-linux-gnu", "c"),
            ("x86_64-unknown-linux-gnu", "d"),
        ):
            self.assertIn(f"nv-v0.1.0-{triple}.tar.xz", content1)
            self.assertIn(f'sha256 "{ch * 64}"', content1)
        self.assertIn('bin.install "nv"', content1)

        res2 = self._run(sums, out)
        self.assertEqual(res2.returncode, 0, msg=res2.stderr)
        self.assertIn("up-to-date", res2.stdout)
        self.assertEqual(out.read_text(encoding="utf-8"), content1)

    def test_accepts_tar_gz_archives(self) -> None:
        out = self.tmp / "Formula/nativeview.rb"
        res = self._run(self._write_checksums(".tar.gz"), out)
        self.assertEqual(res.returncode, 0, msg=res.stderr)
        self.assertIn("nv-v0.1.0-aarch64-apple-darwin.tar.gz", out.read_text(encoding="utf-8"))

    def test_fails_loudly_when_checksum_missing(self) -> None:
        out = self.tmp / "Formula/nativeview.rb"
        res = self._run(self._write_checksums(".tar.xz", omit={"aarch64-unknown-linux-gnu"}), out)
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("aarch64-unknown-linux-gnu", res.stderr)
        self.assertFalse(out.exists())


class SwiftMirrorStageTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.repo = self.tmp / "repo"
        _create_mock_swift_repo(self.repo)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_stage_with_explicit_url_and_checksum(self) -> None:
        out = self.tmp / "swift-mirror"
        checksum = "e" * 64
        url = "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip"

        res = subprocess.run(
            [
                sys.executable, str(SWIFT_MIRROR_SCRIPT),
                "--version", "0.1.0",
                "--xcframework-url", url,
                "--xcframework-checksum", checksum,
                "--repo-root", str(self.repo),
                "--out", str(out),
            ],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(res.returncode, 0, msg=res.stderr)

        pkg = (out / "Package.swift").read_text(encoding="utf-8")
        self.assertTrue(pkg.startswith("// swift-tools-version: 6.0\n"))
        self.assertIn("platforms: [.iOS(.v16), .macOS(.v13)]", pkg)

        found_products = re.findall(r'\.library\(name:\s*"([^"]+)"', pkg)
        self.assertEqual(len(found_products), 33)
        self.assertEqual(tuple(found_products), EXPECTED_WAVE1_SWIFT_PRODUCTS)
        # P0-7: CameraHybridAbi must stage and export nv_camera_policy.generated.h
        cam_policy = out / "Sources/CameraHybridAbi/include/nv/camera/nv_camera_policy.generated.h"
        self.assertTrue(cam_policy.is_file())
        cam_mm = (out / "Sources/CameraHybridAbi/include/module.modulemap").read_text(encoding="utf-8")
        self.assertIn("nv/camera/nv_camera_policy.generated.h", cam_mm)

        self.assertEqual(len(re.findall(r"\.binaryTarget\(", pkg)), 1)
        self.assertIn('name: "NvRuntime"', pkg)
        self.assertIn(f'url: "{url}"', pkg)
        self.assertIn(f'checksum: "{checksum}"', pkg)

        mm_path = out / "Sources/CNvAbi/include/module.modulemap"
        self.assertTrue(mm_path.is_file())
        mm_text = mm_path.read_text(encoding="utf-8")
        self.assertIn("module CNvAbi [system]", mm_text)
        for hdr in CNV_ABI_HEADERS:
            self.assertIn(hdr, mm_text)
            self.assertTrue((out / "Sources/CNvAbi/include/nv/generated" / hdr).is_file())

        cnv_defs = sum(
            1 for mm in out.rglob("module.modulemap")
            if re.search(r"^\s*module\s+CNvAbi\b", mm.read_text(encoding="utf-8"), re.MULTILINE)
        )
        self.assertEqual(cnv_defs, 1)

        all_names = re.findall(r'name:\s*"([^"]+)"', pkg)
        for l1 in ("webview", "video", "canvas", "blur"):
            self.assertFalse(any(l1 in n.lower() for n in all_names))
            self.assertFalse(any(l1 in p.name.lower() for p in (out / "Sources").iterdir()))

        self.assertTrue((out / "Sources/NativeViewLinkingApple/LinkingHybridSpec.generated.swift").is_file())
        self.assertTrue((out / "README.md").is_file())
        self.assertTrue((out / "LICENSE").is_file())

        if shutil.which("swift"):
            dump = subprocess.run(
                ["swift", "package", "dump-package"],
                cwd=str(out), capture_output=True, text=True, check=False,
            )
            self.assertEqual(dump.returncode, 0, msg=dump.stderr)
            dumped = json.loads(dump.stdout)
            self.assertEqual(tuple(p["name"] for p in dumped["products"]), EXPECTED_WAVE1_SWIFT_PRODUCTS)
            binaries = [t for t in dumped["targets"] if t.get("type") == "binary"]
            self.assertEqual([(b["name"], b["checksum"]) for b in binaries], [("NvRuntime", checksum)])
            targets_by_name = {t["name"]: t for t in dumped["targets"]}
            provider_deps = {
                dep["byName"][0]
                for dep in targets_by_name["NativeViewWidgetsProviderApple"]["dependencies"]
                if "byName" in dep
            }
            self.assertIn("NativeViewLinkingTables", provider_deps)
            self.assertNotIn("NativeViewLinkingApple", provider_deps)
            self.assertNotIn("NativeViewHostAbi", provider_deps)
            self.assertNotIn("NvRuntime", provider_deps)

    def test_stage_with_xcframework_zip_auto_checksum_and_url(self) -> None:
        zip_file = self.tmp / "NvRuntime.xcframework.zip"
        payload = b"deterministic-xcframework-zip-bytes"
        zip_file.write_bytes(payload)
        expected_sha = hashlib.sha256(payload).hexdigest()

        out = self.tmp / "swift-mirror-zip"
        res = subprocess.run(
            [
                sys.executable, str(SWIFT_MIRROR_SCRIPT),
                "--version", "0.2.0",
                "--xcframework-zip", str(zip_file),
                "--repo-root", str(self.repo),
                "--out", str(out),
            ],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(res.returncode, 0, msg=res.stderr)

        pkg = (out / "Package.swift").read_text(encoding="utf-8")
        self.assertIn(
            'url: "https://github.com/nativeview/nativeview/releases/download/v0.2.0/NvRuntime.xcframework.zip"',
            pkg,
        )
        self.assertIn(f'checksum: "{expected_sha}"', pkg)

    def test_fails_loudly_on_missing_required_hybrid_or_m6_targets(self) -> None:
        # P0-7 / P1-6: removing camera policy header must fail loudly.
        (self.repo / "packages/modules/camera/cxx/include/nv/camera/nv_camera_policy.generated.h").unlink()
        res = subprocess.run(
            [
                sys.executable, str(SWIFT_MIRROR_SCRIPT),
                "--version", "0.1.0",
                "--xcframework-url", "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip",
                "--xcframework-checksum", "a" * 64,
                "--repo-root", str(self.repo),
                "--out", str(self.tmp / "out-missing-cam-policy"),
            ],
            capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("nv_camera_policy.generated.h", res.stderr)

        # Restore camera policy header and remove required CNvWidgetsScene header -> must fail loudly.
        (self.repo / "packages/modules/camera/cxx/include/nv/camera/nv_camera_policy.generated.h").write_text(
            "#pragma once\n", encoding="utf-8"
        )
        (self.repo / "packages/modules/widgets/include/nv_widgets_scene.h").unlink()
        res2 = subprocess.run(
            [
                sys.executable, str(SWIFT_MIRROR_SCRIPT),
                "--version", "0.1.0",
                "--xcframework-url", "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip",
                "--xcframework-checksum", "a" * 64,
                "--repo-root", str(self.repo),
                "--out", str(self.tmp / "out-missing-widgets-scene"),
            ],
            capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(res2.returncode, 0)
        self.assertIn("CNvWidgetsScene", res2.stderr)

        # Restore widgets scene and remove required M6 NativeViewImageSwiftUI -> must fail loudly.
        (self.repo / "packages/modules/widgets/include/nv_widgets_scene.h").write_text("#pragma once\n", encoding="utf-8")
        shutil.rmtree(self.repo / "packages/modules/image/swiftui/Sources/NativeViewImageSwiftUI")
        res3 = subprocess.run(
            [
                sys.executable, str(SWIFT_MIRROR_SCRIPT),
                "--version", "0.1.0",
                "--xcframework-url", "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip",
                "--xcframework-checksum", "a" * 64,
                "--repo-root", str(self.repo),
                "--out", str(self.tmp / "out-missing-m6-image"),
            ],
            capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(res3.returncode, 0)
        self.assertIn("NativeViewImageSwiftUI", res3.stderr)


class PackageSdkAndInstallerTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    @unittest.skipUnless(shutil.which("zstd"), "zstd not installed")
    def test_package_sdk_skip_codegen_layout_exclusions_and_determinism(self) -> None:
        repo = self.tmp / "sdk-repo"
        (repo / "cxx/cmake").mkdir(parents=True)
        (repo / "cxx/cmake/nativeviewConfig.cmake").write_text("# config\n", encoding="utf-8")
        (repo / "packages/core/host-cxx/include/nv/generated").mkdir(parents=True)
        (repo / "packages/core/host-cxx/include/nv/generated/nv_abi.generated.h").write_text(
            "#pragma once\n", encoding="utf-8"
        )
        (repo / "hosts/macos-shell").mkdir(parents=True)
        (repo / "hosts/macos-shell/CMakeLists.txt").write_text("# macos\n", encoding="utf-8")
        (repo / "hosts/skia-shell").mkdir(parents=True)
        (repo / "hosts/skia-shell/Cargo.toml").write_text("# excluded\n", encoding="utf-8")
        (repo / "packages/backends/qt").mkdir(parents=True)
        (repo / "packages/backends/qt/CMakeLists.txt").write_text("# qt\n", encoding="utf-8")
        (repo / "packages/modules/clipboard/cxx").mkdir(parents=True)
        (repo / "packages/modules/clipboard/cxx/clip.generated.h").write_text("#pragma once\n", encoding="utf-8")
        (repo / "packages/modules/clipboard/e2e").mkdir(parents=True)
        (repo / "packages/modules/clipboard/e2e/skip.txt").write_text("excluded\n", encoding="utf-8")
        for l1 in ("canvas", "video", "webview", "blur", "storage", "web-element", "layout-yoga", "nitro-bridge"):
            (repo / f"packages/modules/{l1}").mkdir(parents=True)
            (repo / f"packages/modules/{l1}/excluded.txt").write_text("excluded\n", encoding="utf-8")

        out1 = self.tmp / "sdk-out-1"
        out2 = self.tmp / "sdk-out-2"
        for out in (out1, out2):
            res = subprocess.run(
                [
                    str(PACKAGE_SDK_SCRIPT), "--version", "0.1.0", "--out", str(out),
                    "--repo-root", str(repo), "--skip-codegen", "--git-sha", "0123456789abcdef",
                ],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(res.returncode, 0, msg=res.stderr)

        gz1 = out1 / "nativeview-sdk-v0.1.0.tar.gz"
        zst1 = out1 / "nativeview-sdk-v0.1.0.tar.zst"
        self.assertTrue(gz1.is_file() and zst1.is_file())
        self.assertEqual(
            (out1 / "nativeview-sdk-v0.1.0.tar.gz.sha256").read_text(encoding="utf-8"),
            (out2 / "nativeview-sdk-v0.1.0.tar.gz.sha256").read_text(encoding="utf-8"),
        )
        self.assertEqual(
            (out1 / "nativeview-sdk-v0.1.0.tar.zst.sha256").read_text(encoding="utf-8"),
            (out2 / "nativeview-sdk-v0.1.0.tar.zst.sha256").read_text(encoding="utf-8"),
        )

        with tarfile.open(gz1, "r:gz") as tf:
            names = tf.getnames()
            self.assertIn("nativeview-sdk-v0.1.0/sdk-manifest.json", names)
            self.assertIn("nativeview-sdk-v0.1.0/generated-files.sha256", names)
            self.assertNotIn("nativeview-sdk-v0.1.0/hosts/skia-shell/Cargo.toml", names)
            self.assertFalse(any("/e2e/" in n for n in names))
            for l1 in ("canvas", "video", "webview", "blur", "storage", "web-element", "layout-yoga", "nitro-bridge"):
                self.assertFalse(any(f"packages/modules/{l1}" in n for n in names))

            manifest_f = tf.extractfile("nativeview-sdk-v0.1.0/sdk-manifest.json")
            assert manifest_f is not None
            manifest = json.loads(manifest_f.read().decode("utf-8"))
            self.assertEqual(manifest["schema_version"], 1)
            self.assertEqual(manifest["version"], "0.1.0")
            self.assertTrue(manifest["prebuilt_codegen"])
            self.assertEqual(manifest["cmake_config"], "CMakeLists.txt")
            self.assertEqual(manifest["generated_sha256_file"], "generated-files.sha256")
            self.assertEqual(manifest["generated_files_manifest"], "generated-files.sha256")

    def test_installer_local_file_install_and_checksum_failure(self) -> None:
        triple_map = {
            ("Darwin", "arm64"): "aarch64-apple-darwin",
            ("Darwin", "x86_64"): "x86_64-apple-darwin",
            ("Linux", "x86_64"): "x86_64-unknown-linux-gnu",
            ("Linux", "aarch64"): "aarch64-unknown-linux-gnu",
        }
        triple = triple_map.get((os.uname().sysname, os.uname().machine))
        if triple is None:
            self.skipTest("unsupported host platform for installer test")

        release_dir = self.tmp / "releases/v0.1.0"
        release_dir.mkdir(parents=True)
        fake_nv = self.tmp / "nv"
        fake_nv.write_text("#!/bin/sh\necho nv 0.1.0\n", encoding="utf-8")
        fake_nv.chmod(0o755)

        archive_name = f"nv-v0.1.0-{triple}.tar.gz"
        archive_path = release_dir / archive_name
        with tarfile.open(archive_path, "w:gz") as tf:
            tf.add(fake_nv, arcname="nv")

        good_sha = hashlib.sha256(archive_path.read_bytes()).hexdigest()
        (release_dir / "SHA256SUMS.txt").write_text(f"{good_sha}  {archive_name}\n", encoding="utf-8")

        install_dir = self.tmp / "bin"
        base_url = f"file://{(self.tmp / 'releases').as_posix()}"
        res = subprocess.run(
            [str(INSTALLER_SH_SCRIPT), "--version", "0.1.0", "--install-dir", str(install_dir), "--base-url", base_url],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(res.returncode, 0, msg=res.stderr)
        self.assertEqual(subprocess.check_output([str(install_dir / "nv")], text=True).strip(), "nv 0.1.0")

        (release_dir / "SHA256SUMS.txt").write_text(f"{'0' * 64}  {archive_name}\n", encoding="utf-8")
        bad_res = subprocess.run(
            [str(INSTALLER_SH_SCRIPT), "--version", "0.1.0", "--install-dir", str(self.tmp / "bin-bad"), "--base-url", base_url],
            capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(bad_res.returncode, 0)
        self.assertIn("SHA-256 verification failed", bad_res.stderr)

    @unittest.skipUnless(shutil.which("zstd"), "zstd not installed")
    def test_package_sdk_artifacts_dir_hashes_and_missing_failure(self) -> None:
        # P0-1: --artifacts-dir (and NV_RELEASE_ARTIFACTS_DIR) populates all 13 prebuilt hashes
        # and fails loudly if any required artifact is missing.
        repo = self.tmp / "sdk-art-repo"
        (repo / "cxx/cmake").mkdir(parents=True)
        (repo / "cxx/cmake/nativeviewConfig.cmake").write_text("# config\n", encoding="utf-8")
        (repo / "packages/core/host-cxx/include/nv/generated").mkdir(parents=True)
        (repo / "packages/core/host-cxx/include/nv/generated/nv_abi.generated.h").write_text(
            "#pragma once\n", encoding="utf-8"
        )

        ver = "0.1.0"
        expected_files = [
            "NvRuntime.xcframework.zip",
            f"libnv_runtime-v{ver}-aarch64-apple-darwin.tar.zst",
            f"libnv_runtime-v{ver}-x86_64-apple-darwin.tar.zst",
            f"libnv_runtime-v{ver}-x86_64-unknown-linux-gnu.tar.zst",
            f"libnv_runtime-v{ver}-aarch64-unknown-linux-gnu.tar.zst",
            f"libnv_runtime-v{ver}-x86_64-pc-windows-msvc.zip",
            f"libnv_runtime-v{ver}-android-all.tar.zst",
            f"nv_accessibility_windows-v{ver}-x86_64-pc-windows-msvc.zip",
            f"nv-skia-shell-v{ver}-aarch64-apple-darwin.tar.zst",
            f"nv-skia-shell-v{ver}-x86_64-apple-darwin.tar.zst",
            f"nv-skia-shell-v{ver}-x86_64-unknown-linux-gnu.tar.zst",
            f"nv-skia-shell-v{ver}-aarch64-unknown-linux-gnu.tar.zst",
            f"nv-skia-shell-v{ver}-x86_64-pc-windows-msvc.zip",
        ]
        art_dir = self.tmp / "prebuilt-inputs"
        art_dir.mkdir()
        expected_hashes: dict[str, str] = {}
        for fname in expected_files:
            payload = f"artifact:{fname}".encode("utf-8")
            (art_dir / fname).write_bytes(payload)
            expected_hashes[fname] = hashlib.sha256(payload).hexdigest()
        # Non-artifact sidecar must be ignored cleanly.
        (art_dir / "NvRuntime.xcframework.zip.sha256").write_text("ignored\n", encoding="utf-8")

        out_ok = self.tmp / "sdk-art-ok"
        res_ok = subprocess.run(
            [
                str(PACKAGE_SDK_SCRIPT), "--version", ver, "--out", str(out_ok),
                "--repo-root", str(repo), "--skip-codegen", "--git-sha", "deadbeef",
                "--artifacts-dir", str(art_dir),
            ],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(res_ok.returncode, 0, msg=res_ok.stderr)
        with tarfile.open(out_ok / f"nativeview-sdk-v{ver}.tar.gz", "r:gz") as tf:
            mf = tf.extractfile(f"nativeview-sdk-v{ver}/sdk-manifest.json")
            assert mf is not None
            manifest = json.loads(mf.read().decode("utf-8"))
        self.assertEqual(manifest["artifacts"]["xcframework"]["sha256"], expected_hashes["NvRuntime.xcframework.zip"])
        self.assertEqual(
            manifest["artifacts"]["runtime"]["android-all"]["sha256"],
            expected_hashes[f"libnv_runtime-v{ver}-android-all.tar.zst"],
        )
        self.assertEqual(
            manifest["artifacts"]["win_a11y"]["x86_64-pc-windows-msvc"]["sha256"],
            expected_hashes[f"nv_accessibility_windows-v{ver}-x86_64-pc-windows-msvc.zip"],
        )
        self.assertEqual(
            manifest["artifacts"]["skia_shell"]["aarch64-apple-darwin"]["sha256"],
            expected_hashes[f"nv-skia-shell-v{ver}-aarch64-apple-darwin.tar.zst"],
        )

        # Missing one required artifact must fail loudly when NV_RELEASE_ARTIFACTS_DIR is set.
        (art_dir / f"nv-skia-shell-v{ver}-x86_64-pc-windows-msvc.zip").unlink()
        env = dict(os.environ, NV_RELEASE_ARTIFACTS_DIR=str(art_dir))
        res_bad = subprocess.run(
            [
                str(PACKAGE_SDK_SCRIPT), "--version", ver, "--out", str(self.tmp / "sdk-art-bad"),
                "--repo-root", str(repo), "--skip-codegen", "--git-sha", "deadbeef",
            ],
            capture_output=True, text=True, check=False, env=env,
        )
        self.assertNotEqual(res_bad.returncode, 0)
        self.assertIn(f"nv-skia-shell-v{ver}-x86_64-pc-windows-msvc.zip", res_bad.stderr)

    def test_xcframework_uses_rustc_staticlib_and_installers_hardened(self) -> None:
        # P0-3: build-xcframework.sh must invoke cargo rustc --crate-type staticlib.
        xcf_text = BUILD_XCF_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("cargo rustc --locked --release -p nativeview-runtime", xcf_text)
        self.assertIn("--crate-type staticlib", xcf_text)
        self.assertNotIn("cargo build --release --locked -p nativeview-runtime", xcf_text)

        # P0-8: nativeview-installer.ps1 must wrap both PATH splits in @(...) for StrictMode safety.
        ps1_text = INSTALLER_PS1_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("$entries = @($currentUserPath.Split(';')", ps1_text)
        self.assertIn("$sessionEntries = @($env:Path.Split(';')", ps1_text)

        # P2-7: nativeview-installer.sh must split POSIX dash traps with explicit signal exit codes.
        sh_text = INSTALLER_SH_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("trap cleanup EXIT", sh_text)
        self.assertIn("trap 'cleanup; exit 130' INT", sh_text)
        self.assertIn("trap 'cleanup; exit 143' TERM", sh_text)
        self.assertNotIn("trap cleanup EXIT INT TERM", sh_text)

    def test_help_flags_succeed_on_all_cli_scripts(self) -> None:
        for script in (PACKAGE_SDK_SCRIPT, BUILD_XCF_SCRIPT, INSTALLER_SH_SCRIPT, UPSTREAM_DIOXUS_SCRIPT):
            res = subprocess.run([str(script), "--help"], capture_output=True, text=True, check=False)
            self.assertEqual(res.returncode, 0, msg=f"{script.name} --help failed: {res.stderr}")
            self.assertIn("Usage:", res.stdout)


class ZeroLegacyPrefixTest(unittest.TestCase):
    def test_zero_legacy_prefix_across_all_bundle1_files(self) -> None:
        violations: list[str] = []
        for path in BUNDLE1_FILES:
            self.assertTrue(path.is_file(), msg=f"missing expected bundle 1 file: {path}")
            rel = path.relative_to(SCRIPTS_DIR.parent).as_posix()
            if _find_legacy_prefix_hits(rel):
                violations.append(f"path {rel} contains banned legacy prefix")
            for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
                hits = _find_legacy_prefix_hits(line)
                if hits:
                    violations.append(f"{rel}:{lineno}: {hits}")
        self.assertEqual(violations, [], msg="Legacy prefix violations:\n" + "\n".join(violations))


if __name__ == "__main__":
    unittest.main()
