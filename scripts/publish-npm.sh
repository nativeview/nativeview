#!/usr/bin/env bash
# Stage, verify, and idempotently publish the 16 Wave 1 @nativeview/* npm packages
# in strict dependency order via OIDC Trusted Publishing + Sigstore provenance.
#
# Usage:
#   scripts/publish-npm.sh --version <X.Y.Z> [--dry-run] [--tag <latest|next>]
#                          [--cli-artifacts-dir <dir>] [--out-dir <dir>]
#   scripts/publish-npm.sh --verify-tarball <file.tgz> --version <X.Y.Z>

set -euo pipefail

VERSION=""
DRY_RUN="false"
DIST_TAG=""
CLI_ARTIFACTS_DIR=""
OUT_DIR=""
VERIFY_TARBALL=""
STAGE_PACKAGE_SPEC=""
XCFRAMEWORK_SHA256="${NV_XCFRAMEWORK_SHA256:-}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REGISTRY_URL="https://registry.npmjs.org"
# A first publish of a new package can take minutes to appear (npm processes it before indexing;
# @nativeview/host@0.1.0-rc.1 took ~4 min), so wait up to 15 min per package.
MAX_WAIT_SECONDS="${NV_NPM_MAX_WAIT_SECONDS:-900}"

usage() {
  cat <<'EOF'
Usage: scripts/publish-npm.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>                Release version (required)
  --dry-run                        Build, stage, pack, and verify tarballs without publishing
  --tag <latest|next>              npm dist-tag (default: 'next' for prereleases, else 'latest')
  --cli-artifacts-dir <dir>        Directory containing <triple>/nv(.exe) binaries for @nativeview/cli-*
  --xcframework-sha256 <64-hex>    SHA-256 of NvRuntime.xcframework.zip (defaults to NV_XCFRAMEWORK_SHA256)
  --out-dir <dir>                  Optional directory to retain packed .tgz tarballs
  --repo-root <dir>                Override repository root (default: parent of scripts/)
  --verify-tarball <tgz>           Internal/test helper: inspect one .tgz for relative-import/dist hygiene
  --stage-package <pkg:src:dst>    Internal/test helper: stage & stamp a package copy without mutating src
  -h, --help                       Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      VERSION="${2:-}"
      shift 2
      ;;
    --dry-run)
      DRY_RUN="true"
      shift
      ;;
    --tag)
      DIST_TAG="${2:-}"
      shift 2
      ;;
    --cli-artifacts-dir)
      CLI_ARTIFACTS_DIR="${2:-}"
      shift 2
      ;;
    --out-dir)
      OUT_DIR="${2:-}"
      shift 2
      ;;
    --xcframework-sha256)
      XCFRAMEWORK_SHA256="${2:-}"
      shift 2
      ;;
    --repo-root)
      REPO_ROOT="$(cd "${2:-}" && pwd)"
      shift 2
      ;;
    --verify-tarball)
      VERIFY_TARBALL="${2:-}"
      shift 2
      ;;
    --stage-package)
      STAGE_PACKAGE_SPEC="${2:-}"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

