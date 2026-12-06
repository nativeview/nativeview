#!/usr/bin/env python3
"""Verify cross-ecosystem release version parity across Cargo, npm, Gradle, and Dart/Flutter.

Checks:
  - Root Cargo.toml [workspace.package].version
  - Wave 1 @nativeview/* package.json manifests (when present; required with --strict)
  - Gradle release version (gradle/gradle.properties / gradle.properties)
  - Wave 1 nativeview_* pubspec.yaml manifests (when present; required with --strict)
  - Native podspec version manifests (packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec)
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path

try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:  # pragma: no cover
    tomllib = None  # type: ignore[assignment]

SEMVER_RE = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$"
)

WAVE1_NPM_MANIFESTS: tuple[str, ...] = (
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

WAVE1_PUB_MANIFESTS: tuple[str, ...] = (
    # Layer 0 (2)
    "packages/core/host-dart/pubspec.yaml",
    "packages/modules/media-fit/dart/pubspec.yaml",
    # Layer 1 (16)
    "packages/backends/flutter/pubspec.yaml",
    "packages/modules/camera/dart/pubspec.yaml",
    "packages/modules/charts/dart/pubspec.yaml",
    "packages/modules/clipboard/dart/pubspec.yaml",
    "packages/modules/date-text/dart/pubspec.yaml",
    "packages/modules/filesystem/dart/pubspec.yaml",
    "packages/modules/gauge/dart/pubspec.yaml",
    "packages/modules/haptics/dart/pubspec.yaml",
    "packages/modules/image/dart/pubspec.yaml",
    "packages/modules/linking/dart/pubspec.yaml",
    "packages/modules/progress/dart/pubspec.yaml",
    "packages/modules/secure-store/dart/pubspec.yaml",
    "packages/modules/svg/dart/pubspec.yaml",
    "packages/modules/system-env/dart/pubspec.yaml",
    "packages/modules/text-input/dart/pubspec.yaml",
    "packages/modules/toggle/dart/pubspec.yaml",
    # Layer 2 (9)
    "packages/modules/camera/flutter/pubspec.yaml",
    "packages/modules/charts/flutter/pubspec.yaml",
    "packages/modules/date-text/flutter/pubspec.yaml",
    "packages/modules/gauge/flutter/pubspec.yaml",
    "packages/modules/image/flutter/pubspec.yaml",
    "packages/modules/progress/flutter/pubspec.yaml",
    "packages/modules/svg/flutter/pubspec.yaml",
    "packages/modules/text-input/flutter/pubspec.yaml",
    "packages/modules/toggle/flutter/pubspec.yaml",
    # Layer 2 (1)
    "packages/tools/test-support/flutter/pubspec.yaml",
    # Layer 4 (1)
    "packages/packs/standard-flutter/pubspec.yaml",
)

PODSPEC_MANIFESTS: tuple[str, ...] = (
    "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec",
)

GRADLE_PROPERTY_FILES: tuple[str, ...] = (
    "gradle/gradle.properties",
    "gradle.properties",
)

GRADLE_PUBLISH_FILES: tuple[str, ...] = (
    "gradle/publish-settings.gradle.kts",
    "gradle/publish-build.gradle.kts",
)

GRADLE_PROP_VERSION_RE = re.compile(
    r"^\s*(?:version|VERSION_NAME|nativeviewVersion)\s*=\s*([^\s#]+)\s*$"
)
GRADLE_KTS_GET_OR_ELSE_RE = re.compile(
    r'providers\.gradleProperty\("nativeviewVersion"\)\.getOrElse\("([^"]+)"\)'
)
GRADLE_KTS_VERSION_RE = re.compile(
    r'^\s*(?:val\s+releaseVersion\s*=|version\s*=)\s*"([^"]+)"'
)
GRADLE_SETTINGS_ARTIFACT_RE = re.compile(
    r'"(nativeview-[A-Za-z0-9-]+)"\s+to\s+"([^"]+)"'
)
PUBSPEC_VERSION_RE = re.compile(r"^version:\s*([^\s#]+)\s*$")
PODSPEC_VERSION_RE = re.compile(r"""^\s*s\.version\s*=\s*['"]([^'"]+)['"]""")


@dataclass(frozen=True)
class CheckResult:
    ecosystem: str
    rel_path: str
    expected: str
    actual: str | None
    status: str  # "OK", "MISMATCH", "MISSING"


def is_valid_semver(version: str) -> bool:
    return bool(SEMVER_RE.match(version))


def parse_cargo_workspace_version(cargo_toml: Path) -> str | None:
    text = cargo_toml.read_text(encoding="utf-8")
    if tomllib is not None:
        data = tomllib.loads(text)
        ws_pkg = data.get("workspace", {}).get("package", {})
        ver = ws_pkg.get("version")
        return str(ver) if isinstance(ver, str) else None

    in_ws_pkg = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_ws_pkg = stripped == "[workspace.package]"
            continue
        if in_ws_pkg:
            m = re.match(r'^version\s*=\s*"([^"]+)"', stripped)
            if m:
                return m.group(1)
    return None


def parse_package_json_version(pkg_json: Path) -> str | None:
    data = json.loads(pkg_json.read_text(encoding="utf-8"))
    ver = data.get("version")
    return str(ver) if isinstance(ver, str) else None


def parse_gradle_properties_version(props_path: Path) -> str | None:
    for raw in props_path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or line.startswith("!"):
            continue
        m = GRADLE_PROP_VERSION_RE.match(line)
        if m:
            return m.group(1).strip().strip('"').strip("'")
    return None


def parse_gradle_kts_version(kts_path: Path) -> str | None:
    for raw in kts_path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("//"):
            continue
        m_prop = GRADLE_KTS_GET_OR_ELSE_RE.search(line)
        if m_prop:
            return m_prop.group(1).strip()
        m = GRADLE_KTS_VERSION_RE.match(line)
        if m:
            return m.group(1).strip()
    return None


def discover_gradle_wave1_projects(settings_path: Path) -> list[str]:
    if not settings_path.is_file():
        return []
    text = settings_path.read_text(encoding="utf-8")
    return [m.group(2) for m in GRADLE_SETTINGS_ARTIFACT_RE.finditer(text)]


def parse_pubspec_version(pubspec_path: Path) -> str | None:
    for raw in pubspec_path.read_text(encoding="utf-8").splitlines():
        if raw.startswith(" ") or raw.startswith("\t") or raw.startswith("#"):
            continue
        m = PUBSPEC_VERSION_RE.match(raw.rstrip())
        if m:
            return m.group(1).strip().strip('"').strip("'")
    return None


def parse_podspec_version(podspec_path: Path) -> str | None:
    for raw in podspec_path.read_text(encoding="utf-8").splitlines():
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            continue
        m = PODSPEC_VERSION_RE.match(raw)
        if m:
            return m.group(1).strip()
    return None


def check_versions(repo_root: Path, expected: str, strict: bool = False) -> list[CheckResult]:
    results: list[CheckResult] = []

    # 1. Cargo workspace version (always required)
    cargo_path = repo_root / "Cargo.toml"
    if not cargo_path.is_file():
        results.append(CheckResult("cargo", "Cargo.toml", expected, None, "MISSING"))
    else:
        actual = parse_cargo_workspace_version(cargo_path)
        status = "OK" if actual == expected else "MISMATCH"
        results.append(CheckResult("cargo", "Cargo.toml", expected, actual, status))

    # 2. Wave 1 npm package.json files
    for rel in WAVE1_NPM_MANIFESTS:
        path = repo_root / rel
        if not path.is_file():
            if strict:
                results.append(CheckResult("npm", rel, expected, None, "MISSING"))
            continue
        actual = parse_package_json_version(path)
        status = "OK" if actual == expected else "MISMATCH"
        results.append(CheckResult("npm", rel, expected, actual, status))

    # 3. Gradle version declarations
    gradle_found = False
    for rel in GRADLE_PROPERTY_FILES:
        path = repo_root / rel
        if not path.is_file():
            continue
        actual = parse_gradle_properties_version(path)
        if actual is not None:
            gradle_found = True
            status = "OK" if actual == expected else "MISMATCH"
            results.append(CheckResult("gradle", rel, expected, actual, status))

    for rel in GRADLE_PUBLISH_FILES:
        path = repo_root / rel
        if not path.is_file():
            continue
        actual = parse_gradle_kts_version(path)
        if actual is not None:
            gradle_found = True
            status = "OK" if actual == expected else "MISMATCH"
            results.append(CheckResult("gradle", rel, expected, actual, status))

    publish_settings = repo_root / "gradle/publish-settings.gradle.kts"
    if publish_settings.is_file():
        for proj_dir in discover_gradle_wave1_projects(publish_settings):
            rel = f"{proj_dir}/build.gradle.kts"
            path = repo_root / rel
            if not path.is_file():
                if strict:
                    results.append(CheckResult("gradle", rel, expected, None, "MISSING"))
                continue
            actual = parse_gradle_kts_version(path)
            if actual is not None:
                gradle_found = True
                status = "OK" if actual == expected else "MISMATCH"
                results.append(CheckResult("gradle", rel, expected, actual, status))
            elif strict:
                results.append(CheckResult("gradle", rel, expected, None, "MISMATCH"))

    if strict and not gradle_found:
        results.append(
            CheckResult(
                "gradle",
                "gradle.properties | gradle/publish-settings.gradle.kts",
                expected,
                None,
                "MISSING",
            )
        )

    # 4. Wave 1 Dart/Flutter pubspec.yaml files
    for rel in WAVE1_PUB_MANIFESTS:
        path = repo_root / rel
        if not path.is_file():
            if strict:
                results.append(CheckResult("pub", rel, expected, None, "MISSING"))
            continue
        actual = parse_pubspec_version(path)
        status = "OK" if actual == expected else "MISMATCH"
        results.append(CheckResult("pub", rel, expected, actual, status))

    # 5. Native podspec version declarations
    for rel in PODSPEC_MANIFESTS:
        path = repo_root / rel
        if not path.is_file():
            if strict:
                results.append(CheckResult("podspec", rel, expected, None, "MISSING"))
            continue
        actual = parse_podspec_version(path)
        status = "OK" if actual == expected else "MISMATCH"
        results.append(CheckResult("podspec", rel, expected, actual, status))

    return results


def format_table(results: list[CheckResult]) -> str:
    headers = ("Ecosystem", "Manifest", "Expected", "Actual", "Status")
    rows = [
        (r.ecosystem, r.rel_path, r.expected, r.actual if r.actual is not None else "<missing>", r.status)
        for r in results
    ]
    widths = [
        max(len(headers[i]), *(len(row[i]) for row in rows)) if rows else len(headers[i])
        for i in range(len(headers))
    ]
    sep = "+-" + "-+-".join("-" * w for w in widths) + "-+"
    lines = [
        sep,
        "| " + " | ".join(headers[i].ljust(widths[i]) for i in range(len(headers))) + " |",
        sep,
    ]
    for row in rows:
        lines.append("| " + " | ".join(row[i].ljust(widths[i]) for i in range(len(row))) + " |")
    lines.append(sep)
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify cross-ecosystem release version parity."
    )
    parser.add_argument(
        "--version",
        required=True,
        help="Expected SemVer release version without leading 'v' (e.g. 0.1.0 or 0.1.0-rc.1).",
    )
    parser.add_argument(
        "--repo-root",
        default=None,
        help="Repository root directory (defaults to parent of scripts/).",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Fail if any expected Wave 1 manifest or Gradle version property is missing.",
    )
    args = parser.parse_args(argv)

    if not is_valid_semver(args.version):
        print(
            f"error: invalid SemVer version {args.version!r} (expected X.Y.Z or X.Y.Z-prerelease without leading 'v')",
            file=sys.stderr,
        )
        return 2

    repo_root = (
        Path(args.repo_root).resolve()
        if args.repo_root
        else Path(__file__).resolve().parent.parent
    )
    if not repo_root.is_dir():
        print(f"error: repo root does not exist: {repo_root}", file=sys.stderr)
        return 2

    results = check_versions(repo_root, args.version, strict=args.strict)
    failures = [r for r in results if r.status != "OK"]

    if failures:
        print(f"Version parity check FAILED for {args.version} ({len(failures)} issue(s)):", file=sys.stderr)
        print(format_table(failures), file=sys.stderr)
        return 1

    print(f"Version parity check PASSED for {args.version} ({len(results)} manifest(s) verified):")
    print(format_table(results))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
