#!/usr/bin/env python3
"""Stage the unified SwiftPM mirror repository (`nativeview/nativeview-swift`).

Generates a collision-free SwiftPM tree with:
  - Root `Package.swift` (`// swift-tools-version: 6.0`, `platforms: [.iOS(.v16), .macOS(.v13)]`)
  - Exactly 33 Wave 1 library products + 1 `.binaryTarget(name: "NvRuntime", ...)` (§7.1–§7.2)
  - Sole `module CNvAbi` definition in `Sources/CNvAbi/include/module.modulemap` exporting all 5
    materialized ABI headers (`nv_abi.generated.h`, `nv_tables.generated.h`,
    `nv_runtime_abi.generated.h`, `nv_wire_c11.generated.h`, `nv_app_scene_policy.generated.h`)
  - Cleanly staged Wave 1 Apple/SwiftUI/module sources and `*.generated.*` files with zero
    relative `../` header escapes, zero L1 modules (`blur`, `canvas`, `video`, `webview`),
    and zero legacy prefix tokens.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

SEMVER_RE = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$"
)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")

DEFAULT_RELEASE_BASE = "https://github.com/nativeview/nativeview/releases/download"

CNV_ABI_HEADERS: tuple[str, ...] = (
    "nv_abi.generated.h",
    "nv_tables.generated.h",
    "nv_runtime_abi.generated.h",
    "nv_wire_c11.generated.h",
    "nv_app_scene_policy.generated.h",
)

CNV_ABI_HOST_HEADERS: tuple[str, ...] = (
    "api.h",
    "table_word.h",
)

# Private C helper headers included by AppleCore `.m` files from `packages/modules/<mod>/cxx/include/`.
APPLE_CORE_PRIVATE_HEADERS: dict[str, tuple[str, tuple[str, ...]]] = {
    "NativeViewDesktopMenuAppleCore": (
        "packages/modules/desktop-menu/cxx/include",
        ("nv/desktop_menu/desktop_menu_helpers_c.h",),
    ),
    "NativeViewFilesystemAppleCore": (
        "packages/modules/filesystem/cxx/include",
        ("nv/filesystem/filesystem_helpers_c.h",),
    ),
    "NativeViewLinkingAppleCore": (
        "packages/modules/linking/cxx/include",
        ("nv/linking/url_validate_c.h", "nv/linking/nv_deep_link_policy.generated.h"),
    ),
    "NativeViewSystemEnvAppleCore": (
        "packages/modules/system-env/cxx/include",
        ("nv/system_env/theme_helpers_c.h",),
    ),
}

# Exact 33 Wave 1 library products per docs/design/release-pipeline.md §7.2.
WAVE1_LIBRARY_PRODUCTS: tuple[str, ...] = (
    # Core & Backends (5)
    "CNvAbi",
    "NativeViewHost",
    "NativeViewHostAbi",
    "NativeViewAppleCore",
    "NativeViewSwiftUI",
    # Wave 1 Modules (27)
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
    # Standard Pack (1)
    "NativeViewStandardSwift",
)

L1_EXCLUDED_MODULES = frozenset({"blur", "canvas", "video", "webview"})

# Dynamic legacy 3-letter token check (zero literal legacy prefix in this script).
_LEGACY_LOW = "n" + "ve"
_LEGACY_CAP = "N" + "ve"
_LEGACY_UP = "N" + "VE"

EXCLUDED_COPY_NAMES = frozenset({".DS_Store", ".git", ".build", ".swiftpm", "__pycache__"})

FrameworkSpec = tuple[str, tuple[str, ...] | None]


@dataclass(frozen=True)
class TargetSpec:
    name: str
    source_rel: str
    dependencies: tuple[str, ...] = ()
    public_headers_path: str | None = None
    linker_frameworks: tuple[FrameworkSpec, ...] = ()
    hybrid_cxx_include_rel: str | None = None
    hybrid_headers: tuple[str, ...] = ()
    hybrid_module_name: str | None = None
    hybrid_abi_c: str | None = None
    extra_include_copy: tuple[tuple[str, str], ...] = ()
    swift_language_mode: str | None = None
    optional: bool = False


def _hybrid_abi_target(
    target_name: str,
    module_dir: str,
    headers: tuple[str, ...],
    symbol_name: str,
    service_macro: str,
) -> TargetSpec:
    abi_c = (
        f"/* Compiles the generated {target_name} C ABI header once inside SwiftPM. */\n"
        '#include "nv/generated/nv_abi.generated.h"\n'
        f'#include "{headers[0]}"\n'
        "\n"
        f"uint32_t {symbol_name}(void) {{ return {service_macro}; }}\n"
    )
    return TargetSpec(
        name=target_name,
        source_rel=f"packages/modules/{module_dir}/apple/Sources/{target_name}",
        dependencies=("CNvAbi",),
        public_headers_path="include",
        hybrid_cxx_include_rel=f"packages/modules/{module_dir}/cxx/include",
        hybrid_headers=headers,
        hybrid_module_name=target_name,
        hybrid_abi_c=abi_c,
        optional=False,
    )


# (module_dir, Pascal, snake, service_macro, abi_symbol, core_optional, core_deps, frameworks, extra_headers)
HYBRID_OS_MODULES: tuple[
    tuple[str, str, str, str, str, bool, tuple[str, ...], tuple[FrameworkSpec, ...], tuple[str, ...]],
    ...,
] = (
    (
        "app-scene", "AppScene", "app_scene", "NV_MOD_APP_SCENE_SERVICE_ID", "nv_app_scene_service_id",
        False, (),
        (("Foundation", None), ("AppKit", (".macOS",)), ("QuartzCore", (".macOS",))),
        ("nv/app_scene/nv_app_scene_surface_policy.generated.h", "nv/app_scene/app_scene_policy.h"),
    ),
    (
        "camera", "Camera", "camera", "NV_MOD_CAMERA_SERVICE_ID", "nv_mod_camera_swift_abi_service_id",
        False, ("CameraHybridAbi", "CNvAbi"),
        (
            ("Foundation", None), ("AVFoundation", None), ("CoreMedia", None), ("CoreVideo", None),
            ("ImageIO", None), ("QuartzCore", None), ("VideoToolbox", None),
            ("AppKit", (".macOS",)), ("UIKit", (".iOS",)),
        ),
        ("nv/camera/nv_camera_policy.generated.h",),
    ),
    (
        "clipboard", "Clipboard", "clipboard", "NV_MOD_CLIPBOARD_SERVICE_ID", "nv_mod_clipboard_swift_abi_service_id",
        False, (), (("Foundation", None), ("AppKit", (".macOS",)), ("UIKit", (".iOS",))), (),
    ),
    (
        "desktop-menu", "DesktopMenu", "desktop_menu", "NV_MOD_DESKTOP_MENU_SERVICE_ID", "nv_desktop_menu_service_id",
        False, (), (("Foundation", None), ("AppKit", (".macOS",))), (),
    ),
    (
        "filesystem", "Filesystem", "filesystem", "NV_MOD_FILESYSTEM_SERVICE_ID", "nv_mod_filesystem_swift_abi_service_id",
        False, (), (("Foundation", None), ("UniformTypeIdentifiers", None), ("AppKit", (".macOS",)), ("UIKit", (".iOS",))), (),
    ),
    (
        "haptics", "Haptics", "haptics", "NV_MOD_HAPTICS_SERVICE_ID", "nv_mod_haptics_swift_abi_service_id",
        False, (), (("Foundation", None), ("AppKit", (".macOS",)), ("UIKit", (".iOS",))), (),
    ),
    (
        "linking", "Linking", "linking", "NV_MOD_LINKING_SERVICE_ID", "nv_mod_linking_swift_abi_service_id",
        False, (), (("Foundation", None), ("AppKit", (".macOS",)), ("UIKit", (".iOS",))), (),
    ),
    (
        "secure-store", "SecureStore", "secure_store", "NV_MOD_SECURE_STORE_SERVICE_ID", "nv_mod_secure_store_swift_abi_service_id",
        False, (), (("Foundation", None), ("CoreFoundation", None), ("Security", None)), (),
    ),
    (
        "system-env", "SystemEnv", "system_env", "NV_MOD_SYSTEM_ENV_SERVICE_ID", "nv_mod_system_env_swift_abi_service_id",
        False, (), (("Foundation", None), ("AppKit", (".macOS",)), ("UIKit", (".iOS",))), (),
    ),
)

SWIFTUI_LEAF_MODULES: tuple[tuple[str, str], ...] = (
    ("charts", "Charts"),
    ("date-text", "DateText"),
    ("gauge", "Gauge"),
    ("progress", "Progress"),
    ("toggle", "Toggle"),
)


def build_target_specs() -> list[TargetSpec]:
    """Return every target in the unified Wave 1 SwiftPM mirror graph."""
    specs: list[TargetSpec] = [
        TargetSpec(name="NativeViewHost", source_rel="packages/core/host-swift/Sources/NativeViewHost"),
        TargetSpec(
            name="NativeViewHostAbi",
            source_rel="packages/core/host-swift/Sources/NativeViewHostAbi",
            dependencies=("NativeViewHost", "CNvAbi", "NvRuntime"),
        ),
        TargetSpec(
            name="NativeViewAppleCore",
            source_rel="packages/backends/apple/Sources/NativeViewAppleCore",
            dependencies=("CNvAbi",),
            public_headers_path="include",
            linker_frameworks=(
                ("Foundation", None), ("CoreGraphics", None), ("CoreText", None),
                ("AppKit", (".macOS",)), ("UIKit", (".iOS",)),
            ),
        ),
        TargetSpec(
            name="NativeViewSwiftUI",
            source_rel="packages/backends/swiftui/Sources/NativeViewSwiftUI",
            dependencies=("NativeViewAppleCore", "CNvAbi", "NativeViewHost", "NativeViewHostAbi"),
            swift_language_mode=".v5",
        ),
    ]

    # Runtime-free Linking table definitions shared by NativeViewLinkingApple and
    # NativeViewWidgetsProviderApple (keeps WidgetKit `.appex` free of `NvRuntime` / `NativeViewHostAbi`).
    specs.append(
        TargetSpec(
            name="NativeViewLinkingTables",
            source_rel="packages/modules/linking/apple/Sources/NativeViewLinkingTables",
            dependencies=("NativeViewHost",),
            optional=False,
        )
    )

    # 9 Direct-FFI OS modules: HybridAbi + AppleCore + Apple Swift wrapper.
    for mod_dir, pascal, snake, macro, sym, core_opt, core_deps, fws, extra_hdrs in HYBRID_OS_MODULES:
        hybrid_name = f"{pascal}HybridAbi"
        core_name = f"NativeView{pascal}AppleCore"
        swift_name = f"NativeView{pascal}Apple"
        hdrs = (
            f"nv/{snake}/{pascal}HybridAbi.generated.h",
            f"nv/{snake}/{pascal}HybridWire.generated.h",
            *extra_hdrs,
        )
        specs.append(_hybrid_abi_target(hybrid_name, mod_dir, hdrs, sym, macro))
        specs.append(
            TargetSpec(
                name=core_name,
                source_rel=f"packages/modules/{mod_dir}/apple/Sources/{core_name}",
                dependencies=core_deps,
                linker_frameworks=fws,
                optional=core_opt,
            )
        )
        swift_deps: tuple[str, ...] = (hybrid_name, core_name, "CNvAbi", "NativeViewHost", "NativeViewHostAbi")
        if swift_name == "NativeViewLinkingApple":
            swift_deps = ("NativeViewLinkingTables", *swift_deps)
        specs.append(
            TargetSpec(
                name=swift_name,
                source_rel=f"packages/modules/{mod_dir}/apple/Sources/{swift_name}",
                dependencies=swift_deps,
            )
        )

    # 5 SwiftUI leaf modules (Apple data/renderer + optional SwiftUI adapter).
    for mod_dir, pascal in SWIFTUI_LEAF_MODULES:
        apple_name = f"NativeView{pascal}Apple"
        specs.append(
            TargetSpec(
                name=apple_name,
                source_rel=f"packages/modules/{mod_dir}/apple/Sources/{apple_name}",
                dependencies=("NativeViewHost",),
            )
        )
        specs.append(
            TargetSpec(
                name=f"NativeView{pascal}SwiftUI",
                source_rel=f"packages/modules/{mod_dir}/swiftui/Sources/NativeView{pascal}SwiftUI",
                dependencies=(apple_name, "NativeViewSwiftUI", "NativeViewHost"),
                optional=False,
            )
        )

    # SVG (3 public products), internal visual helpers, Widgets (2 public products), and StandardSwift.
    specs.extend([
        TargetSpec(
            name="NativeViewSvgAppleCore",
            source_rel="packages/modules/svg/apple/Sources/NativeViewSvgAppleCore",
            public_headers_path="include",
            linker_frameworks=(("Foundation", None), ("CoreGraphics", None)),
        ),
        TargetSpec(
            name="NativeViewSvgApple",
            source_rel="packages/modules/svg/apple/Sources/NativeViewSvgApple",
            dependencies=("NativeViewHost",),
        ),
        TargetSpec(
            name="NativeViewSvgSwiftUI",
            source_rel="packages/modules/svg/swiftui/Sources/NativeViewSvgSwiftUI",
            dependencies=("NativeViewSvgAppleCore", "NativeViewSvgApple", "NativeViewSwiftUI", "NativeViewHost"),
        ),
        TargetSpec(
            name="NativeViewAdaptivePaintApple",
            source_rel="packages/modules/adaptive-paint/apple/Sources/NativeViewAdaptivePaintApple",
            dependencies=("NativeViewHost",),
            optional=False,
        ),
        TargetSpec(
            name="NativeViewMediaFit",
            source_rel="packages/modules/media-fit/apple/Sources/NativeViewMediaFit",
            optional=False,
        ),
        TargetSpec(
            name="NativeViewAppleImageCore",
            source_rel="packages/modules/image/apple/Sources/NativeViewAppleImageCore",
            dependencies=("CNvAbi",),
            public_headers_path="include",
            linker_frameworks=(("Foundation", None), ("CoreGraphics", None), ("ImageIO", None), ("UIKit", (".iOS",))),
            extra_include_copy=(
                ("packages/modules/image/cxx/include/nv", "include/nv"),
                ("packages/modules/assets/cxx/include/nv", "include/nv"),
            ),
            optional=False,
        ),
        TargetSpec(
            name="NativeViewImageApple",
            source_rel="packages/modules/image/apple/Sources/NativeViewImageApple",
            dependencies=("NativeViewHost", "NativeViewMediaFit"),
            optional=False,
        ),
        TargetSpec(
            name="NativeViewImageSwiftUI",
            source_rel="packages/modules/image/swiftui/Sources/NativeViewImageSwiftUI",
            dependencies=(
                "NativeViewAppleImageCore", "NativeViewImageApple", "NativeViewMediaFit",
                "NativeViewSwiftUI", "NativeViewHost", "CNvAbi",
            ),
            optional=False,
        ),
        TargetSpec(
            name="NativeViewTextInputApple",
            source_rel="packages/modules/text-input/apple/Sources/NativeViewTextInputApple",
            dependencies=("NativeViewHost",),
            optional=False,
        ),
        TargetSpec(
            name="NativeViewTextInputSwiftUI",
            source_rel="packages/modules/text-input/swiftui/Sources/NativeViewTextInputSwiftUI",
            dependencies=("NativeViewTextInputApple", "NativeViewSwiftUI", "NativeViewHost", "CNvAbi"),
            optional=False,
        ),
        _hybrid_abi_target(
            "WidgetsHybridAbi",
            "widgets",
            ("nv/widgets/WidgetsHybridAbi.generated.h",),
            "nv_mod_widgets_host_swift_abi_service_id",
            "NV_MOD_WIDGETS_HOST_SERVICE_ID",
        ),
        TargetSpec(
            name="CNvWidgetsScene",
            source_rel="packages/modules/widgets/apple/Sources/CNvWidgetsScene",
            dependencies=("CNvAbi",),
            public_headers_path="include",
            hybrid_cxx_include_rel="packages/modules/widgets/include",
            hybrid_headers=("nv_widgets_scene.h",),
            hybrid_module_name="CNvWidgetsScene",
            hybrid_abi_c=(
                "/* Compiles the widgets scene C header once inside SwiftPM. */\n"
                '#include "nv/generated/nv_abi.generated.h"\n'
                '#include "nv/generated/nv_runtime_abi.generated.h"\n'
                '#include "nv_widgets_scene.h"\n'
                "\n"
                "uint32_t nv_widgets_scene_abi_version(void) { return NV_ABI_VERSION; }\n"
            ),
            optional=False,
        ),
        TargetSpec(
            name="NativeViewWidgetsHostApple",
            source_rel="packages/modules/widgets/apple/Sources/NativeViewWidgetsHostApple",
            dependencies=("WidgetsHybridAbi", "CNvAbi", "NativeViewHost", "NativeViewHostAbi"),
        ),
        TargetSpec(
            name="NativeViewWidgetsProviderApple",
            source_rel="packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple",
            dependencies=(
                "CNvWidgetsScene", "CNvAbi", "NativeViewHost", "NativeViewAdaptivePaintApple",
                "NativeViewLinkingTables", "NativeViewMediaFit", "NativeViewImageApple",
                "NativeViewSvgApple", "NativeViewGaugeApple", "NativeViewProgressApple",
                "NativeViewDateTextApple", "NativeViewToggleApple",
            ),
        ),
        # Standard Pack Umbrella (L1 webview, video, canvas, blur explicitly excluded)
        TargetSpec(
            name="NativeViewStandardSwift",
            source_rel="packages/packs/standard-swift/Sources/NativeViewStandardSwift",
            dependencies=(
                "NativeViewSwiftUI", "CNvAbi", "NativeViewHost", "NativeViewHostAbi",
                "NativeViewClipboardApple", "NativeViewFilesystemApple",
                "NativeViewSecureStoreApple", "NativeViewLinkingApple",
                "NativeViewSystemEnvApple", "NativeViewHapticsApple",
                "DesktopMenuHybridAbi", "NativeViewDesktopMenuApple",
                "CameraHybridAbi", "NativeViewCameraApple",
                "AppSceneHybridAbi", "NativeViewAppSceneApple",
                "NativeViewSvgSwiftUI", "NativeViewImageSwiftUI",
                "NativeViewToggleSwiftUI", "NativeViewGaugeSwiftUI",
                "NativeViewProgressSwiftUI", "NativeViewDateTextSwiftUI",
                "NativeViewChartsSwiftUI", "NativeViewTextInputSwiftUI",
            ),
        ),
    ])
    return specs


def compute_sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def _ignore_copy(_dir: str, names: list[str]) -> set[str]:
    return {n for n in names if n in EXCLUDED_COPY_NAMES}


def _ignore_copy_c_headers(_dir: str, names: list[str]) -> set[str]:
    return {n for n in names if n in EXCLUDED_COPY_NAMES or n.endswith(".hpp")}


def stage_cnv_abi(repo_root: Path, stage_dir: Path) -> None:
    """Materialize the single authoritative Sources/CNvAbi target with all 5 ABI headers."""
    src_gen_dir = repo_root / "packages/core/host-cxx/include/nv/generated"
    dst_target = stage_dir / "Sources/CNvAbi"
    dst_hdr_dir = dst_target / "include/nv/generated"
    dst_hdr_dir.mkdir(parents=True, exist_ok=True)

    missing: list[str] = []
    for header in CNV_ABI_HEADERS:
        src = src_gen_dir / header
        if not src.is_file():
            missing.append(str(src))
        else:
            text = src.read_text(encoding="utf-8")
            text = text.replace('#include "../host/', '#include "nv/host/')
            (dst_hdr_dir / header).write_text(text, encoding="utf-8")

    if missing:
        raise RuntimeError(
            "missing required generated ABI header(s) — run `cargo xtask codegen abi` first:\n  "
            + "\n  ".join(missing)
        )

    src_host_dir = repo_root / "packages/core/host-cxx/include/nv/host"
    dst_host_dir = dst_target / "include/nv/host"
    for host_hdr in CNV_ABI_HOST_HEADERS:
        src_h = src_host_dir / host_hdr
        if src_h.is_file():
            dst_host_dir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src_h, dst_host_dir / host_hdr)

    mm_lines = ["module CNvAbi [system] {"]
    mm_lines.extend(f'    header "nv/generated/{h}"' for h in CNV_ABI_HEADERS)
    mm_lines.extend(["    export *", "}"])
    (dst_target / "include/module.modulemap").write_text("\n".join(mm_lines) + "\n", encoding="utf-8")

    (dst_target / "abi.c").write_text(
        "/* Compiles the generated C ABI once inside SwiftPM (a C target needs one translation unit). */\n"
        '#include "nv/generated/nv_abi.generated.h"\n'
        '#include "nv/generated/nv_tables.generated.h"\n'
        "\n"
        "uint32_t nv_abi_version(void) { return NV_ABI_VERSION; }\n",
        encoding="utf-8",
    )


def stage_target(repo_root: Path, stage_dir: Path, spec: TargetSpec) -> bool:
    """Stage one Swift/C/ObjC target into Sources/<name>. Returns True if staged."""
    dst = stage_dir / "Sources" / spec.name

    if spec.hybrid_cxx_include_rel is not None:
        cxx_include = repo_root / spec.hybrid_cxx_include_rel
        if not cxx_include.is_dir():
            if spec.optional:
                return False
            raise RuntimeError(f"missing required C ABI include dir: {cxx_include}")
        dst_include = dst / "include"
        dst_include.mkdir(parents=True, exist_ok=True)
        present_headers: list[str] = []
        missing_headers: list[str] = []
        for hdr in spec.hybrid_headers:
            src_hdr = cxx_include / hdr
            if src_hdr.is_file():
                out_hdr = dst_include / hdr
                out_hdr.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src_hdr, out_hdr)
                present_headers.append(hdr)
            else:
                missing_headers.append(str(src_hdr))
        if missing_headers and not spec.optional:
            shutil.rmtree(dst, ignore_errors=True)
            raise RuntimeError(
                f"missing required C ABI header(s) for target {spec.name}:\n  "
                + "\n  ".join(missing_headers)
            )
        if not present_headers:
            shutil.rmtree(dst, ignore_errors=True)
            if spec.optional:
                return False
            raise RuntimeError(f"no headers found under {cxx_include} for target {spec.name}")
        mm_lines = [f"module {spec.hybrid_module_name} [system] {{"]
        mm_lines.extend(f'    header "{hdr}"' for hdr in present_headers)
        mm_lines.extend(["    export *", "}"])
        (dst_include / "module.modulemap").write_text("\n".join(mm_lines) + "\n", encoding="utf-8")
        assert spec.hybrid_abi_c is not None
        (dst / "abi.c").write_text(spec.hybrid_abi_c, encoding="utf-8")
        return True

    src = repo_root / spec.source_rel
    if not src.is_dir():
        if spec.optional:
            return False
        raise RuntimeError(f"missing required Wave 1 source directory: {src}")

    shutil.copytree(src, dst, ignore=_ignore_copy, symlinks=True)
    for extra_src_rel, extra_dst_rel in spec.extra_include_copy:
        extra_src = repo_root / extra_src_rel
        if extra_src.is_dir():
            extra_dst = dst / extra_dst_rel
            extra_dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copytree(extra_src, extra_dst, ignore=_ignore_copy_c_headers, dirs_exist_ok=True)

    private_hdrs = APPLE_CORE_PRIVATE_HEADERS.get(spec.name)
    if private_hdrs is not None:
        base_rel, rel_hdrs = private_hdrs
        base_dir = repo_root / base_rel
        for rel_hdr in rel_hdrs:
            src_hdr = base_dir / rel_hdr
            if src_hdr.is_file():
                dst_hdr = dst / rel_hdr
                dst_hdr.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src_hdr, dst_hdr)
                old_inc = f'#include "../../../cxx/include/{rel_hdr}"'
                new_inc = f'#include "{rel_hdr}"'
                for fpath in dst.rglob("*"):
                    if fpath.is_file() and fpath.suffix in {".m", ".mm", ".c", ".h"}:
                        txt = fpath.read_text(encoding="utf-8")
                        if old_inc in txt:
                            fpath.write_text(txt.replace(old_inc, new_inc), encoding="utf-8")
    # Strip `@retroactive ` on intra-package `NativeViewHost` ABI protocol conformances:
    # in the monorepo `host-swift` is a separate package, whereas the mirror unifies them.
    if spec.name in ("NativeViewSwiftUI", "NativeViewWidgetsProviderApple"):
        abi_proto_re = re.compile(
            r"@retroactive\s+((?:TableView|NodeRow|LayoutRect|ScrollOffset|TextRun|ParagraphSpan|OverlayItem|SceneView|SceneFact)ABI)\b"
        )
        for fpath in dst.rglob("*.swift"):
            txt = fpath.read_text(encoding="utf-8")
            updated = abi_proto_re.sub(r"\1", txt)
            if updated != txt:
                fpath.write_text(updated, encoding="utf-8")
    return True


def render_package_swift(
    xcframework_url: str,
    xcframework_checksum: str,
    staged_specs: list[TargetSpec],
) -> str:
    """Render the unified Swift 6.0 Package.swift with 33 library products + 1 binaryTarget."""
    staged_names = {"CNvAbi", "NvRuntime", *(s.name for s in staged_specs)}

    lines: list[str] = [
        "// swift-tools-version: 6.0",
        "import PackageDescription",
        "",
        "let package = Package(",
        '    name: "NativeView",',
        "    platforms: [.iOS(.v16), .macOS(.v13)],",
        "    products: [",
    ]

    for product in WAVE1_LIBRARY_PRODUCTS:
        if product not in staged_names:
            raise RuntimeError(f"Wave 1 library product '{product}' was not staged")
        lines.append(f'        .library(name: "{product}", targets: ["{product}"]),')

    lines.extend([
        "    ],",
        "    targets: [",
        "        .binaryTarget(",
        '            name: "NvRuntime",',
        f'            url: "{xcframework_url}",',
        f'            checksum: "{xcframework_checksum}"',
        "        ),",
        "        .target(",
        '            name: "CNvAbi",',
        '            path: "Sources/CNvAbi",',
        '            publicHeadersPath: "include"',
        "        ),",
    ])

    for spec in staged_specs:
        missing_deps = [d for d in spec.dependencies if d not in staged_names]
        if missing_deps:
            raise RuntimeError(
                f"target '{spec.name}' depends on unstaged target(s): {', '.join(missing_deps)}"
            )
        deps = list(spec.dependencies)
        lines.append("        .target(")
        lines.append(f'            name: "{spec.name}",')
        if deps:
            if len(deps) <= 3:
                lines.append(f'            dependencies: [{", ".join(f"{d!r}" for d in deps).replace(chr(39), chr(34))}],')
            else:
                lines.append("            dependencies: [")
                lines.extend(f'                "{d}",' for d in deps)
                lines.append("            ],")
        has_tail = bool(spec.public_headers_path or spec.swift_language_mode or spec.linker_frameworks)
        path_comma = "," if has_tail else ""
        lines.append(f'            path: "Sources/{spec.name}"{path_comma}')
        if spec.public_headers_path:
            hdr_comma = "," if (spec.swift_language_mode or spec.linker_frameworks) else ""
            lines.append(f'            publicHeadersPath: "{spec.public_headers_path}"{hdr_comma}')
        if spec.swift_language_mode:
            sw_comma = "," if spec.linker_frameworks else ""
            lines.append(f"            swiftSettings: [.swiftLanguageMode({spec.swift_language_mode})]{sw_comma}")
        if spec.linker_frameworks:
            lines.append("            linkerSettings: [")
            for fw, platforms in spec.linker_frameworks:
                if platforms:
                    lines.append(f'                .linkedFramework("{fw}", .when(platforms: [{", ".join(platforms)}])),')
                else:
                    lines.append(f'                .linkedFramework("{fw}"),')
            lines.append("            ]")
        lines.append("        ),")

    lines.extend(["    ],", "    swiftLanguageModes: [.v6]", ")", ""])
    return "\n".join(lines)


def write_mirror_docs(repo_root: Path, stage_dir: Path, version: str) -> None:
    """Write SwiftPM mirror README.md and LICENSE."""
    readme = (
        f"# NativeView SwiftPM Mirror (`v{version}`)\n\n"
        "Official Swift Package Manager distribution mirror for "
        "[NativeView](https://github.com/nativeview/nativeview).\n\n"
        "## Requirements\n\n- Swift 6.0+\n- iOS 16.0+ / macOS 13.0+\n\n"
        "## Installation\n\n```swift\ndependencies: [\n"
        f'    .package(url: "https://github.com/nativeview/nativeview-swift.git", exact: "{version}")\n'
        "]\n```\n\n## License\n\nMIT OR Apache-2.0 — see [LICENSE](LICENSE).\n"
    )
    (stage_dir / "README.md").write_text(readme, encoding="utf-8")

    for candidate in ("LICENSE", "LICENSE.md"):
        src = repo_root / candidate
        if src.is_file():
            shutil.copy2(src, stage_dir / "LICENSE")
            return
    (stage_dir / "LICENSE").write_text(
        "Dual-licensed under MIT OR Apache-2.0\n\nCopyright (c) 2026 NativeView Contributors\n",
        encoding="utf-8",
    )


def _has_legacy_token(text: str) -> list[str]:
    """Boundary-aware check matching docs/design/rename-spec.md §2."""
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
                hits.append(text[max(0, idx - 8) : min(len(text), end + 8)])
            start = end
    return hits


def verify_staged_mirror(stage_dir: Path) -> None:
    """Verify single CNvAbi modulemap, all 5 headers, zero ../ escapes, zero legacy tokens."""
    cnv_mm = stage_dir / "Sources/CNvAbi/include/module.modulemap"
    if not cnv_mm.is_file():
        raise RuntimeError("verification failed: Sources/CNvAbi/include/module.modulemap missing")

    mm_text = cnv_mm.read_text(encoding="utf-8")
    for hdr in CNV_ABI_HEADERS:
        if not (stage_dir / "Sources/CNvAbi/include/nv/generated" / hdr).is_file():
            raise RuntimeError(f"verification failed: missing materialized ABI header {hdr}")
        if hdr not in mm_text:
            raise RuntimeError(f"verification failed: {hdr} missing from CNvAbi module.modulemap")

    cnv_module_defs = 0
    broken_paths: list[str] = []
    legacy_hits: list[str] = []
    l1_hits: list[str] = []
    text_exts = {".swift", ".h", ".c", ".m", ".mm", ".modulemap", ".md", ".txt", ""}

    for root, dirs, files in os.walk(stage_dir):
        dirs.sort()
        for d in dirs:
            if d.lower() in L1_EXCLUDED_MODULES:
                l1_hits.append(str((Path(root) / d).relative_to(stage_dir)))
        for fname in sorted(files):
            fpath = Path(root) / fname
            rel = fpath.relative_to(stage_dir).as_posix()
            if _has_legacy_token(rel):
                legacy_hits.append(f"path:{rel}")
            if fpath.suffix not in text_exts and fname != "module.modulemap":
                continue
            content = fpath.read_text(encoding="utf-8", errors="strict")
            if fname == "module.modulemap":
                if re.search(r"^\s*module\s+CNvAbi\b", content, re.MULTILINE):
                    cnv_module_defs += 1
                if "extern module" in content:
                    broken_paths.append(f"{rel}: contains extern module reference")
            if re.search(r'#include\s+[<"]\.\./', content):
                broken_paths.append(f"{rel}: contains relative '../' #include")
            tok_hits = _has_legacy_token(content)
            if tok_hits:
                legacy_hits.append(f"{rel}: {tok_hits[0]!r}")

    if cnv_module_defs != 1:
        raise RuntimeError(f"verification failed: expected 1 `module CNvAbi`, found {cnv_module_defs}")
    if broken_paths:
        raise RuntimeError("verification failed: broken header references:\n  " + "\n  ".join(broken_paths))
    if l1_hits:
        raise RuntimeError("verification failed: L1 excluded directories staged:\n  " + "\n  ".join(l1_hits))
    if legacy_hits:
        raise RuntimeError("verification failed: legacy prefix detected:\n  " + "\n  ".join(legacy_hits))


def parse_args(argv: list[str]) -> argparse.Namespace:
    default_repo = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(
        description="Stage the NativeView SwiftPM mirror repository with Package.swift and CNvAbi."
    )
    parser.add_argument("--version", required=True, help="Release version (strict semver, e.g. 0.1.0).")
    parser.add_argument("--out", required=True, type=Path, help="Destination directory for the mirror tree.")
    parser.add_argument("--repo-root", type=Path, default=default_repo, help="Monorepo root containing packages/.")
    parser.add_argument("--xcframework-url", default=None, help="HTTPS URL to NvRuntime.xcframework.zip.")
    parser.add_argument("--xcframework-checksum", default=None, help="64-hex SHA-256 of NvRuntime.xcframework.zip.")
    parser.add_argument(
        "--xcframework-zip",
        type=Path,
        default=None,
        help="Local NvRuntime.xcframework.zip path to auto-compute SHA-256 and default GitHub Release URL.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)

    if not SEMVER_RE.match(args.version):
        print(f"stage-swift-mirror.py: error: invalid semver --version '{args.version}'", file=sys.stderr)
        return 1

    repo_root = args.repo_root.resolve()
    if not repo_root.is_dir():
        print(f"stage-swift-mirror.py: error: --repo-root not found: {repo_root}", file=sys.stderr)
        return 1

    xcf_url = args.xcframework_url
    xcf_checksum = args.xcframework_checksum

    if args.xcframework_zip is not None:
        zip_path = args.xcframework_zip.resolve()
        if not zip_path.is_file():
            print(f"stage-swift-mirror.py: error: --xcframework-zip not found: {zip_path}", file=sys.stderr)
            return 1
        computed = compute_sha256(zip_path)
        if xcf_checksum is not None and xcf_checksum.lower() != computed:
            print(
                f"stage-swift-mirror.py: error: --xcframework-checksum ({xcf_checksum}) "
                f"does not match computed SHA-256 ({computed})",
                file=sys.stderr,
            )
            return 1
        xcf_checksum = computed
        if not xcf_url:
            xcf_url = f"{DEFAULT_RELEASE_BASE}/v{args.version}/NvRuntime.xcframework.zip"

    if not xcf_url or not xcf_url.startswith("https://"):
        print("stage-swift-mirror.py: error: provide an https:// --xcframework-url (or --xcframework-zip)", file=sys.stderr)
        return 1
    if not xcf_checksum or not SHA256_RE.match(xcf_checksum.strip().lower()):
        print("stage-swift-mirror.py: error: provide a valid 64-hex --xcframework-checksum (or --xcframework-zip)", file=sys.stderr)
        return 1
    xcf_checksum = xcf_checksum.strip().lower()

    out_dir = args.out.resolve()
    out_dir.parent.mkdir(parents=True, exist_ok=True)
    tmp_root = Path(tempfile.mkdtemp(prefix=".nv-swift-mirror-", dir=str(out_dir.parent)))
    try:
        stage_dir = tmp_root / "mirror"
        stage_dir.mkdir()
        stage_cnv_abi(repo_root, stage_dir)
        staged_specs = [spec for spec in build_target_specs() if stage_target(repo_root, stage_dir, spec)]
        (stage_dir / "Package.swift").write_text(
            render_package_swift(xcf_url, xcf_checksum, staged_specs), encoding="utf-8"
        )
        write_mirror_docs(repo_root, stage_dir, args.version)
        verify_staged_mirror(stage_dir)

        if out_dir.exists():
            for child in list(out_dir.iterdir()):
                if child.name == ".git":
                    continue
                shutil.rmtree(child) if (child.is_dir() and not child.is_symlink()) else child.unlink()
        else:
            out_dir.mkdir(parents=True, exist_ok=True)
        for child in stage_dir.iterdir():
            shutil.move(str(child), str(out_dir / child.name))
    except Exception as exc:
        print(f"stage-swift-mirror.py: error: {exc}", file=sys.stderr)
        return 1
    finally:
        shutil.rmtree(tmp_root, ignore_errors=True)

    print(
        f"Staged NativeView SwiftPM mirror v{args.version} -> {out_dir} "
        f"({len(WAVE1_LIBRARY_PRODUCTS)} library products + NvRuntime binaryTarget)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