verify_tarball_hygiene() {
  local tgz_path="$1"
  local expected_ver="$2"
  local kind="${3:-js}" # js | cli-bin | cli-launcher

  python3 - "$tgz_path" "$expected_ver" "$kind" <<'PY'
import json
import re
import sys
import tarfile

tgz_path, expected_ver, kind = sys.argv[1], sys.argv[2], sys.argv[3]

TEXT_EXTS = (".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".d.ts", ".gradle", ".podspec", ".swift")
ESCAPE_RE = re.compile(r"""(?:from\s+|import\s*\(|require\s*\(|export\s+[^'"]*from\s+|['"])\s*['"]?\.\./\.\./""")
RAW_PARENT_ESCAPE_RE = re.compile(r"\.\./\.\./")

with tarfile.open(tgz_path, "r:gz") as tf:
    members = {m.name.lstrip("./"): m for m in tf.getmembers() if m.isfile()}

    pkg_key = "package/package.json"
    if pkg_key not in members:
        sys.stderr.write(f"error: {tgz_path}: missing package/package.json\n")
        sys.exit(1)

    pkg = json.loads(tf.extractfile(members[pkg_key]).read().decode("utf-8"))
    pkg_name = pkg.get("name", "<unknown>")

    if pkg.get("private") is True:
        sys.stderr.write(f"error: {pkg_name} ({tgz_path}) has private=true\n")
        sys.exit(1)

    actual_ver = pkg.get("version")
    if expected_ver and actual_ver != expected_ver:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) version mismatch: expected {expected_ver}, got {actual_ver}\n"
        )
        sys.exit(1)

    # Check declared exports / main / types / bin targets exist inside the tarball.
    declared_paths = []
    for key in ("main", "module", "types", "typings"):
        val = pkg.get(key)
        if isinstance(val, str):
            declared_paths.append(val)

    def collect_exports(node):
        if isinstance(node, str):
            declared_paths.append(node)
        elif isinstance(node, dict):
            for v in node.values():
                collect_exports(v)

    if "exports" in pkg:
        collect_exports(pkg["exports"])

    bin_field = pkg.get("bin")
    if isinstance(bin_field, str):
        declared_paths.append(bin_field)
    elif isinstance(bin_field, dict):
        for v in bin_field.values():
            if isinstance(v, str):
                declared_paths.append(v)

    missing_targets = []
    for rel in declared_paths:
        norm = rel.lstrip("./")
        if not norm or "*" in norm:
            continue
        tar_member = f"package/{norm}"
        if tar_member not in members:
            missing_targets.append(rel)

    if missing_targets:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) missing declared entrypoints in tarball: {missing_targets}\n"
        )
        sys.exit(1)

    if kind == "js":
        has_dist = any(name.startswith("package/dist/") for name in members)
        if not has_dist:
            sys.stderr.write(
                f"error: {pkg_name} ({tgz_path}) contains no dist/ build artifacts\n"
            )
            sys.exit(1)
    elif kind == "cli-bin":
        has_bin = any(name in ("package/bin/nv", "package/bin/nv.exe") for name in members)
        if not has_bin:
            sys.stderr.write(
                f"error: {pkg_name} ({tgz_path}) missing bin/nv or bin/nv.exe\n"
            )
            sys.exit(1)

    # Scan packed source/build files for forbidden '../../' relative monorepo escapes
    # and unstamped XCFramework placeholders.
    # In .gradle files, '../../' is permitted ONLY inside an explicit `if (...nativeviewLocalDev...) { ... }` guard.
    violations = []
    placeholder_violations = []
    local_dev_if_re = re.compile(r"^\s*if\s*\([^{}]*\bnativeviewLocalDev\b[^{}]*\)\s*\{")
    for name, member in sorted(members.items()):
        if not name.endswith(TEXT_EXTS):
            continue
        raw = tf.extractfile(member).read().decode("utf-8", errors="replace")
        is_gradle = name.endswith((".gradle", ".gradle.kts"))
        in_local_dev_guard = False
        guard_depth = 0
        for lineno, line in enumerate(raw.splitlines(), 1):
            if "<NV_XCFRAMEWORK_SHA256>" in line or "<sha256-from-SHA256SUMS.txt>" in line:
                placeholder_violations.append((name, lineno, line.strip()[:120]))

            line_guarded = False
            if is_gradle:
                stripped = line.strip()
                if not in_local_dev_guard and local_dev_if_re.match(line):
                    in_local_dev_guard = True
                    guard_depth = line.count("{") - line.count("}")
                    line_guarded = True
                    if guard_depth <= 0:
                        in_local_dev_guard = False
                        guard_depth = 0
                elif in_local_dev_guard:
                    # Closing the if-block (including `} else {`) exits the local-dev guard.
                    if stripped.startswith("}"):
                        guard_depth += line.count("{") - line.count("}")
                        if guard_depth <= 0 or re.match(r"^\}\s*else\b", stripped):
                            in_local_dev_guard = False
                            guard_depth = 0
                        else:
                            line_guarded = True
                    else:
                        line_guarded = True
                        guard_depth += line.count("{") - line.count("}")
                        if guard_depth <= 0:
                            in_local_dev_guard = False
                            guard_depth = 0

            if line_guarded:
                continue

            # Allow scoped npm sibling peer lookup `"../../nitro-core"` in Package.swift
            # (resolves `node_modules/@nativeview/nitro-ui` -> `node_modules/nitro-core`).
            if name == "package/Package.swift" and "../../nitro-core" in line:
                if not re.search(r"\.\./\.\./(?!nitro-core\b)", line):
                    continue

            if ESCAPE_RE.search(line) or (
                RAW_PARENT_ESCAPE_RE.search(line)
                and any(tok in line for tok in ("import", "export", "require", "packages/", "hosts/", "new File(", "file("))
            ):
                violations.append((name, lineno, line.strip()[:120]))

    if placeholder_violations:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) contains unstamped XCFramework checksum placeholder(s):\n"
        )
        for fname, lineno, snippet in placeholder_violations[:20]:
            sys.stderr.write(f"  - {fname}:{lineno}: {snippet}\n")
        sys.exit(1)

    if violations:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) contains forbidden '../../' relative escape reference(s):\n"
        )
        for fname, lineno, snippet in violations[:20]:
            sys.stderr.write(f"  - {fname}:{lineno}: {snippet}\n")
        sys.exit(1)

