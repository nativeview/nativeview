#!/usr/bin/env bash
# End-to-end verification of all 16 Wave 1 @nativeview/* npm tarballs:
#   1. Runs `scripts/publish-npm.sh --version <ver> --dry-run` into a temporary output directory.
#   2. Asserts all 16 expected Wave 1 tarballs are produced and structurally valid.
#   3. Verifies dist/ ESM + .d.ts emission, materialized generated files, exports,
#      kit native manifests (podspec, Package.swift, build.gradle), CLI platform binaries,
#      and zero unguarded `../../` relative escapes.
#   4. Unpacks tarballs into an isolated node_modules/ tree and verifies live ESM imports
#      plus `@nativeview/cli` launcher dispatch.

set -euo pipefail

VERSION="0.1.0"
while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      VERSION="${2:-}"
      shift 2
      ;;
    -h|--help)
      echo "Usage: scripts/tests/verify_npm_tarballs.sh [--version <X.Y.Z>]"
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-verify-npm.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

TARBALL_DIR="$TMP_DIR/tarballs"
mkdir -p "$TARBALL_DIR"

echo "=== 1. Running publish-npm.sh --version ${VERSION} --dry-run ==="
bash "${REPO_ROOT}/scripts/publish-npm.sh" \
  --version "$VERSION" \
  --dry-run \
  --out-dir "$TARBALL_DIR"

echo "=== 2. Auditing all 16 Wave 1 tarballs ==="
python3 - "$TARBALL_DIR" "$VERSION" <<'PY'
import json
import re
import sys
import tarfile
from pathlib import Path

tarball_dir = Path(sys.argv[1])
version = sys.argv[2]

JS_KITS = {
    "@nativeview/host",
    "@nativeview/web",
    "@nativeview/rn",
    "@nativeview/nitro-ui",
}
WAVE1_MODULES = {
    "@nativeview/app-scene": "app_scene",
    "@nativeview/camera": "camera",
    "@nativeview/clipboard": "clipboard",
    "@nativeview/haptics": "haptics",
    "@nativeview/linking": "linking",
    "@nativeview/system-env": "system_env",
}
CLI_PLATFORMS = {
    "@nativeview/cli-darwin-arm64": "bin/nv",
    "@nativeview/cli-darwin-x64": "bin/nv",
    "@nativeview/cli-linux-x64": "bin/nv",
    "@nativeview/cli-linux-arm64": "bin/nv",
    "@nativeview/cli-win32-x64": "bin/nv.exe",
}
EXPECTED_PACKAGES = JS_KITS | set(WAVE1_MODULES) | {"@nativeview/cli"} | set(CLI_PLATFORMS)

