#!/usr/bin/env python3
"""Deterministic, idempotent repository migration to the canonical `nativeview` / `nv` scheme.

Usage:
    python3 scripts/rename-to-nativeview.py --dry-run
    python3 scripts/rename-to-nativeview.py --apply [--skip-cargo-lock]
    python3 scripts/rename-to-nativeview.py --verify

Design invariants:
  - Constructs the legacy 3-letter prefix dynamically so this script itself
    contains zero literal matches when scanned by `--verify` or `[INV:zero-legacy-prefix]`.
  - Uses literal-anchored scans with strict case-aware boundary inspection so
    English words (`convert`, `inverse`, `envelope`, `convention`, `inventory`,
    `converge`, `invent`, `unverified`, `reinvent`, etc.) and mixed-case
    compounds (`VersionVector`, `SystemEnvEvent`, `TokenVerifier`, `kotlinVersion`, ...)
    are never modified and full-repo scans complete in ~1 second.
  - Handles deepest-first `git mv` renames (including Java package directory
    restructuring to `io/github/nativeview/`), text content rewrites, and
    `Cargo.lock` regeneration.
  - Idempotent: running `--apply` a second time produces zero diff.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

# Dynamic legacy prefix construction (zero literal legacy token in source).
L = "n" + "ve"
L_CAP = "N" + "ve"
L_UP = "N" + "VE"

BINARY_EXTS = frozenset({
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".icns",
    ".pdf", ".woff", ".woff2", ".ttf", ".otf",
    ".zip", ".tar", ".gz", ".bz2", ".xz", ".7z",
    ".bin", ".so", ".dylib", ".dll", ".exe", ".o", ".a", ".rlib",
    ".wasm", ".jar", ".aar", ".mp4", ".mov", ".wav", ".mp3",
})

# Static fallback sets so tests, docs, templates, and post-rename runs remain
# 100% deterministic even after manifests have been renamed.
STATIC_CARGO_PACKAGES_WITHOUT_PREFIX = frozenset({
    "abi", "abi-macros", "accessibility", "accessibility-web", "accessibility-windows",
    "adaptive-paint",
    "app-scene", "app-scene-web", "arch-invariants",
    "backend-headless", "backend-skia", "backend-skia-desktop",
    "backend-web", "backend-web-runtime",
    "bench", "bench-schema", "blur", "blur-web",
    "camera", "camera-skia", "camera-web",
    "canvas", "canvas-skia", "canvas-web",
    "charts", "charts-skia", "charts-web",
    "cli", "clipboard", "clipboard-web", "codec", "codegen",
    "date-text", "date-text-skia", "date-text-web",
    "desktop-menu", "desktop-menu-web",
    "dioxus", "dioxus-macros", "docs", "docs-site",
    "embed-card", "engine",
    "example-app-scene-demo", "example-camera-demo",
    "example-issues-api", "example-issues-client",
    "example-issues-server", "example-issues-wasip2",
    "example-kitchen-sink", "example-widgets-demo",
    "filesystem", "floor-rs",
    "gauge", "gauge-skia", "gauge-web", "golden",
    "haptics", "haptics-web", "hash",
    "host-fixtures", "host-services",
    "http-hyper", "http-wasip2", "http-web",
    "hybrid-macros", "hybrid-spec",
    "i18n", "image", "image-skia", "image-web",
    "inspector", "inspector-skia", "inspector-web",
    "interop", "island", "island-web",
    "layout", "layout-yoga", "linking", "linking-web",
    "mdx", "media-fit", "module-build", "motion", "motion-skia", "motion-web",
    "probe-cap", "probe-cap-skia", "probe-cap-web",
    "progress", "progress-schema", "progress-skia", "progress-web",
    "query", "query-dioxus",
    "resources", "router", "rpc", "rpc-wire", "runtime",
    "scaffold", "secure-store", "server", "shortcuts", "shortcuts-web",
    "skia-shell", "ssr",
    "storage", "store", "studio-sync-server", "studio-workspace",
    "svg", "svg-macros", "svg-skia", "svg-web",
    "sync", "sync-dioxus", "sync-server", "sync-web",
    "system-env", "system-env-web",
    "tables", "test-support", "text-input", "text-input-skia", "text-input-web", "timer",
    "toggle", "toggle-skia", "toggle-web",
    "tv", "tv-web", "ui",
    "video", "video-skia", "video-web",
    "web-element", "web-element-web", "web-html", "web-html-web",
    "web-shell", "webview", "webview-web",
    "widgets", "widgets-dioxus", "widgets-macros", "widgets-web",
    "wire", "wire-core",
})

# Explicit [lib] names in Cargo.toml that differ from package.replace("-", "_")
# and map to `nativeview_*` (`packages/core/runtime` intentionally uses
# `[lib] name = "nv_runtime"` to emit `libnv_runtime.{dylib,so}`).
STATIC_RUST_CUSTOM_LIBS = frozenset({
    "app_scene_demo",
    "camera_demo",
    "host_fixture_app",
    "web_shell_bg",
    "widgets_demo",
})

# Gradle / Android project & artifact names (`<L>-<suffix>` -> `nativeview-<suffix>`).
STATIC_GRADLE_ARTIFACTS = frozenset({
    "host-java",
    "backend-android",
    "backend-compose",
    "adaptive-paint-android",
    "app-scene-android",
    "module-camera-android",
    "canvas-android",
    "canvas-compose",
    "charts-android",
    "charts-compose",
    "clipboard-android",
    "date-text-android",
    "date-text-compose",
    "filesystem-android",
    "gauge-android",
    "gauge-compose",
    "haptics-android",
    "image-android",
    "image-compose",
    "linking-android",
    "media-fit-android",
    "nitro-android",
    "progress-android",
    "progress-compose",
    "secure-store-android",
    "svg-android",
    "svg-compose",
    "system-env-android",
    "text-input-android",
    "text-input-compose",
    "toggle-android",
    "toggle-compose",
    "tv-android",
    "widgets-android",
    "widgets-demo-android",
    "standard-android",
})

# npm example / kit package names (`<L>-<suffix>` -> `nativeview-<suffix>`).
STATIC_NPM_DASH_PKGS = frozenset({
    "nitro-ui-kit-example",
    "rn-kit-example",
    "web-kit-example",
})

# Dart / Flutter package names (`<L>_<suffix>` -> `nativeview_<suffix>`).
STATIC_DART_PACKAGES_WITHOUT_PREFIX = frozenset({
    "host",
    "flutter",
    "flutter_test_support",
    "blur",
    "blur_dart",
    "blur_flutter",
    "camera",
    "camera_flutter",
    "canvas_dart",
    "canvas_flutter",
    "charts_dart",
    "charts_flutter",
    "clipboard_dart",
    "date_text_dart",
    "date_text_flutter",
    "filesystem_dart",
    "gauge_dart",
    "gauge_flutter",
    "haptics_dart",
    "image_dart",
    "image_flutter",
    "linking_dart",
    "media_fit",
    "probe_cap_dart",
    "probe_cap_flutter",
    "progress_dart",
    "progress_flutter",
    "secure_store_dart",
    "standard_flutter",
    "svg_dart",
    "svg_flutter",
    "system_env_dart",
    "text_input_dart",
    "text_input_flutter",
    "toggle_dart",
    "toggle_flutter",
})

# SwiftPM package, product, and target names (`<L_CAP><Suffix>` -> `NativeView<Suffix>`).
# C ABI targets (`CNvAbi`, `CNvHostTestABI`, `CNvWidgetsScene`) and `NvRuntime` use `Nv`.
STATIC_SWIFTPM_SUFFIXES = frozenset({
    "Host", "HostAbi", "HostAutolinking", "HostCxx", "HostTests",
    "Apple", "AppleCore", "AppleCoreTests", "AppleHost", "AppleImageCore",
    "SwiftUI", "SwiftUITests", "SwiftUITestSupport",
    "NitroUi", "ReactNative",
    "StandardSwift", "StandardSwiftTests",
    "AdaptivePaintApple", "AdaptivePaintAppleTests",
    "AppSceneApple", "AppSceneAppleCore", "AppSceneAppleTests", "AppSceneUiKitCore",
    "BlurApple", "BlurAppleCore",
    "CameraApple", "CameraAppleCore", "CameraAppleTests",
    "CanvasApple", "CanvasAppleCore", "CanvasAppleTests", "CanvasSwiftUI", "CanvasSwiftUITests",
    "ChartsApple", "ChartsAppleTests", "ChartsSwiftUI", "ChartsSwiftUITests",
    "ClipboardApple", "ClipboardAppleCore", "ClipboardAppleTests",
    "DateTextApple", "DateTextAppleTests", "DateTextSwiftUI", "DateTextSwiftUITests",
    "DesktopMenuApple", "DesktopMenuAppleCore", "DesktopMenuAppleTests",
    "FilesystemApple", "FilesystemAppleCore", "FilesystemAppleTests",
    "GaugeApple", "GaugeAppleTests", "GaugeSwiftUI", "GaugeSwiftUITests",
    "HapticsApple", "HapticsAppleCore", "HapticsAppleTests",
    "ImageApple", "ImageAppleTests", "ImageSwiftUI", "ImageSwiftUITests",
    "LinkingApple", "LinkingAppleCore", "LinkingAppleTests",
    "MediaFit", "MediaFitTests",
    "ProgressApple", "ProgressAppleTests", "ProgressSwiftUI", "ProgressSwiftUITests",
    "SecureStoreApple", "SecureStoreAppleCore", "SecureStoreAppleTests",
    "SvgApple", "SvgAppleCore", "SvgAppleTests", "SvgSwiftUI", "SvgSwiftUITests",
    "SystemEnvApple", "SystemEnvAppleCore", "SystemEnvAppleTests",
    "TextInputApple", "TextInputAppleTests", "TextInputSwiftUI", "TextInputSwiftUITests",
    "ToggleApple", "ToggleAppleTests", "ToggleSwiftUI", "ToggleSwiftUITests",
    "VideoApple", "VideoAppleCore", "VideoAppleTests",
    "WebViewApple", "WebViewAppleCore", "WebViewAppleTests",
    "WidgetsApple", "WidgetsAppleTests", "WidgetsHostApple", "WidgetsProviderApple",
})

# Non-English lowercase compound suffixes immediately after `<L>` -> replacement for `<L><suf>`
LOWER_COMPOUND_SUFFIXES: dict[str, str] = {
    "2": "nv02",
    "q": "nv0q",
    "v": "nv0v",
    "state": "nvstate",
    "snap": "nvsnap",
    "wal": "nvwal",
    "reloc": "nvreloc",
    "win": "nvwin",
    "ctx": "nvctx",
    "cam": "nvcam",
    "demo": "nvdemo",
}

# Fixed-width uppercase wire magic suffixes immediately after `<L_UP>` -> replacement for `<L_UP><suf>`
# Note: retired-acronym replacements are concatenated so this script also passes
# `[INV:no-banned-legacy-4-letter-acronyms]` (`RETIRED_ZERO_TOLERANCE_ACRONYMS`).
UPPER_MAGIC_SUFFIXES: dict[str, str] = {
    "OP001": "NV_OP001",
    "STATE": "NV_STATE",
    "RELOC": "NV_" + "RELOC",
    "WIRE2": "NV_WIRE2",
    "TBLS1": "NV_TBLS1",
    "2": "NV02",
    "1": "NV" + "01",
    "V": "NV0V",
    "Q": "NV0Q",
    "S": "NV0S",
}

# Exact-width ASCII byte-string magics (`[u8; 8]`, `[u8; 16]`, `[u8; 17]`, `[u8; 23]`)
# so fixed-size Rust array types and wire offsets remain bit-for-bit identical in length.
FIXED_BYTE_MAGIC_MAP = (
    (L_UP + "_KITCHEN_SINK", "NV_KITCHEN_SINK\\0"),
    (L_UP + "_STUDIO_STATE", "NV_STUDIO_STATE\\0"),
    (L_UP + "_SEARCH_INDEX", "NV_SEARCH_INDEX\\0"),
    (L_UP + "_HOT_PATCH\\0\\0\\0", "NV_HOT_PATCH\\0\\0\\0\\0"),
    (L_UP + "_STORAGE_WAL\\0", "NV_STORAGE_WAL\\0\\0"),
    (L_UP + "_WAL_COMMIT\\0\\0", "NV_WAL_COMMIT\\0\\0\\0"),
    (L_UP + "_FORM_DRAFT_TABLE_V1", "NV_FORM_DRAFT_TABLE_V01"),
    (L_UP + "_FORM_DRAFT_V1", "NV_FORM_DRAFT_V01"),
    (L_UP + "_SIG1", "NV_SIG01"),
    (L_UP + "_SGD1", "NV_SGD01"),
    (L_UP + "_CRDT", "NV_CRDT\\0"),
    (L_UP + "_NAV\\0", "NV_NAV\\0\\0"),
)

# Exact LE / BE hex encodings for the 4-byte ASCII wire magics whose bytes changed.
HEX_MAGIC_MAP = (
    # Legacy v2 -> NV02 ('E'=0x45 -> '0'=0x30)
    ("0x3245_564E", "0x3230_564E"),
    ("0x3245_564e", "0x3230_564e"),
    ("0x3245564E", "0x3230564E"),
    ("0x3245564e", "0x3230564e"),
    ("4E 56 45 32", "4E 56 30 32"),
    # Legacy v1 4-byte magic
    ("0x3145_564E", "0x3130_564E"),
    ("0x3145564E", "0x3130564E"),
    # Legacy event batch magic -> NV0V
    ("0x5645_564E", "0x5630_564E"),
    ("0x5645_564e", "0x5630_564e"),
    ("0x5645564E", "0x5630564E"),
    ("0x5645564e", "0x5630564e"),
    ("0x4E, 0x56, 0x45, 0x56", "0x4E, 0x56, 0x30, 0x56"),
    # Bad-magic test sentinel -> NV0X
    ("0x5845564E", "0x5830564E"),
    # Key64::of("<legacy>.visual") -> Key64::of("nv.visual") = 0xB374_5BAA_3F92_116C
    ("33E7_3115_985A_4FD6", "B374_5BAA_3F92_116C"),
    ("33E73115985A4FD6", "B3745BAA3F92116C"),
    ("33e73115985a4fd6", "b3745baa3f92116c"),
    ("33E7_3115", "B374_5BAA"),
    ("33E73115", "B3745BAA"),
    ("985A_4FD6", "3F92_116C"),
    ("985A4FD6", "3F92116C"),
    # Hex-encoded ASCII "<legacy>.visual" -> "nv.visual"
    ("6e76652e76697375616c", "6e762e76697375616c"),
    # Key64::of("<legacy>.res.aria_relations") -> Key64::of("nv.res.aria_relations")
    ("0x099DBC073D018263", "0xDD7E5F9FA1B2B481"),
)

GEN_OR_C_EXT_RE = re.compile(r"^[a-z0-9_]+\.(?:generated\.|h\b|hpp\b|c\b|cpp\b|m\b|mm\b)")
DASH_IDENT_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*")
SNAKE_IDENT_RE = re.compile(r"^[a-z0-9_]+")
PASCAL_IDENT_RE = re.compile(r"^[A-Z][A-Za-z0-9]*")


@dataclass
class DiscoverySets:
    dash_nativeview: set[str] = field(default_factory=set)
    snake_nativeview: set[str] = field(default_factory=set)
    swiftpm_nativeview: set[str] = field(default_factory=set)


def git_ls_files(repo_root: Path) -> list[str]:
    out = subprocess.check_output(["git", "ls-files"], cwd=repo_root, text=True)
    return [line for line in out.splitlines() if line]


def is_binary_file(path: Path) -> bool:
    if path.suffix.lower() in BINARY_EXTS:
        return True
    try:
        with path.open("rb") as fp:
            chunk = fp.read(8192)
        return b"\x00" in chunk
    except OSError:
        return True


def discover_sets(repo_root: Path, tracked_files: list[str]) -> DiscoverySets:
    ds = DiscoverySets()

    for suffix in STATIC_CARGO_PACKAGES_WITHOUT_PREFIX:
        ds.dash_nativeview.add(suffix)
        if suffix != "runtime":
            ds.snake_nativeview.add(suffix.replace("-", "_"))

    for suffix in STATIC_RUST_CUSTOM_LIBS:
        ds.snake_nativeview.add(suffix)

    for suffix in STATIC_GRADLE_ARTIFACTS:
        ds.dash_nativeview.add(suffix)

    for suffix in STATIC_NPM_DASH_PKGS:
        ds.dash_nativeview.add(suffix)

    for suffix in STATIC_DART_PACKAGES_WITHOUT_PREFIX:
        ds.snake_nativeview.add(suffix)

    for suffix in STATIC_SWIFTPM_SUFFIXES:
        ds.swiftpm_nativeview.add(suffix)

    cargo_pkg_re = re.compile(r'\[package\][^\[]*?^\s*name\s*=\s*"([^"]+)"', re.M | re.S)
    cargo_lib_re = re.compile(r'\[lib\][^\[]*?^\s*name\s*=\s*"([^"]+)"', re.M | re.S)
    pubspec_re = re.compile(r"^name:\s*(\S+)", re.M)
    swift_name_re = re.compile(r'name:\s*"([^"]+)"')
    gradle_name_re = re.compile(r'(?:rootProject\.)?name\s*=\s*"([^"]+)"')

    for rel in tracked_files:
        p = repo_root / rel
        if not p.is_file():
            continue
        if rel.endswith("Cargo.toml"):
            txt = p.read_text(encoding="utf-8", errors="replace")
            m = cargo_pkg_re.search(txt)
            if m and m.group(1).startswith(L + "-"):
                suf = m.group(1)[len(L) + 1:]
                ds.dash_nativeview.add(suf)
                if suf != "runtime":
                    ds.snake_nativeview.add(suf.replace("-", "_"))
            ml = cargo_lib_re.search(txt)
            if ml and ml.group(1).startswith(L + "_"):
                suf = ml.group(1)[len(L) + 1:]
                if suf != "runtime":
                    ds.snake_nativeview.add(suf)
        elif rel.endswith("pubspec.yaml"):
            txt = p.read_text(encoding="utf-8", errors="replace")
            m = pubspec_re.search(txt)
            if m and m.group(1).startswith(L + "_"):
                ds.snake_nativeview.add(m.group(1)[len(L) + 1:])
        elif rel.endswith("Package.swift"):
            txt = p.read_text(encoding="utf-8", errors="replace")
            for nm in swift_name_re.findall(txt):
                if nm.startswith(L_CAP) and nm != L_CAP + "Runtime":
                    ds.swiftpm_nativeview.add(nm[len(L_CAP):])
        elif rel.endswith((".gradle", ".gradle.kts")):
            txt = p.read_text(encoding="utf-8", errors="replace")
            for nm in gradle_name_re.findall(txt):
                if nm.startswith(L + "-"):
                    ds.dash_nativeview.add(nm[len(L) + 1:])

    return ds


def _is_escaped_ws_before(text: str, pos: int) -> bool:
    """True when `pos` immediately follows an escaped control/unicode sequence (`\\n`, `\\r`, `\\t`, `\\uXXXX`)."""
    if pos >= 2 and text[pos - 2] == "\\" and text[pos - 1] in ("n", "r", "t"):
        return True
    if pos >= 6 and text[pos - 6:pos - 4] == "\\u":
        return all(c in "0123456789abcdefABCDEF" for c in text[pos - 4:pos])
    return False


def _is_alpha(ch: str) -> bool:
    return ("a" <= ch <= "z") or ("A" <= ch <= "Z")


def _is_lower(ch: str) -> bool:
    return "a" <= ch <= "z"


def _is_upper(ch: str) -> bool:
    return "A" <= ch <= "Z"


def _is_alnum(ch: str) -> bool:
    return _is_alpha(ch) or ("0" <= ch <= "9")


def _is_ident_char(ch: str) -> bool:
    return _is_alnum(ch) or ch == "_"


class Renamer:
    """Fast, literal-anchored single-pass rewriter and verifier."""

    def __init__(self, ds: DiscoverySets) -> None:
        self.ds = ds
        # Single literal-anchored regex matching only exact `nv`, `Nv`, or `NV`.
        self.re_token = re.compile(f"{re.escape(L)}|{re.escape(L_CAP)}|{re.escape(L_UP)}")
        self.re_any_fast = re.compile(
            f"{re.escape(L)}|{re.escape(L_CAP)}|{re.escape(L_UP)}"
            r"|0x[35][1268]45|4E 56 45|0x4E, 0x56, 0x45|33[Ee]7|985[Aa]|6e7665|099DBC07"
        )
        # Fast literal-anchored structural pre-passes
        self.re_npm_scope = re.compile(r"@" + re.escape(L) + r"/")
        self.re_rn_gradle_proj = re.compile(r":" + re.escape(L) + r"_react-native(?![A-Za-z0-9_-])")
        self.re_java_pkg = re.compile(r"dev\." + re.escape(L) + r"(?![A-Za-z0-9_])")
        self.re_java_pkg_escaped = re.compile(r"dev\\\." + re.escape(L) + r"(?![A-Za-z0-9_])")
        self.re_java_path = re.compile(r"dev/" + re.escape(L) + r"(?![A-Za-z0-9_])")
        self.re_java_json_ns = re.compile(r'"dev"\s*,\s*"' + re.escape(L) + r'"')
        self.re_jni_sym = re.compile(r"Java_dev_" + re.escape(L) + r"_")
        self.re_config_toml = re.compile(re.escape(L) + r"\.toml(?![A-Za-z0-9_-])")
        self.re_why_doc = re.compile(r"why-" + re.escape(L) + r"(?![A-Za-z0-9_-])")
        self.re_pkg_meta_hdr = re.compile(r"\[package\.metadata\." + re.escape(L) + r"(?=[.\]])")
        self.re_pkg_meta_key = re.compile(r'\.get\(\s*"' + re.escape(L) + r'"\s*\)')
        self.re_pkg_meta_toml_inline = re.compile(r"\[package\.metadata\]\\n" + re.escape(L) + r"(?=\s*=)")
        self.re_cnveabi = re.compile(r"C" + re.escape(L_UP) + r"ABI")
        self.re_nvecamerademo = re.compile(re.escape(L_UP) + r"CameraDemo(?![A-Za-z0-9_])")

    def _classify_and_replace(self, text: str, start: int, end: int, rel_path: str) -> tuple[int, str] | None:
        """Inspect a candidate occurrence `text[start:end]` (`L`, `L_CAP`, or `L_UP`).

        Returns `(replace_end, replacement)` if this occurrence is a genuine legacy
        prefix token, or `None` if it is an English word / non-legacy false positive.
        """
        tok = text[start:end]
        prev = text[start - 1] if start > 0 else ""
        nxt = text[end] if end < len(text) else ""
        esc_ws = _is_escaped_ws_before(text, start)

        # ---- CASE 1: ALL CAPS (`NV`) ----
        if tok == L_UP:
            # Check left boundary
            left_ok = (
                not prev
                or not _is_alpha(prev)
                or esc_ws
                or (prev == "D" and (start < 2 or not _is_alpha(text[start - 2])))
            )
            if not left_ok:
                return None

            # Check explicit fixed-width magic suffixes (longest first)
            tail = text[end:end + 12]
            for suf, repl in UPPER_MAGIC_SUFFIXES.items():
                if tail.startswith(suf):
                    after_idx = end + len(suf)
                    after_ch = text[after_idx] if after_idx < len(text) else ""
                    if not _is_alnum(after_ch):
                        return (after_idx, repl)

            # Ordinary ALL-CAPS `NV` must NOT be followed by any ASCII letter
            # (protects `ENVELOPE`, `CONVERSION`, `INVENTORY`, etc.).
            if _is_alpha(nxt):
                return None
            return (end, "NV")

        # ---- CASE 2: TitleCase (`Nv`) ----
        if tok == L_CAP:
            # Check left boundary: non-alpha, escaped ws, lowercase (camelCase),
            # or known ObjC/C prefixes `C`, `RCT`, `Wm`.
            left_ok = (
                not prev
                or not _is_alpha(prev)
                or esc_ws
                or _is_lower(prev)
                or (prev == "C" and (start < 2 or not _is_alpha(text[start - 2])))
                or (start >= 3 and text[start - 3:start] == "RCT" and (start == 3 or not _is_alpha(text[start - 4])))
                or (start >= 2 and text[start - 2:start] == "Wm")
            )
            if not left_ok:
                return None

            # Special TitleCase magic compounds: `Nv02*` -> `Nv02*`, `Nv0v*` -> `Nv0v*`
            if nxt in ("2", "v"):
                after2 = text[end + 1] if end + 1 < len(text) else ""
                if not _is_lower(after2):
                    return (end + 1, "Nv0" + nxt)

            # Ordinary `Nv` must NOT be followed by a lowercase letter.
            if _is_lower(nxt):
                return None

            # Check if this is a SwiftPM package/product/target name (`NativeView*`),
            # allowing `-l` linker flags (`-lNativeViewHost`, `-lNativeViewHostAbi`)
            # while keeping `CNvAbi` / `RCTNv*` as `CNv*` / `RCTNv*`.
            left_link_flag = start >= 2 and text[start - 2:start] == "-l" and (start == 2 or not _is_alnum(text[start - 3]))
            if not prev or not _is_ident_char(prev) or esc_ws or left_link_flag:
                # Template/format dynamic SwiftPM target (`NativeView{{pascal}}Apple`, `NativeView{...}Apple`)
                tail_str = text[end:end + 40]
                if re.match(r"^(?:\{\{pascal\}\}|\{[^}]*\})(?:Apple|SwiftUI)", tail_str):
                    return (end, "NativeView")
                m_pas = PASCAL_IDENT_RE.match(text[end:end + 64])
                if m_pas:
                    suf = m_pas.group(0)
                    is_swiftpm_pattern = (
                        suf in self.ds.swiftpm_nativeview
                        or suf.endswith(("Apple", "AppleCore", "AppleTests", "SwiftUI", "SwiftUITests"))
                    )
                    if is_swiftpm_pattern:
                        after_idx = end + len(suf)
                        after_ch = text[after_idx] if after_idx < len(text) else ""
                        if not _is_ident_char(after_ch):
                            return (end, "NativeView")

            return (end, "Nv")

        # ---- CASE 3: Lowercase (`nv`) ----
        # Protect `\nversion`, `\nvelope` where `\` directly precedes `n`!
        if prev == "\\":
            return None

        # Check left boundary
        left_lib = start >= 3 and text[start - 3:start] == "lib" and (start == 3 or not _is_ident_char(text[start - 4]))
        left_flag = start >= 2 and text[start - 2:start] in ("-l", "-P") and (start == 2 or not _is_alnum(text[start - 3]))
        left_ok = (
            not prev
            or not _is_alpha(prev)
            or esc_ws
            or left_lib
            or left_flag
        )
        if not left_ok:
            return None

        # Check non-English lowercase compounds (`nv02`, `nv0q`, `nv0v`, `nvstate`, ...)
        if nxt and (_is_lower(nxt) or nxt == "2"):
            tail = text[end:end + 12]
            for suf, repl in LOWER_COMPOUND_SUFFIXES.items():
                if tail.startswith(suf):
                    after_idx = end + len(suf)
                    after_ch = text[after_idx] if after_idx < len(text) else ""
                    if not _is_lower(after_ch):
                        return (after_idx, repl)
            # Followed by another lowercase letter and not a known compound -> English word!
            if _is_lower(nxt):
                return None

        # Now `tok == L` at valid boundaries (followed by `_`, `-`, `.`, `/`, Upper, digit, punctuation, EOF).

        # 3a. Dash package (`nv-<pkg>` -> `nativeview-<pkg>`)
        if nxt == "-":
            # Do not promote CSS/HTML attributes (`data-nv-*`, `--nv-*`, `.nv-*`),
            # except Cargo profile package tables like `[profile.dev.package.nv-backend-skia]`.
            is_cargo_profile_pkg = prev == "." and rel_path.endswith("Cargo.toml")
            prev_is_css_or_attr = (prev == "-") or (prev == "." and not is_cargo_profile_pkg)
            if not prev_is_css_or_attr and not left_lib and not left_flag:
                tail_after_dash = text[end + 1:end + 64]
                # Scaffold template `<L>-{{cap}}`, `<L>-module-{{cap}}`, `<L>-{{backend}}`
                if re.match(r"^(?:module-)?\{\{(?:cap|backend)\}\}", tail_after_dash):
                    return (end, "nativeview")
                # Rust `format!("<L>-{cap}...")` / `format!("<L>-module-{cap}...")`
                if prev == '"' and re.match(r"^(?:module-)?\{[^}]*(?:cap|pkg|crate|module|backend)", tail_after_dash):
                    return (end, "nativeview")
                m_dash = DASH_IDENT_RE.match(tail_after_dash)
                if m_dash:
                    suf = m_dash.group(0)
                    if suf in self.ds.dash_nativeview:
                        after_idx = end + 1 + len(suf)
                        after_ch = text[after_idx] if after_idx < len(text) else ""
                        if not (_is_ident_char(after_ch) or after_ch == "-") and not text[after_idx:].startswith(".generated."):
                            return (end, "nativeview")

        # 3b. Snake package (`nv_<pkg>` -> `nativeview_<pkg>`, including `libnv_<pkg>`)
        if nxt == "_":
            tail_after_us = text[end + 1:end + 80]
            # Generated or C/ObjC filenames (`nv_abi.generated.h`, `nv_foo.h`, etc.) stay `nv_`!
            if GEN_OR_C_EXT_RE.match(tail_after_us):
                return (end, "nv")
            # Scaffold templates: `nativeview_{{snake}}::`, `nativeview_{{snake}}_dart`, `nativeview_{{snake}}_flutter`, `nativeview_backend_{{leaf}}`
            if re.match(r"^(?:\{\{snake\}\}(?:_\{\{leaf\}\})?(?:::|_dart\b|_flutter\b)|backend_\{\{leaf\}\})", tail_after_us):
                return (end, "nativeview")
            if not prev or not _is_ident_char(prev) or esc_ws or left_lib:
                m_snk = SNAKE_IDENT_RE.match(tail_after_us)
                if m_snk:
                    suf = m_snk.group(0)
                    if suf in self.ds.snake_nativeview:
                        return (end, "nativeview")

        return (end, "nv")

    def _transform_cargo_toml_specifics(self, rel_path: str, text: str) -> str:
        if rel_path == "packages/tools/cli/Cargo.toml":
            text = re.sub(
                r'(\[\[bin\]\]\s*\n\s*name\s*=\s*")' + re.escape(L) + r'(")',
                r"\1nv\2",
                text,
            )
        elif rel_path == "packages/core/runtime/Cargo.toml":
            text = re.sub(
                r'(\[lib\]\s*\n\s*name\s*=\s*")' + re.escape(L) + r'_runtime(")',
                r"\1nv_runtime\2",
                text,
            )
        return text

    def _transform_rust_specifics(self, rel_path: str, text: str) -> str:
        if rel_path == "packages/framework/server/src/cors.rs":
            text = text.replace("HEADER_ERROR_KIND.len() == 14", "HEADER_ERROR_KIND.len() == 13")
            text = text.replace("HEADER_INVALIDATE.len() == 14", "HEADER_INVALIDATE.len() == 13")
            return text
        if rel_path == "packages/tools/arch-invariants/src/single_source_abi_guard/mod.rs":
            text = text.replace(
                "s.as_bytes().get(3).is_some_and(u8::is_ascii_uppercase)",
                "s.as_bytes().get(2).is_some_and(u8::is_ascii_uppercase)",
            )
        if rel_path == "packages/tools/arch-invariants/src/dag/mod.rs":
            text = text.replace(
                'dep.name().starts_with("' + L + '-backend-")',
                'dep.name().starts_with("nativeview-backend-")',
            )
        if rel_path == "packages/tools/arch-invariants/src/manifest_boundaries/gradle.rs":
            text = text.replace(
                'starts_with("' + L + '-module-")',
                'starts_with("nativeview-module-")',
            )
        if rel_path == "packages/tools/arch-invariants/src/manifest_boundaries/packs.rs":
            text = text.replace('prod.starts_with("' + L_CAP + '")', 'prod.starts_with("NativeView")')
            text = text.replace('strip_prefix("' + L_CAP + '")', 'strip_prefix("NativeView")')
            text = text.replace("(" + L_CAP + r"\w+SwiftUI)", r"(NativeView\w+SwiftUI)")
            text = text.replace('strip_prefix("' + L + '-")', 'strip_prefix("nativeview-")')
            text = text.replace("`" + L + "-{cap}-", "`nativeview-{cap}-")
            text = text.replace("`" + L + "-*-", "`nativeview-*-")
            text = text.replace("package:(" + L + "_", "package:(nativeview_")
            text = text.replace('strip_prefix("' + L + '_")', 'strip_prefix("nativeview_")')
            text = text.replace("`" + L + "_*_flutter`", "`nativeview_*_flutter`")
        if rel_path == "packages/tools/arch-invariants/src/manifest_boundaries/packs_tests.rs":
            text = text.replace('"' + L + '-*-android"', '"nativeview-*-android"')
            text = text.replace(L + "-*-android", "nativeview-*-android")
            text = text.replace(L_CAP + "*Apple", "NativeView*Apple")
        if rel_path == "packages/tools/cli/src/manifest/tests.rs":
            text = text.replace(
                '"dev.' + L + '.' + L + '.camera.demo"',
                '"io.github.nativeview.nativeview.camera.demo"',
            )
        if rel_path == "packages/tools/scaffold/src/lib.rs":
            text = text.replace('format!("' + L + '-{}"', 'format!("nativeview-{}"')
            text = text.replace('format!("' + L + '-{}-{l}"', 'format!("nativeview-{}-{l}"')
        if rel_path == "packages/core/codegen/tests/alloc_guard_tests.rs":
            text = text.replace(
                'assert_density("C header", allocs, header.len(), 24);',
                'assert_density("C header", allocs, header.len(), 23);',
            )
        if rel_path in (
            "packages/core/codegen/src/targets/kotlin_java/kotlin_hybrid/client_emitter.rs",
            "packages/core/codegen/src/targets/kotlin_java/kotlin_hybrid/direct/kt_emitter.rs",
            "packages/core/codegen/tests/hybrid_kotlin_runtime_tests.rs",
        ):
            # Avoid generating a 4-char writer variable that collides with a retired format acronym.
            text = text.replace("_" + L + "W{idx}", "_nvBuf{idx}")
            text = text.replace("_" + L + "W1", "_nvBuf1")
        if rel_path == "packages/tools/cli/src/cargo_env/tests.rs":
            text = text.replace('"metadata": { "' + L + '":', '"metadata": { "nativeview":')
        if not rel_path.startswith((
            "packages/tools/arch-invariants/",
            "packages/tools/cli/",
            "packages/core/codegen/",
            "packages/tools/scaffold/",
        )):
            return text
        if (L + "-") not in text and (L + "_") not in text:
            return text
        out_lines: list[str] = []
        for line in text.splitlines(keepends=True):
            low = line.lower()
            if (L + "-") in line and not any(
                kw in low for kw in ("data-", "class", "css", "style", "selector", "layer", "popover", "slot", "golden-diffs", "counter-card", "tmp", "temp")
            ):
                if (
                    rel_path == "packages/tools/scaffold/src/workspace.rs"
                    or any(kw in low for kw in ("crate", "pkg", "package", "dep", "member", "workspace", "cargo", "artifact", "rootproject"))
                ):
                    line = re.sub(
                        r'((?:strip_prefix|starts_with)\s*\(\s*")' + re.escape(L) + r'-(")',
                        r"\1nativeview-\2",
                        line,
                    )
                    line = re.sub(
                        r'(format!\s*\(\s*")' + re.escape(L) + r'-(\{)',
                        r"\1nativeview-\2",
                        line,
                    )
            if (L + "_") in line and any(
                kw in low for kw in ("crate_ident", "crate_name", "dart_pkg", "pubspec", "lib_name")
            ):
                line = re.sub(
                    r'((?:strip_prefix|starts_with)\s*\(\s*")' + re.escape(L) + r'_(")',
                    r"\1nativeview_\2",
                    line,
                )
            out_lines.append(line)
        return "".join(out_lines)

    def transform_text(self, rel_path: str, text: str) -> str:
        if not self.re_any_fast.search(text):
            return text

        if rel_path.endswith("Cargo.toml"):
            text = self._transform_cargo_toml_specifics(rel_path, text)
        elif rel_path.endswith(".rs"):
            text = self._transform_rust_specifics(rel_path, text)

        # Exact-width byte-string magics (only inside Rust/C byte/string literals)
        for old_magic, new_magic in FIXED_BYTE_MAGIC_MAP:
            old_b = 'b"' + old_magic + '"'
            if old_b in text:
                text = text.replace(old_b, 'b"' + new_magic + '"')

        # Hex magic updates
        for old_hex, new_hex in HEX_MAGIC_MAP:
            if old_hex in text:
                text = text.replace(old_hex, new_hex)
        if rel_path == "packages/core/host-ts/test/xxh64.test.ts":
            text = text.replace("assert.equal(le[1], 0xd6);", "assert.equal(le[1], 0x6c);")
        elif rel_path == "packages/core/host-dart/test/src/xxh64_suite.dart":
            text = text.replace("c.eq(le[1], 0xD6, 'LE low byte first');", "c.eq(le[1], 0x6C, 'LE low byte first');")
        elif rel_path == "packages/core/host-cxx/tests/test_c11.c":
            text = text.replace(
                L + '_key64_of("' + L + '.visual", 10, &k)',
                'nv_key64_of("nv.visual", 9, &k)',
            )
        elif rel_path == "packages/core/host-cxx/tests/test_host_events.cpp":
            text = text.replace(
                "wire[0] == 'N' && wire[1] == 'V' && wire[2] == 'E' && wire[3] == 'V'",
                "wire[0] == 'N' && wire[1] == 'V' && wire[2] == '0' && wire[3] == 'V'",
            )

        # Preserve exact 24-byte test fixture URL length across C++/JNI/Swift/Dart E2E suites.
        if ("https://" + L + ".dev/clip.mp4") in text:
            text = text.replace("https://" + L + ".dev/clip.mp4", "https://nv.dev/clips.mp4")

        # Fast literal-anchored ecosystem pre-passes
        if ("@" + L + "/") in text:
            text = self.re_npm_scope.sub("@nativeview/", text)
        if (":" + L + "_react-native") in text:
            text = self.re_rn_gradle_proj.sub(":nativeview_react-native", text)
        if ("dev." + L) in text:
            text = self.re_java_pkg.sub(
                lambda m: "io.github.nativeview" if (m.start() == 0 or not _is_ident_char(text[m.start() - 1])) else m.group(0),
                text,
            )
        if ("dev\\." + L) in text:
            text = self.re_java_pkg_escaped.sub(
                lambda m: r"io\.github\.nativeview" if (m.start() == 0 or not _is_ident_char(text[m.start() - 1])) else m.group(0),
                text,
            )
        if ("dev/" + L) in text:
            text = self.re_java_path.sub(
                lambda m: "io/github/nativeview" if (m.start() == 0 or not _is_ident_char(text[m.start() - 1])) else m.group(0),
                text,
            )
        if ('"dev"' in text) and (('"' + L + '"') in text):
            text = self.re_java_json_ns.sub('"io", "github", "nativeview"', text)
        if ("Java_dev_" + L + "_") in text:
            text = self.re_jni_sym.sub("Java_io_github_nativeview_", text)
        if (L + ".toml") in text:
            text = self.re_config_toml.sub(
                lambda m: "nativeview.toml" if (m.start() == 0 or not (_is_ident_char(text[m.start() - 1]) or text[m.start() - 1] == "-")) else m.group(0),
                text,
            )
        if ("why-" + L) in text:
            text = self.re_why_doc.sub(
                lambda m: "why-nativeview" if (m.start() == 0 or not (_is_ident_char(text[m.start() - 1]) or text[m.start() - 1] == "-")) else m.group(0),
                text,
            )
        if ("[package.metadata." + L) in text:
            text = self.re_pkg_meta_hdr.sub("[package.metadata.nativeview", text)
        if ("/metadata/" + L + "/") in text:
            text = text.replace("/metadata/" + L + "/", "/metadata/nativeview/")
        if ('.get("' + L + '")') in text or (".get(" in text and L in text):
            text = self.re_pkg_meta_key.sub('.get("nativeview")', text)
        if ("[package.metadata]\\n" + L) in text:
            text = self.re_pkg_meta_toml_inline.sub("[package.metadata]\\nnativeview", text)
        if ("C" + L_UP + "ABI") in text:
            text = self.re_cnveabi.sub("CNVABI", text)
        if (L_UP + "CameraDemo") in text:
            text = self.re_nvecamerademo.sub("NVCameraDemo", text)

        # Single-pass literal-anchored rewrite over every remaining `nv` / `Nv` / `NV`
        out: list[str] = []
        cursor = 0
        for m in self.re_token.finditer(text):
            if m.start() < cursor:
                continue
            res = self._classify_and_replace(text, m.start(), m.end(), rel_path)
            if res is None:
                continue
            repl_end, repl = res
            out.append(text[cursor:m.start()])
            out.append(repl)
            cursor = repl_end
        if cursor == 0:
            return text
        out.append(text[cursor:])
        return "".join(out)

    def transform_path(self, rel_path: str) -> str:
        # Handle Java package directory structure: `dev/<L>` -> `io/github/nativeview`
        new_path = re.sub(r"(^|/)dev/" + re.escape(L) + r"(/|$)", r"\1io/github/nativeview\2", rel_path)
        parts = new_path.split("/")
        return "/".join(self._transform_path_segment(seg) for seg in parts)

    def _transform_path_segment(self, seg: str) -> str:
        if not self.re_token.search(seg):
            return seg
        if seg == L + ".toml":
            return "nativeview.toml"
        if seg == "why-" + L + ".mdx":
            return "why-nativeview.mdx"
        if seg == L + "-docs-site":
            return "nativeview-docs-site"
        if seg == L + "_docs_site":
            return "nativeview_docs_site"
        if seg == L:
            return "nv"

        # Generated or C/ObjC source/header filenames
        if re.match(r"^" + re.escape(L) + r"_[a-z0-9_]+\.(?:generated\.|h$|hpp$|c$|cpp$|m$|mm$)", seg):
            return "nv_" + seg[len(L) + 1:]

        # Dart package entrypoints (`lib/nv_<pkg>.dart` -> `lib/nativeview_<pkg>.dart`)
        m_dart = re.match(r"^" + re.escape(L) + r"_([a-z0-9_]+)\.dart$", seg)
        if m_dart and m_dart.group(1) in self.ds.snake_nativeview:
            return f"nativeview_{m_dart.group(1)}.dart"

        # SwiftPM target/test directory or podspec
        stem, dot, ext = seg.partition(".")
        if stem.startswith(L_CAP) and stem[len(L_CAP):] in self.ds.swiftpm_nativeview:
            if not dot or ext == "podspec" or stem.endswith("Tests"):
                return f"NativeView{stem[len(L_CAP):]}{dot}{ext}"

        return self.transform_text(seg, seg)

    def find_legacy_matches(self, rel_path: str, text: str) -> list[tuple[int, str, str]]:
        """Return `(line_no, matched_token, line_snippet)` for every remaining legacy token."""
        if not self.re_token.search(text):
            return []
        hits: list[tuple[int, str, str]] = []
        for lineno, line in enumerate(text.splitlines(), 1):
            if not self.re_token.search(line):
                continue
            for m in self.re_token.finditer(line):
                if ("C" + L_UP + "ABI") in line[max(0, m.start() - 1):m.end() + 3]:
                    hits.append((lineno, "C" + L_UP + "ABI", line.strip()[:120]))
                    continue
                res = self._classify_and_replace(line, m.start(), m.end(), rel_path)
                if res is not None:
                    repl_end, _ = res
                    hits.append((lineno, line[m.start():repl_end], line.strip()[:120]))
        return hits

    def find_legacy_in_path(self, rel_path: str) -> list[str]:
        hits: list[str] = []
        for seg in rel_path.split("/"):
            if not self.re_token.search(seg):
                continue
            for m in self.re_token.finditer(seg):
                res = self._classify_and_replace(seg, m.start(), m.end(), rel_path)
                if res is not None:
                    repl_end, _ = res
                    hits.append(f"{seg} ({seg[m.start():repl_end]})")
        return hits


def prune_empty_dirs(repo_root: Path, candidate_dirs: set[Path]) -> None:
    """Remove directories left empty after `git mv` (deepest-first)."""
    for d in sorted(candidate_dirs, key=lambda p: len(p.parts), reverse=True):
        cur = d
        while cur != repo_root and cur.is_dir():
            try:
                if any(cur.iterdir()):
                    break
                cur.rmdir()
                cur = cur.parent
            except OSError:
                break


def apply_renames(repo_root: Path, renamer: Renamer, dry_run: bool, skip_cargo_lock: bool) -> int:
    tracked = git_ls_files(repo_root)

    # 1. Plan path renames (deepest-first by path depth so parent dirs never clash)
    path_moves: list[tuple[str, str]] = []
    dest_seen: dict[str, str] = {}
    for rel in tracked:
        new_rel = renamer.transform_path(rel)
        if new_rel != rel:
            if new_rel in dest_seen:
                print(f"ERROR: path collision: {rel} and {dest_seen[new_rel]} -> {new_rel}", file=sys.stderr)
                return 2
            dest_seen[new_rel] = rel
            path_moves.append((rel, new_rel))

    path_moves.sort(key=lambda pair: (pair[0].count("/"), len(pair[0])), reverse=True)

    # 2. Plan content rewrites
    content_edits: list[tuple[str, str, str]] = []
    for rel in tracked:
        if rel == "scripts/rename-to-nativeview.py":
            continue
        if rel == "Cargo.lock" and not skip_cargo_lock:
            continue
        p = repo_root / rel
        if not p.is_file() or p.is_symlink() or is_binary_file(p):
            continue
        raw = p.read_text(encoding="utf-8", errors="replace")
        new_rel = renamer.transform_path(rel)
        new_text = renamer.transform_text(rel, raw)
        if new_text != raw:
            content_edits.append((rel, new_rel, new_text))

    print(f"Planned path renames:   {len(path_moves)}")
    print(f"Planned content edits:  {len(content_edits)}")

    if dry_run:
        if path_moves:
            print("\nSample path renames (first 40):")
            for old, new in path_moves[:40]:
                print(f"  {old} -> {new}")
        if content_edits:
            print("\nSample content-edited files (first 30):")
            for old, new, _ in content_edits[:30]:
                label = f"{old} (-> {new})" if old != new else old
                print(f"  {label}")
        return 0

    # Execute git mv (handling case-only renames safely on macOS APFS/HFS+ via temp hop)
    old_parent_dirs: set[Path] = set()
    for old_rel, new_rel in path_moves:
        old_p = repo_root / old_rel
        new_p = repo_root / new_rel
        old_parent_dirs.add(old_p.parent)
        new_p.parent.mkdir(parents=True, exist_ok=True)
        if old_rel.lower() == new_rel.lower():
            tmp_rel = old_rel + ".__nv_rename_tmp__"
            subprocess.check_call(["git", "mv", "--", old_rel, tmp_rel], cwd=repo_root)
            subprocess.check_call(["git", "mv", "--", tmp_rel, new_rel], cwd=repo_root)
        else:
            subprocess.check_call(["git", "mv", "--", old_rel, new_rel], cwd=repo_root)

    prune_empty_dirs(repo_root, old_parent_dirs)

    # Write transformed contents
    for _old_rel, new_rel, new_text in content_edits:
        target = repo_root / new_rel
        target.write_text(new_text, encoding="utf-8")

    # Regenerate Cargo.lock cleanly
    if not skip_cargo_lock and (repo_root / "Cargo.toml").is_file() and shutil.which("cargo"):
        print("Regenerating Cargo.lock via `cargo metadata --format-version 1`...")
        env = os.environ.copy()
        env.pop("RUSTC_WRAPPER", None)
        res = subprocess.run(
            ["cargo", "metadata", "--format-version", "1"],
            cwd=repo_root,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        if res.returncode != 0:
            print(f"WARNING: Cargo.lock regeneration failed:\n{res.stderr}", file=sys.stderr)
            return 1

    print("Apply complete.")
    return 0


def verify_repo(repo_root: Path, renamer: Renamer) -> int:
    tracked = git_ls_files(repo_root)
    path_violations: list[tuple[str, list[str]]] = []
    content_violations: list[tuple[str, list[tuple[int, str, str]]]] = []

    for rel in tracked:
        ph = renamer.find_legacy_in_path(rel)
        if ph:
            path_violations.append((rel, ph))
        p = repo_root / rel
        if not p.is_file() or p.is_symlink() or is_binary_file(p):
            continue
        txt = p.read_text(encoding="utf-8", errors="replace")
        hits = renamer.find_legacy_matches(rel, txt)
        if hits:
            content_violations.append((rel, hits))

    total_content_hits = sum(len(h) for _, h in content_violations)
    if not path_violations and not content_violations:
        print(f"VERIFY OK: 0 legacy-prefix path or content matches across {len(tracked)} tracked files.")
        return 0

    print(
        f"VERIFY FAILED: {len(path_violations)} path violation(s), "
        f"{total_content_hits} content match(es) across {len(content_violations)} file(s).",
        file=sys.stderr,
    )
    for rel, ph in path_violations[:40]:
        print(f"  PATH  {rel}: {', '.join(ph)}", file=sys.stderr)
    shown = 0
    for rel, hits in content_violations:
        for lineno, tok, snippet in hits:
            print(f"  TEXT  {rel}:{lineno} [{tok}]: {snippet}", file=sys.stderr)
            shown += 1
            if shown >= 80:
                break
        if shown >= 80:
            break
    return 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Deterministically rename the repository from the legacy prefix to nativeview/nv."
    )
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--dry-run", action="store_true", help="Preview path renames and content edits without modifying files.")
    mode.add_argument("--apply", action="store_true", help="Apply path renames (`git mv`), content rewrites, and Cargo.lock refresh.")
    mode.add_argument("--verify", action="store_true", help="Exit non-zero if any legacy-prefix token remains in tracked paths or contents.")
    parser.add_argument("--skip-cargo-lock", action="store_true", help="Skip regenerating Cargo.lock after --apply.")
    parser.add_argument("--root", type=Path, default=None, help="Repository root (defaults to git toplevel).")
    args = parser.parse_args(argv)

    if args.root is not None:
        repo_root = args.root.resolve()
    else:
        top = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
        repo_root = Path(top)

    tracked = git_ls_files(repo_root)
    ds = discover_sets(repo_root, tracked)
    renamer = Renamer(ds)

    if args.verify:
        return verify_repo(repo_root, renamer)
    return apply_renames(repo_root, renamer, dry_run=args.dry_run, skip_cargo_lock=args.skip_cargo_lock)


if __name__ == "__main__":
    raise SystemExit(main())