print(f"  [verified] {pkg_name}@{actual_ver} ({len(members)} file(s) in tarball, 0 escape imports)")
PY
}

resolve_and_validate_xcframework_sha() {
  local raw="${XCFRAMEWORK_SHA256}"
  raw="$(printf '%s' "$raw" | tr '[:upper:]' '[:lower:]')"
  if [ -n "$raw" ]; then
    if ! [[ "$raw" =~ ^[0-9a-f]{64}$ ]]; then
      echo "error: invalid NV_XCFRAMEWORK_SHA256 '${XCFRAMEWORK_SHA256}' (expected 64 lowercase hex characters)" >&2
      return 1
    fi
    XCFRAMEWORK_SHA256="$raw"
    return 0
  fi

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [warn] NV_XCFRAMEWORK_SHA256 is unset in --dry-run mode; using 64-zero placeholder for staging." >&2
    XCFRAMEWORK_SHA256="0000000000000000000000000000000000000000000000000000000000000000"
    return 0
  fi

  echo "error: NV_XCFRAMEWORK_SHA256 (64-hex SHA-256 of NvRuntime.xcframework.zip) is required for live npm publish" >&2
  return 1
}

stage_native_kit_copy() {
  local pkg_name="$1"
  local src_dir="$2"
  local dst_dir="$3"

  python3 - "$pkg_name" "$src_dir" "$dst_dir" "$VERSION" "$XCFRAMEWORK_SHA256" "$REPO_ROOT" <<'PY'
import re
import shutil
import sys
from pathlib import Path

pkg_name, src_s, dst_s, version, sha256, repo_root_s = sys.argv[1:7]
src = Path(src_s)
dst = Path(dst_s)
repo_root = Path(repo_root_s)

if dst.exists():
    shutil.rmtree(dst)

EXCLUDED_DIRS = frozenset({
    "node_modules",
    ".git",
    ".nv-cache",
    "build",
    ".build",
    ".swiftpm",
    "nitrogen",
    "nv-host",
    "NvRuntime.xcframework",
    "jniLibs",
})
EXCLUDED_ROOT_FILES = frozenset({".gitignore"})


def ignore(cur_dir: str, names: list[str]) -> set[str]:
    skipped = {n for n in names if n in EXCLUDED_DIRS}
    if Path(cur_dir).resolve() == src.resolve():
        skipped |= {n for n in names if n in EXCLUDED_ROOT_FILES}
    return skipped


shutil.copytree(src, dst, ignore=ignore, symlinks=True)


def copy_file_checked(src_file: Path, dst_file: Path) -> None:
    if not src_file.is_file():
        sys.stderr.write(
            f"error: required Apple host staging file missing: {src_file} "
            "(run `cargo xtask codegen abi` / `cargo run --locked -p nativeview-cli -- codegen abi` first)\n"
        )
        sys.exit(1)
    dst_file.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src_file, dst_file)


