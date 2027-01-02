#!/usr/bin/env bash
# Build nativeview-web-shell browser bundles into hosts/web-shell/pkg/<bundle>/ from apps.json.
#
# Each bundle is packed via `nativeview-web-pack` (`nv-repo --features web-pack` -> `wasm pack`)
# into pkg/<bundle>/dist/ (flattened & minified single-file JS glue with zero snippets/,
# xxh64-hashed wasm/js, pure-Rust precompressed .br/.gz) plus pkg/<bundle>/assets.manifest.json
# and pkg/<bundle>/manifest.json naming the entry files. Everything under dist/ is immutable;
# only index.html, apps.json, and manifests change between builds (see README.md "Caching").
#
# Usage: build.sh [--release | --dev] [<bundle> ...]
# Bundles, Cargo features, asset directories, and brotli budgets are declared in apps.json
# (override manifest path via NV_WEB_APPS_MANIFEST).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=../../scripts/lib/repo-tool.sh
. "${SCRIPT_DIR}/../../scripts/lib/repo-tool.sh"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
PKG_ROOT="${SCRIPT_DIR}/pkg"
APPS_MANIFEST="${NV_WEB_APPS_MANIFEST:-${SCRIPT_DIR}/apps.json}"

require() {
  command -v "$1" >/dev/null 2>&1 || { echo "Error: '$1' not found. $2" >&2; exit 1; }
}
require node "Install Node.js to read ${APPS_MANIFEST}"

manifest_query() {
  node -e '
    const fs = require("node:fs");
    const path = require("node:path");
    const safeRe = /^[a-z0-9][a-z0-9_-]*$/;
    const repoRoot = fs.realpathSync(process.argv[2]);
    const m = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
    const bundles = new Map();
    const put = (key, val) => {
      if (typeof key !== "string" || !safeRe.test(key)) {
        console.error(`Invalid bundle key in apps.json: ${String(key)}`);
        process.exit(2);
      }
      bundles.set(key, val || {});
    };
    for (const a of m.apps || []) put(a.bundle || a.slug, a);
    for (const [k, v] of Object.entries(m.extraBundles || {})) put(k, v);
    const cmd = process.argv[3], name = process.argv[4] || "";
    if (cmd === "list") {
      console.log([...bundles.keys()].join(" "));
    } else if (cmd === "defaults") {
      const defs = m.defaultBundles || [...bundles.keys()];
      for (const k of defs) {
        if (!bundles.has(k)) { console.error(`Unknown defaultBundle: ${k}`); process.exit(2); }
        console.log(k);
      }
    } else if (cmd === "has") {
      process.exit(safeRe.test(name) && bundles.has(name) ? 0 : 1);
    } else if (cmd === "features") {
      const b = bundles.get(name);
      const useProbes = b.probeEnv && process.env[b.probeEnv] === "1";
      const raw = useProbes && b.probeFeatures ? b.probeFeatures : (b.features || "");
      for (const tok of String(raw).trim().split(/\s+/).filter(Boolean)) console.log(tok);
    } else if (cmd === "budget") {
      const b = bundles.get(name);
      const envVal = b.brotliBudgetEnv ? process.env[b.brotliBudgetEnv] : undefined;
      const val = envVal !== undefined && envVal !== "" ? envVal : String(b.brotliBudget ?? 524288);
      if (!/^[0-9]+$/.test(val)) { console.error(`Invalid brotliBudget for ${name}: ${val}`); process.exit(2); }
      console.log(val);
    } else if (cmd === "assets") {
      const b = bundles.get(name);
      for (const dir of (b.assetDirs || [])) {
        if (typeof dir !== "string" || path.isAbsolute(dir)) {
          console.error(`Invalid assetDir for ${name}: ${String(dir)}`);
          process.exit(2);
        }
        const resolved = path.resolve(repoRoot, dir);
        const rel = path.relative(repoRoot, resolved);
        if (!rel || rel.startsWith("..") || path.isAbsolute(rel)) {
          console.error(`assetDir escapes repo root for ${name}: ${dir}`);
          process.exit(2);
        }
        console.log(resolved);
      }
    }
  ' "${APPS_MANIFEST}" "${REPO_ROOT}" "$@"
}

usage() {
  echo "Usage: $0 [--release | --dev] [$(manifest_query list | tr ' ' '|') ...]" >&2
  exit 1
}

