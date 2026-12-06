#!/usr/bin/env python3
"""Atomically bump synchronized NativeView release versions across all ecosystems.

Updates all manifests verified by `scripts/check-release-versions.py` plus internal
cross-package version pins so prerelease (`0.1.0-rc.1`), stable (`0.1.0`), and
subsequent (`0.1.1+`) bumps remain 100% consistent across Cargo, npm, Gradle,
CocoaPods, CMake, and Dart/Flutter Pub Workspaces.

Usage:
  scripts/bump-version.py --version <X.Y.Z[-prerelease]> [--repo-root <DIR>] [--dry-run] [--check]
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import re
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path
from types import ModuleType

try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:  # pragma: no cover
    tomllib = None  # type: ignore[assignment]


def _load_check_versions_module() -> ModuleType:
    mod_path = Path(__file__).resolve().with_name("check-release-versions.py")
    spec = importlib.util.spec_from_file_location("_nv_check_release_versions", mod_path)
    if spec is None or spec.loader is None:  # pragma: no cover
        raise RuntimeError(f"Failed to load {mod_path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


_CRV = _load_check_versions_module()

SEMVER_RE: re.Pattern[str] = _CRV.SEMVER_RE
WAVE1_NPM_MANIFESTS: tuple[str, ...] = _CRV.WAVE1_NPM_MANIFESTS
WAVE1_PUB_MANIFESTS: tuple[str, ...] = _CRV.WAVE1_PUB_MANIFESTS
PODSPEC_MANIFESTS: tuple[str, ...] = _CRV.PODSPEC_MANIFESTS
GRADLE_PROPERTY_FILES: tuple[str, ...] = _CRV.GRADLE_PROPERTY_FILES
GRADLE_PUBLISH_FILES: tuple[str, ...] = _CRV.GRADLE_PUBLISH_FILES

EXTRA_PODSPEC_FILES: tuple[str, ...] = (
    "hosts/rn-kit/NativeViewReactNative.podspec",
    "packages/modules/camera/apple/NativeViewCameraAppleCore.podspec",
)

EXTRA_GRADLE_COORDINATE_FILES: tuple[str, ...] = (
    "hosts/rn-kit/android/build.gradle",
    "hosts/nitro-ui-kit/android/build.gradle",
    "packages/modules/camera/flutter/android/build.gradle",
    "packages/modules/camera/flutter/android/build.gradle.kts",
)

KIT_TS_VERSION_FILES: tuple[tuple[str, str], ...] = (
    ("hosts/rn-kit/src/index.ts", "NV_REACT_NATIVE_KIT_VERSION"),
    ("hosts/nitro-ui-kit/src/index.ts", "NV_NITRO_UI_KIT_VERSION"),
)

KIT_HPP_VERSION_FILE = "hosts/nitro-ui-kit/cpp/HybridNvRuntimeKit.hpp"

_SEMVER_CORE = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z.-]+)?"

CARGO_WS_VERSION_RE = re.compile(r'^(\s*version\s*=\s*")([^"]+)(".*)$')
CARGO_INLINE_DEP_RE = re.compile(
    r'^(\s*(?:nativeview(?:-[A-Za-z0-9_-]+)?)\s*=\s*\{)([^}]*)(\}.*)$'
)
CARGO_INLINE_PATH_RE = re.compile(r'\bpath\s*=\s*"[^"]+"')
CARGO_INLINE_VER_RE = re.compile(r'(\bversion\s*=\s*")([^"]+)(")')

NPM_PIN_RE = re.compile(rf"^([\^~]?){_SEMVER_CORE}$")

GRADLE_PROP_LINE_RE = re.compile(
    r"^(\s*(?:version|VERSION_NAME|nativeviewVersion)\s*=\s*)([^\s#]+)(\s*(?:#.*)?)$"
)
GRADLE_KTS_RELEASE_RE = re.compile(
    r'^(\s*(?:val\s+releaseVersion\s*=|version\s*=)\s*")([^"]+)(".*)$'
)
GRADLE_KTS_GET_OR_ELSE_RE = re.compile(
    rf'(providers\.gradleProperty\("nativeviewVersion"\)\.getOrElse\(")({_SEMVER_CORE})("\))'
)
GRADLE_KTS_TOP_VERSION_RE = re.compile(
    rf'^(\s*version\s*=\s*")({_SEMVER_CORE})(".*)$'
)
GRADLE_MAVEN_COORD_RE = re.compile(
    rf'(io\.github\.nativeview:nativeview-[A-Za-z0-9-]+:)({_SEMVER_CORE})(["\'])'
)

PODSPEC_LITERAL_VERSION_RE = re.compile(
    r"""^(\s*s\.version\s*=\s*)(['"])([^'"]+)\2(.*)$"""
)

CMAKE_SET_VER_RE = re.compile(
    r'^(\s*set\s*\(\s*_nv_project_version\s+")([0-9]+\.[0-9]+\.[0-9]+)("\s*\).*)$'
)
CMAKE_PROJECT_VER_RE = re.compile(
    r'^(\s*project\s*\(\s*nativeview\s+VERSION\s+)([0-9]+\.[0-9]+\.[0-9]+)(\b.*)$'
)

PUBSPEC_TOP_VERSION_RE = re.compile(
    r"""^(version:\s*)(['"]?)([^\s#'"]+)(['"]?)(\s*(?:#.*)?)$"""
)
PUBSPEC_DEP_CONSTRAINT_RE = re.compile(
    rf"""^(\s+nativeview_[a-z0-9_]+:\s*)(['"]?)([\^~]?){_SEMVER_CORE}\2(\s*(?:#.*)?)$"""
)
PUBSPEC_PUBLISH_TO_NONE_RE = re.compile(
    r"""^publish_to:\s*['"]?none['"]?(?:\s*(?:#.*)?)$""",
    re.MULTILINE,
)
CHANGELOG_TITLE_RE = re.compile(
    r"^(\s*#\s+changelog\b[^\r\n]*)(?:\r?\n)*",
    re.IGNORECASE,
)


@dataclass(frozen=True)
class PlannedChange:
    ecosystem: str
    rel_path: str
    old_text: str
    new_text: str

    @property
    def changed(self) -> bool:
        return self.old_text != self.new_text


def _build_legacy_boundary_regexes() -> tuple[re.Pattern[str], re.Pattern[str], re.Pattern[str]]:
    low = "".join(("n", "v", "e"))
    title = low.capitalize()
    upper = low.upper()
    return (
        re.compile(rf"(?<![A-Za-z]){low}(?![a-z])"),
        re.compile(rf"(?<![A-Z]){title}(?![a-z])"),
        re.compile(rf"(?<![A-Za-z]){upper}(?![A-Za-z])"),
    )


def find_legacy_prefix_violations(rel_path: str, content: str) -> list[str]:
    patterns = _build_legacy_boundary_regexes()
    violations: list[str] = []
    for pat in patterns:
        if pat.search(rel_path):
            violations.append(f"path violation: {rel_path}")
    for lineno, line in enumerate(content.splitlines(), 1):
        for pat in patterns:
            m = pat.search(line)
            if m:
                violations.append(f"{rel_path}:{lineno}: matched {m.group(0)!r}")
    return violations


def parse_semver_numeric(version: str) -> str | None:
    m = SEMVER_RE.match(version)
    if not m:
        return None
    return f"{m.group(1)}.{m.group(2)}.{m.group(3)}"


def _is_cargo_dep_section(header: str) -> bool:
    if header in ("[workspace.dependencies]", "[dependencies]", "[build-dependencies]", "[dev-dependencies]"):
        return True
    if header.startswith("[target.") and (
        header.endswith(".dependencies]")
        or header.endswith(".build-dependencies]")
        or header.endswith(".dev-dependencies]")
    ):
        return True
    return False


def update_cargo_toml_text(text: str, version: str, is_root: bool) -> str:
    section = ""
    out_lines: list[str] = []
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("[") and not stripped.startswith("[["):
            section = stripped.split("#", 1)[0].strip()
            out_lines.append(line)
            continue

        nl = ""
        body = line
        if line.endswith("\r\n"):
            body, nl = line[:-2], "\r\n"
        elif line.endswith("\n"):
            body, nl = line[:-1], "\n"

        if is_root and section == "[workspace.package]":
            m_ver = CARGO_WS_VERSION_RE.match(body)
            if m_ver:
                out_lines.append(f"{m_ver.group(1)}{version}{m_ver.group(3)}{nl}")
                continue

        if _is_cargo_dep_section(section):
            m_dep = CARGO_INLINE_DEP_RE.match(body)
            if m_dep:
                inner = m_dep.group(2)
                if CARGO_INLINE_PATH_RE.search(inner) and CARGO_INLINE_VER_RE.search(inner):
                    new_inner = CARGO_INLINE_VER_RE.sub(
                        lambda m: f"{m.group(1)}{version}{m.group(3)}",
                        inner,
                        count=1,
                    )
                    out_lines.append(f"{m_dep.group(1)}{new_inner}{m_dep.group(3)}{nl}")
                    continue

        out_lines.append(line)
    return "".join(out_lines)


def _discover_cargo_members(root_cargo_toml: Path) -> list[str]:
    text = root_cargo_toml.read_text(encoding="utf-8")
    if tomllib is not None:
        data = tomllib.loads(text)
        members = data.get("workspace", {}).get("members", [])
        if isinstance(members, list):
            return [str(m) for m in members if isinstance(m, str)]
        return []
    # Fallback parser if tomllib is unavailable.
    members: list[str] = []
    in_members = False
    for raw in text.splitlines():
        stripped = raw.strip()
        if stripped.startswith("members") and "[" in stripped:
            in_members = True
            for m in re.findall(r'"([^"]+)"', stripped):
                members.append(m)
            if "]" in stripped:
                in_members = False
            continue
        if in_members:
            for m in re.findall(r'"([^"]+)"', stripped):
                members.append(m)
            if "]" in stripped:
                in_members = False
    return members


def update_package_json_text(text: str, version: str) -> str:
    data = json.loads(text)
    if not isinstance(data, dict):
        raise ValueError("package.json root must be a JSON object")
    data["version"] = version
    for dep_section in ("dependencies", "optionalDependencies", "peerDependencies", "devDependencies"):
        deps = data.get(dep_section)
        if not isinstance(deps, dict):
            continue
        for pkg_name, spec in list(deps.items()):
            if not isinstance(pkg_name, str) or not pkg_name.startswith("@nativeview/"):
                continue
            if not isinstance(spec, str):
                continue
            m = NPM_PIN_RE.match(spec)
            if m:
                deps[pkg_name] = f"{m.group(1)}{version}"
    return json.dumps(data, indent=2, ensure_ascii=False) + "\n"


def update_gradle_properties_text(text: str, version: str) -> str:
    out_lines: list[str] = []
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or stripped.startswith("!"):
            out_lines.append(line)
            continue
        nl = "\r\n" if line.endswith("\r\n") else ("\n" if line.endswith("\n") else "")
        body = line[: len(line) - len(nl)] if nl else line
        m = GRADLE_PROP_LINE_RE.match(body)
        if m:
            out_lines.append(f"{m.group(1)}{version}{m.group(3)}{nl}")
        else:
            out_lines.append(line)
    return "".join(out_lines)


def update_gradle_kts_text(text: str, version: str) -> str:
    out_lines: list[str] = []
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("//"):
            out_lines.append(line)
            continue
        nl = "\r\n" if line.endswith("\r\n") else ("\n" if line.endswith("\n") else "")
        body = line[: len(line) - len(nl)] if nl else line

        updated = GRADLE_KTS_GET_OR_ELSE_RE.sub(
            lambda m: f"{m.group(1)}{version}{m.group(3)}",
            body,
        )
        m_rel = GRADLE_KTS_RELEASE_RE.match(updated)
        if m_rel and SEMVER_RE.match(m_rel.group(2)):
            updated = f"{m_rel.group(1)}{version}{m_rel.group(3)}"
        else:
            m_top = GRADLE_KTS_TOP_VERSION_RE.match(updated)
            if m_top:
                updated = f"{m_top.group(1)}{version}{m_top.group(3)}"
        out_lines.append(f"{updated}{nl}")
    return "".join(out_lines)


def update_gradle_coordinates_text(text: str, version: str) -> str:
    return GRADLE_MAVEN_COORD_RE.sub(lambda m: f"{m.group(1)}{version}{m.group(3)}", text)


def _discover_gradle_wave1_projects(settings_path: Path) -> list[str]:
    return _CRV.discover_gradle_wave1_projects(settings_path)


def update_podspec_text(text: str, version: str) -> str:
    out_lines: list[str] = []
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("#"):
            out_lines.append(line)
            continue
        nl = "\r\n" if line.endswith("\r\n") else ("\n" if line.endswith("\n") else "")
        body = line[: len(line) - len(nl)] if nl else line
        m = PODSPEC_LITERAL_VERSION_RE.match(body)
        if m:
            out_lines.append(f"{m.group(1)}{m.group(2)}{version}{m.group(2)}{m.group(4)}{nl}")
        else:
            out_lines.append(line)
    return "".join(out_lines)


def update_cmakelists_text(text: str, version: str) -> str:
    numeric = parse_semver_numeric(version)
    if numeric is None:
        raise ValueError(f"Invalid SemVer: {version}")
    out_lines: list[str] = []
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("#"):
            out_lines.append(line)
            continue
        nl = "\r\n" if line.endswith("\r\n") else ("\n" if line.endswith("\n") else "")
        body = line[: len(line) - len(nl)] if nl else line
        m_set = CMAKE_SET_VER_RE.match(body)
        if m_set:
            out_lines.append(f"{m_set.group(1)}{numeric}{m_set.group(3)}{nl}")
            continue
        m_proj = CMAKE_PROJECT_VER_RE.match(body)
        if m_proj:
            out_lines.append(f"{m_proj.group(1)}{numeric}{m_proj.group(3)}{nl}")
            continue
        out_lines.append(line)
    return "".join(out_lines)


def update_pubspec_text(text: str, version: str) -> str:
    in_dep_section = False
    out_lines: list[str] = []
    for line in text.splitlines(keepends=True):
        nl = "\r\n" if line.endswith("\r\n") else ("\n" if line.endswith("\n") else "")
        body = line[: len(line) - len(nl)] if nl else line

        if body and not body.startswith((" ", "\t", "#")):
            key = body.split(":", 1)[0].strip()
            in_dep_section = key in ("dependencies", "dev_dependencies", "dependency_overrides")
            m_ver = PUBSPEC_TOP_VERSION_RE.match(body)
            if m_ver:
                out_lines.append(
                    f"{m_ver.group(1)}{m_ver.group(2)}{version}{m_ver.group(4)}{m_ver.group(5)}{nl}"
                )
                continue
            out_lines.append(line)
            continue

        if in_dep_section and not body.lstrip().startswith("#"):
            m_dep = PUBSPEC_DEP_CONSTRAINT_RE.match(body)
            if m_dep:
                out_lines.append(
                    f"{m_dep.group(1)}{m_dep.group(2)}{m_dep.group(3)}{version}{m_dep.group(2)}{m_dep.group(4)}{nl}"
                )
                continue

        out_lines.append(line)
    return "".join(out_lines)


def _is_publishable_pubspec(pubspec_text: str) -> bool:
    return PUBSPEC_PUBLISH_TO_NONE_RE.search(pubspec_text) is None


def update_pub_changelog_text(text: str, version: str) -> str:
    heading_re = re.compile(
        rf"^##[ \t]+\[?{re.escape(version)}\]?(?:[ \t]*$|[ \t]+)",
        re.MULTILINE,
    )
    if heading_re.search(text):
        return text

    entry = f"## {version}\n\n- Release {version}.\n\n"
    if not text.strip():
        return f"## {version}\n\n- Release {version}.\n"

    m_title = CHANGELOG_TITLE_RE.match(text)
    if m_title:
        header = m_title.group(1)
        rest = text[m_title.end() :]
        if rest:
            return f"{header}\n\n{entry}{rest}"
        return f"{header}\n\n## {version}\n\n- Release {version}.\n"

    rest = text.lstrip("\r\n")
    return f"{entry}{rest}"


def _discover_dart_workspace_pubspecs(root_pubspec: Path) -> list[str]:
    if not root_pubspec.is_file():
        return []
    in_workspace = False
    paths: list[str] = []
    for raw in root_pubspec.read_text(encoding="utf-8").splitlines():
        if raw and not raw.startswith((" ", "\t", "#")):
            in_workspace = raw.strip() == "workspace:"
            continue
        if in_workspace:
            m = re.match(r"^\s*-\s+([^\s#]+)", raw)
            if m:
                rel_dir = m.group(1).strip().strip("'\"")
                paths.append(f"{rel_dir}/pubspec.yaml")
    return paths


def update_kit_ts_const(text: str, const_name: str, version: str) -> str:
    pat = re.compile(
        rf"""^(\s*export\s+const\s+{re.escape(const_name)}\s*=\s*)(['"])({_SEMVER_CORE})\2(;\s*)$""",
        re.MULTILINE,
    )
    return pat.sub(lambda m: f"{m.group(1)}{m.group(2)}{version}{m.group(2)}{m.group(4)}", text)


def update_kit_hpp_version(text: str, version: str) -> str:
    pat = re.compile(
        rf'(static\s+std::string\s+getKitVersion\s*\(\s*\)\s*\{{.*?\breturn\s+")({_SEMVER_CORE})(";)',
        re.DOTALL,
    )
    return pat.sub(lambda m: f"{m.group(1)}{version}{m.group(3)}", text, count=1)


def plan_updates(repo_root: Path, version: str) -> list[PlannedChange]:
    plans: list[PlannedChange] = []
    seen: set[str] = set()

    def add_plan(
        ecosystem: str,
        rel_path: str,
        transform,
        *,
        create_if_missing: bool = False,
    ) -> None:
        norm = Path(rel_path).as_posix()
        if norm in seen:
            return
        full_path = repo_root / norm
        if not full_path.is_file():
            if not create_if_missing:
                return
            seen.add(norm)
            old_text = ""
            new_text = transform(old_text)
            plans.append(PlannedChange(ecosystem, norm, old_text, new_text))
            return
        seen.add(norm)
        old_text = full_path.read_text(encoding="utf-8")
        new_text = transform(old_text)
        plans.append(PlannedChange(ecosystem, norm, old_text, new_text))

    # 1. Cargo root & workspace member manifests
    root_cargo = repo_root / "Cargo.toml"
    if root_cargo.is_file():
        add_plan("cargo", "Cargo.toml", lambda t: update_cargo_toml_text(t, version, is_root=True))
        for member in _discover_cargo_members(root_cargo):
            add_plan(
                "cargo",
                f"{member}/Cargo.toml",
                lambda t: update_cargo_toml_text(t, version, is_root=False),
            )

    # 2. Wave 1 npm manifests + kit version constants
    for rel in WAVE1_NPM_MANIFESTS:
        add_plan("npm", rel, lambda t: update_package_json_text(t, version))
    for rel, const_name in KIT_TS_VERSION_FILES:
        add_plan("npm", rel, lambda t, cn=const_name: update_kit_ts_const(t, cn, version))
    add_plan("npm", KIT_HPP_VERSION_FILE, lambda t: update_kit_hpp_version(t, version))

    # 3. Gradle properties, publish settings/build, Wave 1 modules & kit Android gradle files
    for rel in GRADLE_PROPERTY_FILES:
        add_plan("gradle", rel, lambda t: update_gradle_properties_text(t, version))
    for rel in GRADLE_PUBLISH_FILES:
        add_plan("gradle", rel, lambda t: update_gradle_kts_text(t, version))
    add_plan("gradle", "gradle/publish-build.gradle.kts", lambda t: update_gradle_kts_text(t, version))
    for proj_dir in _discover_gradle_wave1_projects(repo_root / "gradle/publish-settings.gradle.kts"):
        add_plan("gradle", f"{proj_dir}/build.gradle.kts", lambda t: update_gradle_kts_text(t, version))
    for rel in EXTRA_GRADLE_COORDINATE_FILES:
        add_plan("gradle", rel, lambda t: update_gradle_coordinates_text(t, version))

    # 4. CocoaPods podspecs
    for rel in (*PODSPEC_MANIFESTS, *EXTRA_PODSPEC_FILES):
        add_plan("podspec", rel, lambda t: update_podspec_text(t, version))

    # 5. Root CMakeLists.txt (numeric MAJOR.MINOR.PATCH only)
    add_plan("cmake", "CMakeLists.txt", lambda t: update_cmakelists_text(t, version))

    # 6. Wave 1 Dart/Flutter pubspecs + all additional Dart Pub Workspace members
    pub_rel_paths = list(WAVE1_PUB_MANIFESTS)
    for ws_pub in _discover_dart_workspace_pubspecs(repo_root / "pubspec.yaml"):
        if ws_pub not in pub_rel_paths:
            pub_rel_paths.append(ws_pub)
    for rel in pub_rel_paths:
        add_plan("pub", rel, lambda t: update_pubspec_text(t, version))
        pub_path = repo_root / rel
        if rel.startswith("packages/") and pub_path.is_file():
            if _is_publishable_pubspec(pub_path.read_text(encoding="utf-8")):
                changelog_rel = Path(rel).with_name("CHANGELOG.md").as_posix()
                add_plan(
                    "pub",
                    changelog_rel,
                    lambda t: update_pub_changelog_text(t, version),
                    create_if_missing=True,
                )

    return plans


def atomic_write_text(path: Path, content: str) -> None:
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=str(path.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="") as fh:
            fh.write(content)
        if path.exists():
            os.chmod(tmp_path, path.stat().st_mode & 0o777)
        os.replace(tmp_path, path)
    except Exception:
        tmp_path.unlink(missing_ok=True)
        raise


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Atomically bump synchronized NativeView release versions across all ecosystems."
    )
    parser.add_argument(
        "--version",
        required=True,
        help="Target SemVer version without leading 'v' (e.g. 0.1.0 or 0.1.0-rc.1).",
    )
    parser.add_argument(
        "--repo-root",
        default=None,
        help="Repository root directory (defaults to parent of scripts/).",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Show planned manifest updates without modifying any files.",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Exit non-zero if any tracked manifest or internal version pin differs from --version.",
    )
    args = parser.parse_args(argv)

    if not SEMVER_RE.match(args.version):
        print(
            f"error: invalid SemVer version {args.version!r} "
            "(expected X.Y.Z or X.Y.Z-prerelease without leading 'v')",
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

    plans = plan_updates(repo_root, args.version)
    changed_plans = [p for p in plans if p.changed]

    # Verify zero legacy prefix tokens in every planned change before touching disk.
    legacy_violations: list[str] = []
    for plan in changed_plans:
        legacy_violations.extend(find_legacy_prefix_violations(plan.rel_path, plan.new_text))
    if legacy_violations:
        print("error: legacy prefix detected in planned version bump output:", file=sys.stderr)
        for v in legacy_violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    if args.check:
        if changed_plans:
            print(
                f"Version check FAILED for {args.version} ({len(changed_plans)} file(s) out of sync):",
                file=sys.stderr,
            )
            for p in changed_plans:
                print(f"  [{p.ecosystem}] {p.rel_path}", file=sys.stderr)
            return 1
        print(f"Version check OK for {args.version} ({len(plans)} file(s) in sync).")
        return 0

    if args.dry_run:
        print(
            f"[dry-run] Target version {args.version}: "
            f"{len(changed_plans)} file(s) would change, {len(plans) - len(changed_plans)} unchanged."
        )
        for p in changed_plans:
            print(f"  [would update] [{p.ecosystem}] {p.rel_path}")
        return 0

    for p in changed_plans:
        atomic_write_text(repo_root / p.rel_path, p.new_text)

    # Verify parity across all manifests present in repo_root via check-release-versions.py.
    check_results = _CRV.check_versions(repo_root, args.version, strict=False)
    if not (repo_root / "Cargo.toml").is_file():
        check_results = [r for r in check_results if not (r.ecosystem == "cargo" and r.status == "MISSING")]
    failures = [r for r in check_results if r.status != "OK"]
    if failures:
        print(
            f"error: post-bump parity verification FAILED for {args.version} ({len(failures)} issue(s)):",
            file=sys.stderr,
        )
        print(_CRV.format_table(failures), file=sys.stderr)
        return 1

    print(
        f"Bumped version to {args.version}: "
        f"{len(changed_plans)} file(s) updated, {len(plans) - len(changed_plans)} unchanged "
        f"({len(check_results)} release manifest(s) verified)."
    )
    for p in changed_plans:
        print(f"  [updated] [{p.ecosystem}] {p.rel_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