def copy_tree_filtered(src_root: Path, dst_root: Path, keep_file, skip_dirs: frozenset[str] = frozenset()) -> None:
    if not src_root.is_dir():
        sys.stderr.write(f"error: required Apple host staging directory missing: {src_root}\n")
        sys.exit(1)
    for item in sorted(src_root.rglob("*")):
        rel = item.relative_to(src_root)
        if any(part in skip_dirs for part in rel.parts):
            continue
        if item.is_dir():
            continue
        if keep_file(item):
            out = dst_root / rel
            out.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(item, out)


def stage_kit_apple_host(kit_dst: Path, nitro_swiftpm: bool) -> None:
    """Mirror stage_kit_apple_host from kit_runtime.rs (excluding L1 canvas headers)."""
    ios_host = kit_dst / "ios" / "nv-host"
    if ios_host.exists():
        shutil.rmtree(ios_host)

    apple_skip_dirs = frozenset({"Tests", "tests", ".build", "build"})

    def keep_apple_file(p: Path) -> bool:
        name = p.name
        if name.startswith(("NvAppKitSurfaceView", "NvMacInputField", "NvMacLabelField")):
            return False
        if nitro_swiftpm and name in ("NvAppleComponentViewBase.h", "NvUiKitSurfaceView.h"):
            return False
        return p.suffix in (".h", ".hpp", ".m", ".mm")

    copy_tree_filtered(
        repo_root / "packages/backends/apple",
        ios_host / "apple",
        keep_apple_file,
        skip_dirs=apple_skip_dirs,
    )

    if nitro_swiftpm:
        pub_headers = ios_host / "public-headers"
        copy_file_checked(
            repo_root / "hosts/ios-shell/RCTNvComponentView.h",
            pub_headers / "RCTNvComponentView.h",
        )
        copy_file_checked(
            repo_root / "packages/backends/apple/NvUiKitSurfaceView.h",
            pub_headers / "NvUiKitSurfaceView.h",
        )
        copy_file_checked(
            repo_root / "packages/backends/apple/NvAppleComponentViewBase.h",
            pub_headers / "NvAppleComponentViewBase.h",
        )
        copy_file_checked(
            repo_root / "hosts/ios-shell/RCTNvComponentView.mm",
            ios_host / "ios-shell/RCTNvComponentView.mm",
        )
        for rel_hdr in (
            "nv/host/api.h",
            "nv/generated/nv_abi.generated.h",
            "nv/generated/nv_runtime_abi.generated.h",
        ):
            copy_file_checked(
                repo_root / "packages/core/host-cxx/include" / rel_hdr,
                pub_headers / rel_hdr,
            )
        (pub_headers / "NativeViewAppleHost.h").write_text(
            '#pragma once\n\n#import "RCTNvComponentView.h"\n',
            encoding="utf-8",
        )
        (pub_headers / "module.modulemap").write_text(
            'module NativeViewAppleHost {\n  umbrella header "NativeViewAppleHost.h"\n  export *\n}\n',
            encoding="utf-8",
        )
        copy_tree_filtered(
            repo_root / "packages/core/host-swift/Sources/NativeViewHost",
            ios_host / "host-swift",
            lambda p: p.suffix == ".swift",
        )
    else:
        for fname in ("RCTNvComponentView.h", "RCTNvComponentView.mm"):
            copy_file_checked(
                repo_root / "hosts/ios-shell" / fname,
                ios_host / "ios-shell" / fname,
            )

    # Copy core host-cxx + Wave 1 svg headers (explicitly excluding L1 canvas/cxx/include).
    include_dst = ios_host / "include"
    copy_tree_filtered(
        repo_root / "packages/core/host-cxx/include",
        include_dst,
        lambda p: p.suffix in (".h", ".hpp"),
    )
    svg_include = repo_root / "packages/modules/svg/cxx/include"
    if svg_include.is_dir():
        copy_tree_filtered(
            svg_include,
            include_dst,
            lambda p: p.suffix in (".h", ".hpp"),
        )

    # Assert materialized generated headers exist in ios/nv-host/include.
    for req in (
        "nv/generated/nv_abi.generated.h",
        "nv/generated/nv_runtime_abi.generated.h",
    ):
        if not (include_dst / req).is_file():
            sys.stderr.write(
                f"error: staged {pkg_name} missing materialized header ios/nv-host/include/{req} "
                "(run `cargo xtask codegen abi` first)\n"
            )
            sys.exit(1)