PROFILE="wasm-release"
BUNDLES=()
for arg in "$@"; do
  case "$arg" in
    --dev|--debug) PROFILE="debug" ;;
    --release) PROFILE="wasm-release" ;;
    -h|--help) usage ;;
    *)
      if manifest_query has "$arg"; then
        BUNDLES+=("$arg")
      else
        usage
      fi
      ;;
  esac
done
if (( ! ${#BUNDLES[@]} )); then
  while IFS= read -r b; do
    [[ -n "$b" ]] && BUNDLES+=("$b")
  done < <(manifest_query defaults)
fi

bundle_features() { manifest_query features "$1"; }
bundle_budget() { manifest_query budget "$1"; }
bundle_asset_dirs() { manifest_query assets "$1"; }

TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
if [[ "${TARGET_DIR}" != /* ]]; then
  TARGET_DIR="${REPO_ROOT}/${TARGET_DIR}"
fi
TARGET="wasm32-unknown-unknown"
WASM_OPT_BIN="${WASM_OPT:-wasm-opt}"

# Every bundle is the same crate with other features, so Cargo puts all of them at the same path. Each
# one gets a target directory of its own for the finished file, which Cargo fills while it holds its
# lock; what is compiled on the way stays shared in `TARGET_DIR`. So no other build of this crate can
# replace the file before it is packed.
bundle_target_dir() { echo "${TARGET_DIR}/nv-web-shell/$1"; }

build_bundle_wasm() {
  local bundle="$1" profile="$2" tok
  shift 2
  local -a features=()
  while IFS= read -r tok; do [[ -n "${tok}" ]] && features+=("${tok}"); done < <(bundle_features "${bundle}")
  (cd "${REPO_ROOT}" && CARGO_BUILD_BUILD_DIR="${TARGET_DIR}" CARGO_TARGET_DIR="${TARGET_DIR}" \
    cargo rustc --locked --target-dir "$(bundle_target_dir "${bundle}")" -p nativeview-web-shell ${features[@]+"${features[@]}"} --lib --crate-type cdylib \
    --target "${TARGET}" --profile "${profile}" "$@")
}

# This run's own work directories, so that two runs for one bundle do not take each other's files.
WORK_DIR=""
new_work_dir() {
  mkdir -p "${PKG_ROOT}"
  WORK_DIR="$(mktemp -d "${PKG_ROOT}/.build.XXXXXX")"
  trap 'rm -rf "${WORK_DIR}"' EXIT
}

# Puts `$1` in the place of the directory `$2`. A rename onto a directory with files fails, so when
# another run was faster, this one takes its turn after it.
publish_dir() {
  node -e '
    const fs = require("node:fs");
    const [from, to] = process.argv.slice(1);
    for (let left = 100; ; left--) {
      fs.rmSync(to, { recursive: true, force: true });
      try { fs.renameSync(from, to); break; } catch (e) {
        if (!["ENOTEMPTY", "EEXIST", "EPERM"].includes(e.code) || left === 0) throw e;
      }
    }
  ' "$1" "$2"
}

copy_regular_tree() {
  local src_dir="$1" dst_dir="$2" rel parent
  while IFS= read -r -d '' rel; do
    rel="${rel#./}"
    parent="${dst_dir}/$(dirname "${rel}")"
    mkdir -p "${parent}"
    cp -p "${src_dir}/${rel}" "${dst_dir}/${rel}"
  done < <(cd "${src_dir}" && find . -type f -print0)
}

stage_bundle_assets() {
  local bundle="$1" out_dir="$2" src_dir any_assets=0
  local bundle_assets="${out_dir}/assets"
  local shell_assets="${SCRIPT_DIR}/assets"
  rm -rf "${bundle_assets}"
  while IFS= read -r src_dir; do
    [[ -n "${src_dir}" && -d "${src_dir}" ]] || continue
    any_assets=1
    copy_regular_tree "${src_dir}" "${bundle_assets}"
    copy_regular_tree "${src_dir}" "${shell_assets}"
  done < <(bundle_asset_dirs "${bundle}")
  if (( any_assets )); then
    echo "==> [${bundle}] staged app assets -> ${bundle_assets} and ${shell_assets}"
  fi
}

pack_and_publish_bundle() {
  local bundle="$1" stage_dir="$2" out_dir="$3" mode="$4" budget="${5:-}"
  local tmp_out="${WORK_DIR}/${bundle}.packed"
  mkdir "${tmp_out}"

  local -a pack_args=(
    pack
    --entry-js "${stage_dir}/nativeview_web_shell.js"
    --wasm "${stage_dir}/nativeview_web_shell_bg.wasm"
    --out-dir "${tmp_out}"
    --assets-subdir dist
    --shell-manifest "${tmp_out}/manifest.json"
  )
  if [[ "${mode}" == "dev" ]]; then
    pack_args+=(--dev)
  else
    pack_args+=(
      --strict-tools
      --cache-dir "${TARGET_DIR}/nv-web-cache"
    )
    if [[ -n "${budget}" ]]; then
      pack_args+=(--brotli-budget "${budget}")
      if [[ "${WASM_BUDGET_STRICT:-0}" == "1" ]]; then
        pack_args+=(--strict-budget)
      fi
    fi
  fi

  repo_web_tool "${pack_args[@]}"
  rm -rf "${stage_dir}"
  publish_dir "${tmp_out}" "${out_dir}"
  stage_bundle_assets "${bundle}" "${out_dir}"
}

# Materialize gitignored `*.generated.js` policy modules before `wasm32` compilation.
if [[ "${NV_SKIP_CODEGEN:-0}" != "1" ]]; then
  if [[ -f "${REPO_ROOT}/packages/tools/abi-codegen/Cargo.toml" ]]; then
    (cd "${REPO_ROOT}" && CARGO_TARGET_DIR="${TARGET_DIR}" cargo run --locked -q -p nativeview-abi-codegen -- --quiet)
  elif [[ -f "${REPO_ROOT}/packages/tools/xtask/Cargo.toml" ]]; then
    (cd "${REPO_ROOT}" && CARGO_TARGET_DIR="${TARGET_DIR}" cargo run --locked -q -p nativeview-xtask -- codegen abi)
  fi
fi

new_work_dir

if [[ "${PROFILE}" == "debug" ]]; then
  rustup target list --installed | grep -qx "${TARGET}" || rustup target add "${TARGET}"
  for bundle in "${BUNDLES[@]}"; do
    out_dir="${PKG_ROOT}/${bundle}"
    echo "==> Building nativeview-web-shell [${bundle}] (debug, stable, ${TARGET})"
    build_bundle_wasm "${bundle}" dev
    stage_dir="${WORK_DIR}/${bundle}.bindgen"
    repo_web_tool bindgen "$(bundle_target_dir "${bundle}")/${TARGET}/debug/nativeview_web_shell.wasm" --out-dir "${stage_dir}"
    pack_and_publish_bundle "${bundle}" "${stage_dir}" "${out_dir}" dev
    echo "==> Built ${out_dir} (debug, manifest.json)"
  done
  exit 0
fi

require "${WASM_OPT_BIN}" "Install binaryen (brew install binaryen)."

build_release_bundle() {
  local bundle="$1" out_dir="${PKG_ROOT}/$1"
  local BUDGET stage_dir
  echo "==> Building nativeview-web-shell [${bundle}] (wasm-release, -Zbuild-std, ${TARGET})"
  build_bundle_wasm "${bundle}" wasm-release -Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size \
    -- -C link-arg=--emit-relocs

  stage_dir="${WORK_DIR}/${bundle}.bindgen"
  repo_web_tool bindgen "$(bundle_target_dir "${bundle}")/${TARGET}/wasm-release/nativeview_web_shell.wasm" --out-dir "${stage_dir}" --remove-producers-section

  BUDGET=$(bundle_budget "${bundle}")
  [[ "${BUDGET}" =~ ^[0-9]+$ ]] || { echo "Error: invalid budget '${BUDGET}' for ${bundle}" >&2; exit 1; }

  pack_and_publish_bundle "${bundle}" "${stage_dir}" "${out_dir}" release "${BUDGET}"
  echo "==> [${bundle}] published ${out_dir} (assets.manifest.json + manifest.json)"
}

for bundle in "${BUNDLES[@]}"; do
  build_release_bundle "${bundle}"
done
echo "==> Serve locally: cargo nv serve hosts/web-shell --release --port 8080"
