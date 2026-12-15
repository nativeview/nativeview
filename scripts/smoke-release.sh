#!/usr/bin/env bash
# Stage 5 clean-room consumer smoke verification across all 7 NativeView channels.
# Always executes inside an isolated temporary directory without touching the repo checkout.
#
# Usage:
#   scripts/smoke-release.sh --version <X.Y.Z> [--channel <all|crates|npm|swift|maven|pub|cmake|homebrew>] [--dry-run]

set -euo pipefail

VERSION=""
CHANNEL="all"
DRY_RUN="false"
GITHUB_REPO="nativeview/nativeview"
SWIFT_MIRROR_URL="https://github.com/nativeview/nativeview-swift.git"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

# shellcheck source=scripts/cmake-configure.sh
source "${SCRIPT_DIR}/cmake-configure.sh"
# shellcheck source=scripts/lib/repo-tool.sh
source "${SCRIPT_DIR}/lib/repo-tool.sh"

usage() {
  cat <<'EOF'
Usage: scripts/smoke-release.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>     Published release version to verify (required)
  --channel <name>      Channel to verify: all, crates, npm, swift, maven, pub, cmake, homebrew (default: all)
  --dry-run             Print clean-room verification plan without network/install calls
  -h, --help            Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      VERSION="${2:-}"
      shift 2
      ;;
    --channel)
      CHANNEL="${2:-}"
      shift 2
      ;;
    --dry-run)
      DRY_RUN="true"
      shift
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

if [ -z "$VERSION" ]; then
  echo "error: --version is required" >&2
  usage >&2
  exit 2
fi

if ! [[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid SemVer version '$VERSION'" >&2
  exit 2
fi

case "$CHANNEL" in
  all|crates|npm|swift|maven|pub|cmake|homebrew) ;;
  *)
    echo "error: unknown channel '$CHANNEL' (expected all|crates|npm|swift|maven|pub|cmake|homebrew)" >&2
    exit 2
    ;;
esac

IS_PRERELEASE="false"
if [[ "$VERSION" == *-* ]]; then
  IS_PRERELEASE="true"
fi

HOST_OS="$(uname -s)"
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-smoke-release.XXXXXX")"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

smoke_crates() {
  echo "=== [channel: crates] Verifying nativeview=${VERSION} from crates.io ==="
  local dir="${WORK_DIR}/crates-consumer"
  local readme_line=""
  if [ -f "${REPO_ROOT}/README.md" ]; then
    readme_line="$(grep -E '^[[:space:]]*nativeview[[:space:]]*=[[:space:]]*\{[[:space:]]*version[[:space:]]*=' "${REPO_ROOT}/README.md" | head -n 1 | sed 's/[[:space:]]*#.*$//')"
  fi

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] verify exact internal cohort pinning via cargo metadata | repo_tool crates layers --version ${VERSION}"
    if [ -n "$readme_line" ]; then
      echo "  [dry-run] verify literal README.md install snippet matches =${VERSION}: ${readme_line}"
    fi
    echo "  [dry-run] create clean-room Cargo binary in ${dir} (no Cargo.lock), depend on nativeview = \"=${VERSION}\" (default + headless) and literal README.md snippet, run cargo check"
    return 0
  fi

  if [ -f "${REPO_ROOT}/Cargo.toml" ]; then
    echo "  [check] verifying workspace exact cohort pins for ${VERSION}..."
    cargo metadata --no-deps --format-version 1 --manifest-path "${REPO_ROOT}/Cargo.toml" \
      | repo_tool crates layers --version "${VERSION}" >/dev/null
  fi

  if [ -n "$readme_line" ]; then
    case "$readme_line" in
      *"version = \"=${VERSION}\""*)
        echo "  [ok] literal README.md install snippet pins =${VERSION}: ${readme_line}"
        ;;
      *)
        echo "error: README.md install snippet does not pin exact release version =${VERSION}: ${readme_line}" >&2
        return 1
        ;;
    esac
  fi

  mkdir -p "${dir}/src"
  cat > "${dir}/Cargo.toml" <<EOF
[package]
name = "nv-smoke-consumer"
version = "0.0.1"
edition = "2024"

[dependencies]
nativeview = { version = "=${VERSION}", features = ["headless"] }
EOF
  cat > "${dir}/src/main.rs" <<'EOF'
use nativeview::prelude::*;

#[component]
fn SmokeApp() -> impl View {
    let count = Signal::new(0i32);
    view! {
        Node {
            Text("Count: {count}")
        }
    }
}

fn main() {
    let _ = core::any::type_name::<nativeview::abi::NvSceneView>();
    let _ = SmokeApp::new();
}
EOF
  (cd "$dir" && rm -f Cargo.lock && cargo check)

  if [ -n "$readme_line" ]; then
    local readme_dir="${WORK_DIR}/crates-readme-consumer"
    mkdir -p "${readme_dir}/src"
    cat > "${readme_dir}/Cargo.toml" <<EOF
[package]
name = "nv-smoke-readme"
version = "0.0.1"
edition = "2024"

[dependencies]
${readme_line}
EOF
    cat > "${readme_dir}/src/main.rs" <<'EOF'