stage_kit_apple_host(dst, nitro_swiftpm=(pkg_name == "@nativeview/nitro-ui"))

xcf_url = f"https://github.com/nativeview/nativeview/releases/download/v{version}/NvRuntime.xcframework.zip"

if pkg_name == "@nativeview/nitro-ui":
    pkg_swift = dst / "Package.swift"
    if pkg_swift.is_file():
        text = pkg_swift.read_text(encoding="utf-8")
        pattern = re.compile(
            r'(?m)^(\s*)\.binaryTarget\(\s*name:\s*"NvRuntime"\s*,\s*path:\s*"[^"]+"\s*\)'
        )

        def _replace_binary_target(match: re.Match[str]) -> str:
            indent = match.group(1)
            return (
                f"{indent}.binaryTarget(\n"
                f'{indent}  name: "NvRuntime",\n'
                f'{indent}  url: "{xcf_url}",\n'
                f'{indent}  checksum: "{sha256}"\n'
                f"{indent})"
            )

        new_text, count = pattern.subn(_replace_binary_target, text)
        if count != 1:
            sys.stderr.write(
                f'error: expected exactly 1 .binaryTarget(name: "NvRuntime", path: ...) in {pkg_swift}, found {count}\n'
            )
            sys.exit(1)
        if 'path: "ios/NvRuntime.xcframework"' in new_text or re.search(
            r'\.binaryTarget\(\s*name:\s*"NvRuntime"\s*,\s*path:', new_text
        ):
            sys.stderr.write(
                f"error: local NvRuntime path binaryTarget still remains in {pkg_swift} after stamping\n"
            )
            sys.exit(1)
        pkg_swift.write_text(new_text, encoding="utf-8")

if pkg_name == "@nativeview/rn":
    podspecs = sorted(dst.glob("*.podspec"))
    for podspec in podspecs:
        text = podspec.read_text(encoding="utf-8")
        updated = text
        stamped = False

        if "<NV_XCFRAMEWORK_SHA256>" in updated:
            updated = updated.replace("<NV_XCFRAMEWORK_SHA256>", sha256)
            stamped = True

        # Stamp Ruby constant / variable assignments such as NV_XCFRAMEWORK_SHA256 = "..."
        const_re = re.compile(
            r'((?:NV_)?XCFRAMEWORK_SHA256|xcframework_sha256)(\s*=\s*["\'])([^"\']*)(["\'])'
        )
        new_updated, n_const = const_re.subn(rf"\g<1>\g<2>{sha256}\g<4>", updated)
        if n_const > 0:
            updated = new_updated
            stamped = True

        if "<NV_RELEASE_VERSION>" in updated:
            updated = updated.replace("<NV_RELEASE_VERSION>", version)

        if not stamped and ("NvRuntime.xcframework.zip" in updated or "xcframework" in updated.lower()):
            # Ensure podspecs that fetch/verify the XCFramework carry the stamped checksum constant.
            header = f'NV_XCFRAMEWORK_SHA256 = "{sha256}"\n'
            updated = header + updated
            stamped = True

        if updated != text:
            podspec.write_text(updated, encoding="utf-8")
