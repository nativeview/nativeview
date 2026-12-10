#!/usr/bin/env bash
# Build nativeview-web-shell browser bundles into hosts/web-shell/pkg/<bundle>/ from apps.json.
#
# Each bundle is published as pkg/<bundle>/<content-hash>/ (JS glue, wasm, wasm-bindgen snippets,
# precompressed .br/.gz) plus pkg/<bundle>/manifest.json naming the entry files in it. Everything
# under the hash directory is immutable; only index.html, apps.json, and manifests change between
# builds (see README.md "Caching").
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
WASM_BINDGEN_BIN="${WASM_BINDGEN:-wasm-bindgen}"
WASM_OPT_BIN="${WASM_OPT:-wasm-opt}"

require "${WASM_BINDGEN_BIN}" "Install with: cargo install wasm-bindgen-cli"

LOCKED_VER=$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/"/, "", $3); print $3; exit}' "${REPO_ROOT}/Cargo.lock" || true)
CLI_VER=$("${WASM_BINDGEN_BIN}" --version | awk '{print $2}')
if [[ -n "${LOCKED_VER}" && "${CLI_VER}" != "${LOCKED_VER}" ]]; then
  echo "Error: wasm-bindgen CLI version (${CLI_VER}) != Cargo.lock wasm-bindgen (${LOCKED_VER})." >&2
  echo "Fix with: cargo install -f wasm-bindgen-cli --version ${LOCKED_VER}" >&2
  exit 1
fi