fn main() {
    let _ = core::any::type_name::<nativeview::abi::NvSceneView>();
}
EOF
    (cd "$readme_dir" && rm -f Cargo.lock && cargo check)
  fi

  echo "  [pass] crates.io clean-room fresh-resolution build succeeded."
}

smoke_npm() {
  echo "=== [channel: npm] Verifying @nativeview/{host,web,cli}@${VERSION} ==="
  local dir="${WORK_DIR}/npm-consumer"
  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] npm install @nativeview/host@${VERSION} @nativeview/web@${VERSION} @nativeview/cli@${VERSION} in ${dir}, verify ESM imports + ./node_modules/.bin/nv --version"
    return 0
  fi

  mkdir -p "$dir"
  cat > "${dir}/package.json" <<'EOF'
{
  "name": "nv-smoke-npm",
  "private": true,
  "type": "module"
}
EOF
  (
    cd "$dir"
    npm install --no-audit --no-fund \
      "@nativeview/host@${VERSION}" \
      "@nativeview/web@${VERSION}" \
      "@nativeview/cli@${VERSION}"
    node -e "import('@nativeview/host').then(() => import('@nativeview/web')).then(() => console.log('ESM imports OK'))"
    nv_out="$(./node_modules/.bin/nv --version)"
    echo "CLI version: ${nv_out}"
    case "$nv_out" in
      *"${VERSION}"*) ;;
      *) echo "error: expected nv --version to include ${VERSION}, got: ${nv_out}" >&2; exit 1 ;;
    esac
  )
  echo "  [pass] npm clean-room install & import succeeded."
}

smoke_swift() {
  echo "=== [channel: swift] Verifying SwiftPM ${SWIFT_MIRROR_URL} @ ${VERSION} ==="
  local dir="${WORK_DIR}/swift-consumer"
  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] swift package resolve & swift build against ${SWIFT_MIRROR_URL} exact: \"${VERSION}\" in ${dir}"
    return 0
  fi

  if [ "$HOST_OS" != "Darwin" ]; then
    if [ "$CHANNEL" = "all" ]; then
      echo "  [skip] SwiftPM Apple SDK verification requires macOS (host=${HOST_OS})."
      return 0
    fi
    echo "error: swift channel verification requires macOS" >&2
    return 1
  fi

  mkdir -p "${dir}/Sources/SmokeApp"
  cat > "${dir}/Package.swift" <<EOF
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NvSmokeSwift",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(url: "${SWIFT_MIRROR_URL}", exact: "${VERSION}")
    ],
    targets: [
        .executableTarget(
            name: "SmokeApp",
            dependencies: [
                .product(name: "NativeViewHost", package: "nativeview-swift")
            ]
        )
    ]
)
EOF
  cat > "${dir}/Sources/SmokeApp/main.swift" <<'EOF'
import NativeViewHost
print("NativeViewHost resolved cleanly")
EOF
  (cd "$dir" && swift package resolve && swift build)
  echo "  [pass] SwiftPM clean-room resolve & build succeeded."
}

smoke_maven() {
  echo "=== [channel: maven] Verifying io.github.nativeview:*:${VERSION} on repo1.maven.org ==="
  local base="https://repo1.maven.org/maven2/io/github/nativeview"
  local host_pom="${base}/nativeview-host-java/${VERSION}/nativeview-host-java-${VERSION}.pom"
  local host_jar="${base}/nativeview-host-java/${VERSION}/nativeview-host-java-${VERSION}.jar"
  local std_pom="${base}/nativeview-standard-android/${VERSION}/nativeview-standard-android-${VERSION}.pom"
  local rt_pom="${base}/nativeview-android-runtime/${VERSION}/nativeview-android-runtime-${VERSION}.pom"

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] verify HTTP 200 & POM metadata for ${host_pom}, ${host_jar}, ${rt_pom}, ${std_pom}"
    return 0
  fi

  local dir="${WORK_DIR}/maven-consumer"
  mkdir -p "$dir"
  for url in "$host_pom" "$host_jar" "$rt_pom" "$std_pom"; do
    local code
    code="$(curl -fsSL -o /dev/null -w '%{http_code}' "$url")"
    if [ "$code" != "200" ]; then
      echo "error: Maven Central returned HTTP ${code} for ${url}" >&2
      return 1
    fi
    echo "  [ok] HTTP 200 ${url}"
  done

  curl -fsSL "$host_pom" -o "${dir}/host.pom"
  grep -q "<version>${VERSION}</version>" "${dir}/host.pom"

  if command -v gradle >/dev/null 2>&1; then
    cat > "${dir}/settings.gradle.kts" <<'EOF'
rootProject.name = "nv-smoke-maven"
EOF
    cat > "${dir}/build.gradle.kts" <<EOF
plugins { java }
repositories { mavenCentral() }
dependencies {
    implementation("io.github.nativeview:nativeview-host-java:${VERSION}")
}
tasks.register("resolveDeps") {
    doLast {
        configurations.compileClasspath.get().resolve().forEach { println(it.name) }
    }
}
EOF
    (cd "$dir" && gradle resolveDeps --no-daemon)
  fi
  echo "  [pass] Maven Central coordinates verified."
}