PY
}

if [ -n "$VERIFY_TARBALL" ]; then
  verify_tarball_hygiene "$VERIFY_TARBALL" "$VERSION" "js"
  exit 0
fi

if [ -z "$VERSION" ]; then
  echo "error: --version is required" >&2
  usage >&2
  exit 2
fi

if ! [[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid SemVer version '$VERSION'" >&2
  exit 2
fi

resolve_and_validate_xcframework_sha

if [ -n "$STAGE_PACKAGE_SPEC" ]; then
  IFS=':' read -r sp_name sp_src sp_dst <<< "$STAGE_PACKAGE_SPEC"
  if [ -z "$sp_name" ] || [ -z "$sp_src" ] || [ -z "$sp_dst" ]; then
    echo "error: --stage-package expects <pkg_name>:<src_dir>:<dst_dir>" >&2
    exit 2
  fi
  stage_native_kit_copy "$sp_name" "$sp_src" "$sp_dst"
  exit 0
fi

if [ -z "$DIST_TAG" ]; then
  if [[ "$VERSION" == *-* ]]; then
    DIST_TAG="next"
  else
    DIST_TAG="latest"
  fi
fi

if [ "$DRY_RUN" != "true" ]; then
  # Verify npm CLI >= 11.5.1 for OIDC Trusted Publishing
  NPM_VER="$(npm --version)"
  python3 - "$NPM_VER" <<'PY'
import sys

ver = sys.argv[1].strip().split("-")[0]
parts = tuple(int(p) for p in ver.split(".")[:3])
if parts < (11, 5, 1):
    sys.stderr.write(
        f"error: npm >= 11.5.1 is required for OIDC Trusted Publishing (found {sys.argv[1]})\n"
    )
    sys.exit(1)
PY
fi

WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/nv-npm-publish.XXXXXX")"
cleanup() {
  rm -rf "$WORK_TMP"
}
trap cleanup EXIT

PACK_DIR="${OUT_DIR:-$WORK_TMP/tarballs}"
mkdir -p "$PACK_DIR"
PACK_DIR="$(cd "$PACK_DIR" && pwd)"
if [ -n "$CLI_ARTIFACTS_DIR" ]; then
  CLI_ARTIFACTS_DIR="$(cd "$CLI_ARTIFACTS_DIR" && pwd)"
fi
CLI_STAGE_ROOT="$WORK_TMP/cli-platforms"
mkdir -p "$CLI_STAGE_ROOT"

npm_version_exists() {
  local pkg="$1"
  local ver="$2"
  local found
  found="$(npm view "${pkg}@${ver}" version --registry "$REGISTRY_URL" 2>/dev/null || true)"
  [ "$found" = "$ver" ]
}

wait_for_npm_visibility() {
  local pkg="$1"
  local ver="$2"
  local start_ts now elapsed
  start_ts="$(date +%s)"
  while true; do
    if npm_version_exists "$pkg" "$ver"; then
      echo "  [indexed] ${pkg}@${ver} visible on npm."
      return 0
    fi
    now="$(date +%s)"
    elapsed=$(( now - start_ts ))
    if [ "$elapsed" -ge "$MAX_WAIT_SECONDS" ]; then
      echo "error: timed out after ${elapsed}s waiting for ${pkg}@${ver} on npm" >&2
      return 1
    fi
    echo "  [wait] ${pkg}@${ver} not yet visible on npm (${elapsed}s/${MAX_WAIT_SECONDS}s)..."
    sleep 5
  done
}

stage_cli_platform_package() {
  local pkg_name="$1"
  local triple="$2"
  local os_name="$3"
  local cpu_name="$4"
  local bin_name="$5"
  local stage_dir="${CLI_STAGE_ROOT}/${pkg_name#@nativeview/}"

  mkdir -p "${stage_dir}/bin"
  if [ -n "$CLI_ARTIFACTS_DIR" ] && [ -f "${CLI_ARTIFACTS_DIR}/${triple}/${bin_name}" ]; then
    cp "${CLI_ARTIFACTS_DIR}/${triple}/${bin_name}" "${stage_dir}/bin/${bin_name}"
    chmod +x "${stage_dir}/bin/${bin_name}"
  elif [ "$DRY_RUN" = "true" ]; then
    # Stage 1 dry-run runs before Stage 2 cross-compiles platform binaries.
    printf '#!/bin/sh\necho "dry-run placeholder for %s (%s)"\n' "$pkg_name" "$triple" > "${stage_dir}/bin/${bin_name}"
    chmod +x "${stage_dir}/bin/${bin_name}"
  else
    echo "error: missing CLI binary ${CLI_ARTIFACTS_DIR}/${triple}/${bin_name} for ${pkg_name}" >&2
    return 1
  fi

  python3 - "$stage_dir/package.json" "$pkg_name" "$VERSION" "$os_name" "$cpu_name" "$bin_name" <<'PY'
import json
import sys

out_path, name, version, os_name, cpu_name, bin_name = sys.argv[1:7]
manifest = {
    "name": name,
    "version": version,
    "description": f"Prebuilt NativeView CLI binary for {os_name}-{cpu_name}",
    "license": "MIT OR Apache-2.0",
    "repository": {
        "type": "git",
        "url": "https://github.com/nativeview/nativeview.git",
        "directory": "packages/tools/cli-npm",
    },
    "os": [os_name],
    "cpu": [cpu_name],
    "files": ["bin"],
    "bin": {"nv": f"./bin/{bin_name}"},
}
with open(out_path, "w", encoding="utf-8") as fh:
    json.dump(manifest, fh, indent=2)
    fh.write("\n")
PY
  echo "$stage_dir"
}

build_pack_and_publish() {
  local pkg_name="$1"
  local pkg_dir="$2"
  local kind="$3" # js | cli-bin | cli-launcher

  if [ ! -d "$pkg_dir" ] || [ ! -f "${pkg_dir}/package.json" ]; then
    echo "error: package directory missing for ${pkg_name}: ${pkg_dir}" >&2
    return 1
  fi

  echo "=== Processing ${pkg_name} (${pkg_dir}) ==="

  if [ "$kind" = "js" ]; then
    if [ -f "${pkg_dir}/tsconfig.build.json" ]; then
      if ! (cd "$pkg_dir" && npx --no-install tsc -p tsconfig.build.json 2>/dev/null); then
        (cd "$pkg_dir" && npx --yes -p typescript@5.8 tsc -p tsconfig.build.json)
      fi
    elif python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); sys.exit(0 if "build" in d.get("scripts", {}) else 1)' "${pkg_dir}/package.json"; then
      (cd "$pkg_dir" && npm run build)
    fi
  fi

  local pack_source_dir="$pkg_dir"
  if [ "$pkg_name" = "@nativeview/nitro-ui" ] || [ "$pkg_name" = "@nativeview/rn" ]; then
    local staged_kit_dir="${WORK_TMP}/staged/${pkg_name#@nativeview/}"
    stage_native_kit_copy "$pkg_name" "$pkg_dir" "$staged_kit_dir"
    pack_source_dir="$staged_kit_dir"
  fi

  # Dry-run pack preview + real tarball creation for archive inspection.
  (cd "$pack_source_dir" && npm pack --dry-run >/dev/null)
  local tgz_filename
  tgz_filename="$(cd "$pack_source_dir" && npm pack --silent --pack-destination "$PACK_DIR" | tail -n 1)"
  local tgz_path="${PACK_DIR}/${tgz_filename}"
  if [ ! -f "$tgz_path" ]; then
    echo "error: npm pack did not produce expected tarball ${tgz_path}" >&2
    return 1
  fi

  verify_tarball_hygiene "$tgz_path" "$VERSION" "$kind"

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] would publish ${pkg_name}@${VERSION} with --provenance --access public --tag ${DIST_TAG}"
    return 0
  fi

  if npm_version_exists "$pkg_name" "$VERSION"; then
    echo "  [skip] ${pkg_name}@${VERSION} already published on npm."
    return 0
  fi

  echo "  [publish] npm publish ${tgz_path} --provenance --access public --tag ${DIST_TAG}"
  npm publish "$tgz_path" --provenance --access public --tag "$DIST_TAG" --registry "$REGISTRY_URL"
}