TEXT_EXTS = (".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".d.ts", ".gradle", ".podspec", ".swift")
ESCAPE_RE = re.compile(r"""(?:from\s+|import\s*\(|require\s*\(|export\s+[^'"]*from\s+|['"])\s*['"]?\.\./\.\./""")
RAW_PARENT_ESCAPE_RE = re.compile(r"\.\./\.\./")
LOCAL_DEV_IF_RE = re.compile(r"^\s*if\s*\([^{}]*\bnativeviewLocalDev\b[^{}]*\)\s*\{")

tarballs = sorted(tarball_dir.glob("*.tgz"))
if len(tarballs) != len(EXPECTED_PACKAGES):
    sys.stderr.write(
        f"error: expected {len(EXPECTED_PACKAGES)} tarballs, found {len(tarballs)}: "
        f"{[t.name for t in tarballs]}\n"
    )
    sys.exit(1)

seen_names = set()
errors = []


def check_exports_exist(pkg_name: str, pkg: dict, members: dict) -> None:
    declared = []
    for k in ("main", "module", "types", "typings"):
        v = pkg.get(k)
        if isinstance(v, str):
            declared.append(v)

    def walk(node):
        if isinstance(node, str):
            declared.append(node)
        elif isinstance(node, dict):
            for v in node.values():
                walk(v)

    if "exports" in pkg:
        walk(pkg["exports"])

    bin_field = pkg.get("bin")
    if isinstance(bin_field, str):
        declared.append(bin_field)
    elif isinstance(bin_field, dict):
        for v in bin_field.values():
            if isinstance(v, str):
                declared.append(v)

    for rel in declared:
        norm = rel.lstrip("./")
        if not norm or "*" in norm:
            continue
        if f"package/{norm}" not in members:
            errors.append(f"{pkg_name}: missing declared entrypoint '{rel}' in tarball")


def check_no_escapes(pkg_name: str, tf: tarfile.TarFile, members: dict) -> None:
    for name, member in sorted(members.items()):
        if not name.endswith(TEXT_EXTS):
            continue
        raw = tf.extractfile(member).read().decode("utf-8", errors="replace")
        is_gradle = name.endswith((".gradle", ".gradle.kts"))
        in_guard = False
        depth = 0
        for lineno, line in enumerate(raw.splitlines(), 1):
            if "<NV_XCFRAMEWORK_SHA256>" in line or "<sha256-from-SHA256SUMS.txt>" in line:
                errors.append(f"{pkg_name}: unstamped placeholder in {name}:{lineno}")
            guarded = False
            if is_gradle:
                stripped = line.strip()
                if not in_guard and LOCAL_DEV_IF_RE.match(line):
                    in_guard = True
                    depth = line.count("{") - line.count("}")
                    guarded = True
                    if depth <= 0:
                        in_guard = False
                        depth = 0
                elif in_guard:
                    if stripped.startswith("}"):
                        depth += line.count("{") - line.count("}")
                        if depth <= 0 or re.match(r"^\}\s*else\b", stripped):
                            in_guard = False
                            depth = 0
                        else:
                            guarded = True
                    else:
                        guarded = True
                        depth += line.count("{") - line.count("}")
                        if depth <= 0:
                            in_guard = False
                            depth = 0
            if guarded:
                continue
            if name == "package/Package.swift" and "../../nitro-core" in line:
                if not re.search(r"\.\./\.\./(?!nitro-core\b)", line):
                    continue
            if ESCAPE_RE.search(line) or (
                RAW_PARENT_ESCAPE_RE.search(line)
                and any(tok in line for tok in ("import", "export", "require", "packages/", "hosts/", "new File(", "file("))
            ):
                errors.append(f"{pkg_name}: unguarded '../../' escape at {name}:{lineno}: {line.strip()[:100]}")


for tgz in tarballs:
    with tarfile.open(tgz, "r:gz") as tf:
        members = {m.name.lstrip("./"): m for m in tf.getmembers() if m.isfile()}
        if "package/package.json" not in members:
            errors.append(f"{tgz.name}: missing package/package.json")
            continue
        pkg = json.loads(tf.extractfile(members["package/package.json"]).read().decode("utf-8"))
        name = pkg.get("name", "<unknown>")
        seen_names.add(name)

        if pkg.get("private") is True:
            errors.append(f"{name}: private must not be true")
        if pkg.get("version") != version:
            errors.append(f"{name}: expected version {version}, got {pkg.get('version')}")

        check_exports_exist(name, pkg, members)
        check_no_escapes(name, tf, members)

        if name in JS_KITS or name in WAVE1_MODULES:
            if pkg.get("publishConfig", {}).get("access") != "public":
                errors.append(f"{name}: missing publishConfig.access == 'public'")
            js_files = [m for m in members if m.startswith("package/dist/") and m.endswith(".js")]
            dts_files = [m for m in members if m.startswith("package/dist/") and m.endswith(".d.ts")]
            if not js_files or not dts_files:
                errors.append(f"{name}: dist/ must contain both .js and .d.ts files (js={len(js_files)}, dts={len(dts_files)})")

        if name == "@nativeview/host":
            for req in (
                "package/dist/generated/nv_abi.generated.js",
                "package/dist/generated/nv_abi.generated.d.ts",
                "package/dist/generated/nv_draw_list.generated.js",
                "package/dist/generated/nv_draw_list.generated.d.ts",
            ):
                if req not in members:
                    errors.append(f"@nativeview/host: missing materialized generated file {req}")

        if name == "@nativeview/web":
            if pkg.get("dependencies", {}).get("@nativeview/host") != version:
                errors.append(f"@nativeview/web: must depend on @nativeview/host@{version}")

        if name == "@nativeview/rn":
            if pkg.get("dependencies", {}).get("@nativeview/host") != version:
                errors.append(f"@nativeview/rn: must depend on @nativeview/host@{version}")
            if "package/react-native.config.js" not in members:
                errors.append("@nativeview/rn: missing react-native.config.js")
            pod_key = "package/NativeViewReactNative.podspec"
            if pod_key not in members:
                errors.append("@nativeview/rn: missing NativeViewReactNative.podspec")
            else:
                pod = tf.extractfile(members[pod_key]).read().decode("utf-8")
                if ':ios => "16.0"' not in pod:
                    errors.append("@nativeview/rn: podspec iOS platform must be 16.0")
                if "prepare_command" in pod:
                    errors.append("@nativeview/rn: podspec must not use prepare_command")
                if not re.search(r'NV_XCFRAMEWORK_SHA256\s*=\s*"[0-9a-f]{64}"', pod):
                    errors.append("@nativeview/rn: podspec missing stamped 64-hex NV_XCFRAMEWORK_SHA256")
            for req in (
                "package/ios/nv-host/ios-shell/RCTNvComponentView.h",
                "package/ios/nv-host/ios-shell/RCTNvComponentView.mm",
                "package/ios/nv-host/apple/NvUiKitSurfaceView.h",
                "package/ios/nv-host/apple/NvAppleComponentViewBase.h",
                "package/ios/nv-host/apple/Sources/NativeViewAppleCore/nv_apple_text_core.m",
                "package/ios/nv-host/include/nv/host/api.h",
                "package/ios/nv-host/include/nv/generated/nv_abi.generated.h",
                "package/ios/nv-host/include/nv/generated/nv_runtime_abi.generated.h",
            ):
                if req not in members:
                    errors.append(f"@nativeview/rn: missing staged Apple host file {req}")
            if any("/canvas/" in m for m in members if m.startswith("package/ios/nv-host/include/")):
                errors.append("@nativeview/rn: L1 canvas headers must not be staged in ios/nv-host/include/")
            gradle_key = "package/android/build.gradle"
            if gradle_key not in members:
                errors.append("@nativeview/rn: missing android/build.gradle")
            else:
                gradle = tf.extractfile(members[gradle_key]).read().decode("utf-8")
                if "JsonSlurper" not in gradle:
                    errors.append("@nativeview/rn: android/build.gradle must read version via JsonSlurper")
                if ":0.1.0" in gradle:
                    errors.append("@nativeview/rn: android/build.gradle must not hardcode :0.1.0")
                for coord in ("nativeview-host-java", "nativeview-backend-android", "nativeview-android-runtime"):
                    if f"io.github.nativeview:{coord}:${{nvVersion}}" not in gradle:
                        errors.append(f"@nativeview/rn: android/build.gradle missing dynamic Maven coordinate {coord}:${{nvVersion}}")

        if name == "@nativeview/nitro-ui":
            if pkg.get("dependencies", {}).get("@nativeview/host") != version:
                errors.append(f"@nativeview/nitro-ui: must depend on @nativeview/host@{version}")
            swift_key = "package/Package.swift"
            if swift_key not in members:
                errors.append("@nativeview/nitro-ui: missing Package.swift")
            else:
                swift = tf.extractfile(members[swift_key]).read().decode("utf-8")
                if not swift.startswith("// swift-tools-version: 6.0"):
                    errors.append("@nativeview/nitro-ui: Package.swift must start with // swift-tools-version: 6.0")
                if 'path: "ios/NvRuntime.xcframework"' in swift:
                    errors.append('@nativeview/nitro-ui: Package.swift still contains local path: "ios/NvRuntime.xcframework"')
                if f'url: "https://github.com/nativeview/nativeview/releases/download/v{version}/NvRuntime.xcframework.zip"' not in swift:
                    errors.append("@nativeview/nitro-ui: Package.swift missing stamped .binaryTarget url")
                if not re.search(r'checksum:\s*"[0-9a-f]{64}"', swift):
                    errors.append("@nativeview/nitro-ui: Package.swift missing stamped 64-hex checksum")
                if '"../../nitro-core"' not in swift:
                    errors.append('@nativeview/nitro-ui: Package.swift missing scoped "../../nitro-core" probe')
            for req in (
                "package/ios/NvRuntimeAnchor.m",
                "package/ios/nv-host/ios-shell/RCTNvComponentView.mm",
                "package/ios/nv-host/public-headers/RCTNvComponentView.h",
                "package/ios/nv-host/public-headers/NvUiKitSurfaceView.h",
                "package/ios/nv-host/public-headers/NvAppleComponentViewBase.h",
                "package/ios/nv-host/public-headers/NativeViewAppleHost.h",
                "package/ios/nv-host/public-headers/module.modulemap",
                "package/ios/nv-host/public-headers/nv/generated/nv_abi.generated.h",
                "package/ios/nv-host/public-headers/nv/generated/nv_runtime_abi.generated.h",
                "package/ios/nv-host/include/nv/generated/nv_abi.generated.h",
                "package/ios/nv-host/include/nv/generated/nv_runtime_abi.generated.h",
            ):
                if req not in members:
                    errors.append(f"@nativeview/nitro-ui: missing staged Apple host file {req}")
            if not any(m.startswith("package/ios/nv-host/host-swift/") and m.endswith(".swift") for m in members):
                errors.append("@nativeview/nitro-ui: missing Swift sources under ios/nv-host/host-swift/")
            if any("/canvas/" in m for m in members if m.startswith("package/ios/nv-host/include/")):
                errors.append("@nativeview/nitro-ui: L1 canvas headers must not be staged in ios/nv-host/include/")
            gradle_key = "package/android/build.gradle"
            if gradle_key not in members:
                errors.append("@nativeview/nitro-ui: missing android/build.gradle")
            else:
                gradle = tf.extractfile(members[gradle_key]).read().decode("utf-8")
                if "JsonSlurper" not in gradle:
                    errors.append("@nativeview/nitro-ui: android/build.gradle must read version via JsonSlurper")
                if ":0.1.0" in gradle:
                    errors.append("@nativeview/nitro-ui: android/build.gradle must not hardcode :0.1.0")
                for coord in ("nativeview-host-java", "nativeview-backend-android", "nativeview-android-runtime"):
                    if f"io.github.nativeview:{coord}:${{nvVersion}}" not in gradle:
                        errors.append(f"@nativeview/nitro-ui: android/build.gradle missing dynamic Maven coordinate {coord}:${{nvVersion}}")

        if name == "@nativeview/cli":
            if pkg.get("publishConfig", {}).get("access") != "public":
                errors.append("@nativeview/cli: missing publishConfig.access == 'public'")
            opt_deps = pkg.get("optionalDependencies", {})
            for plat_pkg in CLI_PLATFORMS:
                if opt_deps.get(plat_pkg) != version:
                    errors.append(f"@nativeview/cli: optionalDependencies missing {plat_pkg}@{version}")

        if name in CLI_PLATFORMS:
            expected_bin = f"package/{CLI_PLATFORMS[name]}"
            if expected_bin not in members:
                errors.append(f"{name}: missing {expected_bin}")
            elif not (members[expected_bin].mode & 0o100):
                errors.append(f"{name}: {expected_bin} is not executable")

        if name in WAVE1_MODULES:
            stem = WAVE1_MODULES[name]
            if pkg.get("dependencies", {}).get("@nativeview/host") != version:
                errors.append(f"{name}: must depend on @nativeview/host@{version}")
            exp_keys = set(pkg.get("exports", {}).keys())
            if exp_keys != {".", "./web"}:
                errors.append(f"{name}: exports must be exactly {{'.', './web'}}, got {sorted(exp_keys)}")
            for ext in ("js", "d.ts"):
                req = f"package/dist/web/ts/{stem}_hybrid.generated.{ext}"
                if req not in members:
                    errors.append(f"{name}: missing materialized hybrid binding {req}")

missing = EXPECTED_PACKAGES - seen_names
extra = seen_names - EXPECTED_PACKAGES
if missing:
    errors.append(f"missing expected packages: {sorted(missing)}")
if extra:
    errors.append(f"unexpected extra packages: {sorted(extra)}")

if errors:
    for e in errors:
        sys.stderr.write(f"FAIL: {e}\n")
    sys.exit(1)

print(f"OK: all {len(EXPECTED_PACKAGES)} Wave 1 @nativeview/* tarballs passed structural & hygiene verification.")
PY

echo "=== 3. Verifying live ESM imports and CLI launcher dispatch from unpacked tarballs ==="
SANDBOX="$TMP_DIR/consumer"
mkdir -p "$SANDBOX/node_modules/@nativeview"

for tgz in "$TARBALL_DIR"/*.tgz; do
  pkg_dir_name="$(python3 -c 'import json,sys,tarfile; tf=tarfile.open(sys.argv[1],"r:gz"); p=json.loads(tf.extractfile("package/package.json").read()); print(p["name"].split("/",1)[1])' "$tgz")"
  dest="$SANDBOX/node_modules/@nativeview/$pkg_dir_name"
  mkdir -p "$dest"
  tar -xzf "$tgz" -C "$dest" --strip-components=1
done

cat > "$SANDBOX/check.mjs" <<'JS'
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import path from 'node:path';

const sandbox = process.argv[2];
const nm = path.join(sandbox, 'node_modules');

const host = await import('@nativeview/host');
assert.equal(typeof host.Key64, 'function');
assert.equal(typeof host.BinWriter, 'function');
assert.ok(host.NV_ABI_VERSION > 0);

const hostCodecs = await import('@nativeview/host/codecs');
assert.equal(typeof hostCodecs.BinReader, 'function');

const hostDraw = await import('@nativeview/host/draw-list');
assert.ok(Object.keys(hostDraw).length > 0);

const web = await import('@nativeview/web');
assert.equal(typeof web.BinWriter, 'function');
assert.equal(typeof web.Key64, 'function');

const rn = await import('@nativeview/rn');
assert.equal(typeof rn.NV_REACT_NATIVE_KIT_VERSION, 'string');

const nitro = await import('@nativeview/nitro-ui');
assert.equal(typeof nitro.NV_NITRO_UI_KIT_VERSION, 'string');

const modules = [
  ['@nativeview/app-scene', 'NV_MOD_APP_SCENE_SERVICE_ID'],
  ['@nativeview/camera', 'NV_MOD_CAMERA_SERVICE_ID'],
  ['@nativeview/clipboard', 'NV_MOD_CLIPBOARD_SERVICE_ID'],
  ['@nativeview/haptics', 'NV_MOD_HAPTICS_SERVICE_ID'],
  ['@nativeview/linking', 'NV_MOD_LINKING_SERVICE_ID'],
  ['@nativeview/system-env', 'NV_MOD_SYSTEM_ENV_SERVICE_ID'],
];

for (const [pkgName, symbolName] of modules) {
  const rootMod = await import(pkgName);
  const webMod = await import(`${pkgName}/web`);
  assert.ok(typeof rootMod[symbolName] === 'number', `${pkgName} missing ${symbolName}`);
  assert.equal(rootMod[symbolName], webMod[symbolName], `${pkgName}/web mismatch`);
}

// Test @nativeview/cli launcher against staged dry-run platform binary if current platform is supported.
const supported = new Set(['darwin-arm64', 'darwin-x64', 'linux-x64', 'linux-arm64', 'win32-x64']);
const platKey = `${process.platform}-${process.arch}`;
if (supported.has(platKey)) {
  const cliBin = path.join(nm, '@nativeview', 'cli', 'bin', 'nv.js');
  const out = execFileSync(process.execPath, [cliBin, '--version'], { encoding: 'utf8' });
  assert.ok(out.includes(`@nativeview/cli-${platKey}`), `unexpected cli output: ${out}`);
}

console.log('OK: all 10 JS/TS packages imported cleanly in Node ESM and @nativeview/cli dispatched cleanly.');
JS

node "$SANDBOX/check.mjs" "$SANDBOX"

if [ "$(uname -s)" = "Darwin" ] && command -v swift >/dev/null 2>&1; then
  echo "=== 4. Verifying swift package dump-package on unpacked @nativeview/nitro-ui tarball ==="
  NITRO_UNPACKED="$SANDBOX/node_modules/@nativeview/nitro-ui"
  DUMP_FILE="$TMP_DIR/nitro-dump.json"
  (cd "$NITRO_UNPACKED" && swift package dump-package) > "$DUMP_FILE"
  python3 - "$VERSION" "$DUMP_FILE" <<'PY'
import json
import sys

version = sys.argv[1]
with open(sys.argv[2], encoding="utf-8") as fh:
    data = json.load(fh)
targets = {t["name"]: t for t in data.get("targets", [])}
if "NvRuntime" not in targets:
    sys.stderr.write("error: dumped Package.swift missing NvRuntime target\n")
    sys.exit(1)
rt = targets["NvRuntime"]
expected_url = f"https://github.com/nativeview/nativeview/releases/download/v{version}/NvRuntime.xcframework.zip"
if rt.get("type") != "binary":
    sys.stderr.write(f"error: NvRuntime target type is {rt.get('type')!r}, expected 'binary'\n")
    sys.exit(1)
if rt.get("url") != expected_url:
    sys.stderr.write(f"error: NvRuntime url mismatch: got {rt.get('url')!r}, expected {expected_url!r}\n")
    sys.exit(1)
if rt.get("path"):
    sys.stderr.write(f"error: NvRuntime still has local path {rt.get('path')!r}\n")
    sys.exit(1)
if not rt.get("checksum") or len(rt["checksum"]) != 64:
    sys.stderr.write(f"error: NvRuntime missing 64-hex checksum: {rt.get('checksum')!r}\n")
    sys.exit(1)
for req_target in ("NativeViewHost", "NativeViewAppleHost"):
    if req_target not in targets:
        sys.stderr.write(f"error: dumped Package.swift missing target {req_target}\n")
        sys.exit(1)
print("OK: swift package dump-package verified stamped @nativeview/nitro-ui Package.swift.")
PY
fi