new_stage_dir() {
  mkdir -p "${PKG_ROOT}"
  rm -rf "${PKG_ROOT}/.$1.staging"
  mkdir "${PKG_ROOT}/.$1.staging"
  echo "${PKG_ROOT}/.$1.staging"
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

publish_bundle() {
  local bundle="$1" stage_dir="$2" out_dir="$3"
  PUBLISHED_HASH=$(cd "${stage_dir}" \
    && find . -type f ! -name '*.br' ! -name '*.gz' -print0 | LC_ALL=C sort -z \
    | xargs -0 shasum -a 256 | shasum -a 256 | cut -c1-16)
  rm -rf "${out_dir}"
  mkdir -p "${out_dir}"
  mv "${stage_dir}" "${out_dir}/${PUBLISHED_HASH}"
  printf '{"js":"%s/nativeview_web_shell.js","wasm":"%s/nativeview_web_shell_bg.wasm"}\n' \
    "${PUBLISHED_HASH}" "${PUBLISHED_HASH}" > "${out_dir}/manifest.json"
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

if [[ "${PROFILE}" == "debug" ]]; then
  rustup target list --installed | grep -qx "${TARGET}" || rustup target add "${TARGET}"
  for bundle in "${BUNDLES[@]}"; do
    out_dir="${PKG_ROOT}/${bundle}"
    echo "==> Building nativeview-web-shell [${bundle}] (debug, stable, ${TARGET})"
    FEATURES=()
    while IFS= read -r tok; do [[ -n "${tok}" ]] && FEATURES+=("${tok}"); done < <(bundle_features "${bundle}")
    (cd "${REPO_ROOT}" && CARGO_TARGET_DIR="${TARGET_DIR}" cargo rustc --locked \
      -p nativeview-web-shell ${FEATURES[@]+"${FEATURES[@]}"} --lib --crate-type cdylib --target "${TARGET}")
    stage_dir="$(new_stage_dir "${bundle}")"
    "${WASM_BINDGEN_BIN}" --target web --out-dir "${stage_dir}" --no-typescript \
      "${TARGET_DIR}/${TARGET}/debug/nativeview_web_shell.wasm"
    publish_bundle "${bundle}" "${stage_dir}" "${out_dir}"
    echo "==> Built ${out_dir}/${PUBLISHED_HASH} (debug)"
  done
  exit 0
fi

require "${WASM_OPT_BIN}" "Install binaryen (brew install binaryen)."
require wasm-tools "Install with: cargo install wasm-tools"
require brotli "Install with: brew install brotli"

WASM_TOOLCHAIN="${NV_WASM_TOOLCHAIN:-nightly-2026-10-20}"
if ! rustup run "${WASM_TOOLCHAIN}" rustc --version >/dev/null 2>&1; then
  rustup toolchain install "${WASM_TOOLCHAIN}" --profile minimal --component rust-src
fi
rustup component list --toolchain "${WASM_TOOLCHAIN}" --installed | grep -q '^rust-src' \
  || rustup component add rust-src --toolchain "${WASM_TOOLCHAIN}"

bytes() { wc -c < "$1" | tr -d ' '; }

build_release_bundle() {
  local bundle="$1" out_dir="${PKG_ROOT}/$1"
  local WASM_INPUT WASM_OUT JS_OUT WASM_BR JS_BR TOTAL_BR BUDGET STATUS stage_dir tok
  local -a FEATURES=()
  while IFS= read -r tok; do [[ -n "${tok}" ]] && FEATURES+=("${tok}"); done < <(bundle_features "${bundle}")
  echo "==> Building nativeview-web-shell [${bundle}] (wasm-release, ${WASM_TOOLCHAIN}, -Zbuild-std, ${TARGET})"
  (
    cd "${REPO_ROOT}"
    CARGO_TARGET_DIR="${TARGET_DIR}" \
    cargo "+${WASM_TOOLCHAIN}" rustc --locked \
      -p nativeview-web-shell ${FEATURES[@]+"${FEATURES[@]}"} --lib --crate-type cdylib --target "${TARGET}" \
      --profile wasm-release -Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size
  )
  WASM_INPUT="${TARGET_DIR}/${TARGET}/wasm-release/nativeview_web_shell.wasm"

  stage_dir="$(new_stage_dir "${bundle}")"
  "${WASM_BINDGEN_BIN}" --target web --out-dir "${stage_dir}" --no-typescript \
    --remove-producers-section "${WASM_INPUT}"
  WASM_OUT="${stage_dir}/nativeview_web_shell_bg.wasm"
  JS_OUT="${stage_dir}/nativeview_web_shell.js"

  repo_tool wasm sort-funcs "${WASM_OUT}" "${WASM_OUT}"

  WASM_OPT_PASSES=(
    --strip-debug --strip-producers --strip-target-features
    --duplicate-function-elimination --remove-unused-module-elements
    --vacuum --merge-blocks --dce --remove-unused-brs --optimize-instructions --precompute
    --reorder-locals --converge
  )
  "${WASM_OPT_BIN}" "${WASM_OPT_PASSES[@]}" "${WASM_OUT}" -o "${WASM_OUT}.opt"
  mv "${WASM_OUT}.opt" "${WASM_OUT}"

  if command -v terser >/dev/null 2>&1; then
    while IFS= read -r js; do
      terser "${js}" --module --compress passes=3 --mangle --toplevel -o "${js}.min"
      mv "${js}.min" "${js}"
    done < <(find "${stage_dir}" -name '*.js')
  elif command -v npx >/dev/null 2>&1; then
    while IFS= read -r js; do
      npx -y terser@5 "${js}" --module --compress passes=3 --mangle --toplevel -o "${js}.min"
      mv "${js}.min" "${js}"
    done < <(find "${stage_dir}" -name '*.js')
  else
    echo "==> Info: terser/npx not found; shipping unminified JS glue (~2.7 KB brotli more)"
  fi
  while IFS= read -r f; do
    brotli -q 11 -f -k "${f}"
    gzip -9 -f -k "${f}"
  done < <(find "${stage_dir}" -type f \( -name '*.wasm' -o -name '*.js' \))

  publish_bundle "${bundle}" "${stage_dir}" "${out_dir}"
  WASM_OUT="${out_dir}/${PUBLISHED_HASH}/nativeview_web_shell_bg.wasm"
  JS_OUT="${out_dir}/${PUBLISHED_HASH}/nativeview_web_shell.js"
  WASM_BR=$(bytes "${WASM_OUT}.br")
  JS_BR=0
  while IFS= read -r f; do JS_BR=$((JS_BR + $(bytes "${f}"))); done < <(find "${out_dir}" -name '*.js.br')
  TOTAL_BR=$((WASM_BR + JS_BR))
  echo "==> wasm: $(bytes "${WASM_OUT}") raw, $(bytes "${WASM_OUT}.gz") gzip, ${WASM_BR} brotli"
  echo "==> js:   $(bytes "${JS_OUT}") raw (entry), ${JS_BR} brotli (all JS)"
  BUDGET=$(bundle_budget "${bundle}")
  [[ "${BUDGET}" =~ ^[0-9]+$ ]] || { echo "Error: invalid budget '${BUDGET}' for ${bundle}" >&2; exit 1; }
  STATUS="PASS"; (( TOTAL_BR > BUDGET )) && STATUS="WARN: OVER BUDGET" && OVER_BUDGET+=("${bundle}")
  echo "==> [${bundle}] published ${out_dir}/${PUBLISHED_HASH} (manifest.json)"
  echo "==> [${bundle}] size budget (wasm+js brotli): ${TOTAL_BR} / ${BUDGET} bytes [${STATUS}]"
}

OVER_BUDGET=()
for bundle in "${BUNDLES[@]}"; do
  build_release_bundle "${bundle}"
done
echo "==> Serve locally: cargo nv serve hosts/web-shell --port 8080"
if (( ${#OVER_BUDGET[@]} )); then
  echo "Warning: over brotli budget (set WASM_BUDGET_STRICT=1 to fail): ${OVER_BUDGET[*]}" >&2
  if [[ "${WASM_BUDGET_STRICT:-0}" == "1" ]]; then
    exit 1
  fi
fi