echo "Starting Wave 1 npm pipeline (16 @nativeview/* packages, version=${VERSION}, tag=${DIST_TAG}, dry_run=${DRY_RUN})"

# Layer 0: @nativeview/host
build_pack_and_publish "@nativeview/host" "${REPO_ROOT}/packages/core/host-ts" "js"
if [ "$DRY_RUN" != "true" ]; then
  wait_for_npm_visibility "@nativeview/host" "$VERSION"
fi

# Layer 1a: 5 CLI platform packages (must exist before @nativeview/cli)
CLI_PLATFORM_SPECS=(
  "@nativeview/cli-darwin-arm64:aarch64-apple-darwin:darwin:arm64:nv"
  "@nativeview/cli-darwin-x64:x86_64-apple-darwin:darwin:x64:nv"
  "@nativeview/cli-linux-x64:x86_64-unknown-linux-gnu:linux:x64:nv"
  "@nativeview/cli-linux-arm64:aarch64-unknown-linux-gnu:linux:arm64:nv"
  "@nativeview/cli-win32-x64:x86_64-pc-windows-msvc:win32:x64:nv.exe"
)

for spec in "${CLI_PLATFORM_SPECS[@]}"; do
  IFS=':' read -r pkg_name triple os_name cpu_name bin_name <<< "$spec"
  stage_dir="$(stage_cli_platform_package "$pkg_name" "$triple" "$os_name" "$cpu_name" "$bin_name")"
  build_pack_and_publish "$pkg_name" "$stage_dir" "cli-bin"