smoke_pub() {
  echo "=== [channel: pub] Verifying nativeview_host ${VERSION} on pub.dev ==="
  local dir="${WORK_DIR}/pub-consumer"
  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] create clean-room Dart package in ${dir} depending on nativeview_host: ${VERSION}, run dart pub get && dart analyze"
    return 0
  fi

  mkdir -p "${dir}/bin"
  cat > "${dir}/pubspec.yaml" <<EOF
name: nv_smoke_pub
version: 0.0.1
environment:
  sdk: ^3.6.0
dependencies:
  nativeview_host: "${VERSION}"
EOF
  cat > "${dir}/bin/main.dart" <<'EOF'
import 'package:nativeview_host/nativeview_host.dart';

void main() {
  print(SceneReader);
}
EOF
  (cd "$dir" && dart pub get && dart analyze)
  echo "  [pass] pub.dev clean-room resolve & analyze succeeded."
}

smoke_cmake() {
  echo "=== [channel: cmake] Verifying zero-Rust CMake FetchContent for nativeview-sdk-v${VERSION}.tar.gz ==="
  local release_base="https://github.com/${GITHUB_REPO}/releases/download/v${VERSION}"
  local sdk_url="${release_base}/nativeview-sdk-v${VERSION}.tar.gz"
  local sums_url="${release_base}/SHA256SUMS.txt"
  local dir="${WORK_DIR}/cmake-consumer"

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] fetch ${sums_url}, verify ${sdk_url}, configure & build FetchContent consumer without Rust in PATH"
    return 0
  fi

  mkdir -p "${dir}/src"
  curl -fsSL "$sums_url" -o "${dir}/SHA256SUMS.txt"
  local sdk_sha
  sdk_sha="$(awk -v f="nativeview-sdk-v${VERSION}.tar.gz" '
    /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
    {
      file = $2
      sub(/^\*/, "", file)
      sub(/^.*\//, "", file)
      if (file == f) {
        print $1
        exit
      }
    }
  ' "${dir}/SHA256SUMS.txt")"
  if [ -z "$sdk_sha" ]; then
    echo "error: nativeview-sdk-v${VERSION}.tar.gz not found in SHA256SUMS.txt" >&2
    return 1
  fi

  cat > "${dir}/CMakeLists.txt" <<EOF
cmake_minimum_required(VERSION 3.24)
project(nv_smoke_cmake LANGUAGES C CXX)
set(CMAKE_CXX_STANDARD 20)
include(FetchContent)
FetchContent_Declare(
  nativeview
  URL ${sdk_url}
  URL_HASH SHA256=${sdk_sha}
)
FetchContent_MakeAvailable(nativeview)
add_executable(nv_smoke_bin src/main.cpp)
target_link_libraries(nv_smoke_bin PRIVATE nativeview::host_cxx)
EOF

  cat > "${dir}/src/main.cpp" <<'EOF'
#include <nv/generated/nv_abi.generated.h>
int main() { return 0; }
EOF

  # Strip cargo/rustc directories from PATH to prove zero-Rust C/C++ consumption.
  local clean_path="/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin"
  PATH="$clean_path" cmake_configure "$dir" "${dir}/build" -DNV_RUNTIME_SKIP_CARGO=ON
  PATH="$clean_path" cmake --build "${dir}/build"
  echo "  [pass] CMake FetchContent zero-Rust build succeeded."
}

smoke_homebrew() {
  echo "=== [channel: homebrew] Verifying nativeview/tap/nativeview ==="
  if [ "$IS_PRERELEASE" = "true" ]; then
    echo "  [skip] Homebrew tap is not updated for prerelease version ${VERSION}."
    return 0
  fi
  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] brew tap nativeview/tap && brew install nativeview/tap/nativeview && nv --version"
    return 0
  fi

  if ! command -v brew >/dev/null 2>&1; then
    if [ "$CHANNEL" = "all" ]; then
      echo "  [skip] Homebrew not installed on this runner (${HOST_OS})."
      return 0
    fi
    echo "error: brew is not installed" >&2
    return 1
  fi

  brew tap nativeview/tap
  brew install nativeview/tap/nativeview
  local installed_ver
  installed_ver="$(nv --version)"
  echo "  [ok] installed: ${installed_ver}"
  if [[ "$installed_ver" != *"$VERSION"* ]]; then
    echo "error: expected nv --version to include ${VERSION}, got: ${installed_ver}" >&2
    return 1
  fi
  echo "  [pass] Homebrew install & version check succeeded."
}

echo "Running clean-room release smoke suite (version=${VERSION}, channel=${CHANNEL}, dry_run=${DRY_RUN}, work_dir=${WORK_DIR})"

if [ "$CHANNEL" = "all" ]; then
  smoke_crates
  smoke_npm
  smoke_swift
  smoke_maven
  smoke_pub
  smoke_cmake
  smoke_homebrew
else
  "smoke_${CHANNEL}"
fi

echo "Clean-room release smoke suite PASSED (version=${VERSION}, channel=${CHANNEL})."