done

# Layer 1b: @nativeview/web + 6 Wave 1 browser/WASM modules
LAYER1_JS_SPECS=(
  "@nativeview/web:${REPO_ROOT}/hosts/web-kit"
  "@nativeview/app-scene:${REPO_ROOT}/packages/modules/app-scene/js"
  "@nativeview/camera:${REPO_ROOT}/packages/modules/camera/js"
  "@nativeview/clipboard:${REPO_ROOT}/packages/modules/clipboard/js"
  "@nativeview/haptics:${REPO_ROOT}/packages/modules/haptics/js"
  "@nativeview/linking:${REPO_ROOT}/packages/modules/linking/js"
  "@nativeview/system-env:${REPO_ROOT}/packages/modules/system-env/js"
)

for spec in "${LAYER1_JS_SPECS[@]}"; do
  IFS=':' read -r pkg_name pkg_dir <<< "$spec"
  build_pack_and_publish "$pkg_name" "$pkg_dir" "js"
done

if [ "$DRY_RUN" != "true" ]; then
  for spec in "${CLI_PLATFORM_SPECS[@]}"; do
    IFS=':' read -r pkg_name _ _ _ _ <<< "$spec"
    wait_for_npm_visibility "$pkg_name" "$VERSION"
  done
fi

# Layer 2: @nativeview/cli, @nativeview/rn, @nativeview/nitro-ui
build_pack_and_publish "@nativeview/cli" "${REPO_ROOT}/packages/tools/cli-npm" "cli-launcher"
build_pack_and_publish "@nativeview/rn" "${REPO_ROOT}/hosts/rn-kit" "js"
build_pack_and_publish "@nativeview/nitro-ui" "${REPO_ROOT}/hosts/nitro-ui-kit" "js"

if [ "$DRY_RUN" != "true" ]; then
  for pkg_name in "@nativeview/cli" "@nativeview/rn" "@nativeview/nitro-ui"; do
    wait_for_npm_visibility "$pkg_name" "$VERSION"
  done
fi

echo "npm publish pipeline complete for version ${VERSION} (tag=${DIST_TAG}, dry_run=${DRY_RUN})."
