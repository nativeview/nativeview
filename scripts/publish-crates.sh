#!/usr/bin/env bash
# Idempotent, rate-limit-aware topological publisher for workspace crates on crates.io.
#
# Dynamically computes publish layers from `cargo metadata --no-deps --format-version 1`
# using Kahn's topological sort over all workspace crates where `publish != false`.
#
# Usage:
#   scripts/publish-crates.sh --version <X.Y.Z> [--dry-run] [--max-wait-seconds <N>] [--pace-seconds <N>]
#   scripts/publish-crates.sh --sparse-url <crate>
#
# The layer computation, sparse-index lookups and 429 back-off parsing live in
# `cargo repo crates …` (packages/tools/repo-tools/src/release/crates.rs).

set -euo pipefail

VERSION=""
DRY_RUN="false"
MAX_WAIT_SECONDS=300
PACE_SECONDS="${NV_CRATES_PACE_SECONDS:-0}"
MANIFEST_PATH="Cargo.toml"
MODE="publish"
SPARSE_CRATE=""
MAX_PUBLISH_ATTEMPTS=6
LAST_CRATE_PUBLISHED="false"
OIDC_REFRESH_INTERVAL_SECONDS="${NV_OIDC_REFRESH_SECONDS:-1200}"
CRATES_OIDC_TOKEN_URL="${NV_CRATES_OIDC_TOKEN_URL:-https://crates.io/api/v1/trusted_publishing/tokens}"
OIDC_MINTED_AT="${NV_OIDC_MINTED_AT:-$(date +%s)}"
# shellcheck source=lib/repo-tool.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/repo-tool.sh"

usage() {
  cat <<'EOF'
Usage: scripts/publish-crates.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>         Release version to verify and publish (required in publish mode)
  --dry-run                 Print publish layers and validate packages without uploading
  --max-wait-seconds <N>    Max seconds to wait for sparse index visibility per layer (default: 300)
  --pace-seconds <N>        Proactive sleep seconds after each published crate when more remain (default: 0; env: NV_CRATES_PACE_SECONDS)
  --manifest-path <path>    Path to root Cargo.toml (default: Cargo.toml)
  --sparse-url <crate>      Internal/test helper: print crates.io sparse index URL for <crate>
  --refresh-oidc-once       Internal/test helper: exercise OIDC token refresh and print status
  -h, --help                Show this help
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
    --max-wait-seconds)
      MAX_WAIT_SECONDS="${2:-}"
      shift 2
      ;;
    --pace-seconds)
      PACE_SECONDS="${2:-}"
      shift 2
      ;;
    --manifest-path)
      MANIFEST_PATH="${2:-}"
      shift 2
      ;;
    --sparse-url)
      MODE="sparse-url"
      SPARSE_CRATE="${2:-}"
      shift 2
      ;;
    --refresh-oidc-once)
      MODE="refresh-oidc-once"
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

sparse_index_url() {
  local crate_name
  crate_name="$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')"
  local len="${#crate_name}"
  if [ "$len" -eq 1 ]; then
    printf 'https://index.crates.io/1/%s\n' "$crate_name"
  elif [ "$len" -eq 2 ]; then
    printf 'https://index.crates.io/2/%s\n' "$crate_name"
  elif [ "$len" -eq 3 ]; then
    printf 'https://index.crates.io/3/%s/%s\n' "${crate_name:0:1}" "$crate_name"
  else
    printf 'https://index.crates.io/%s/%s/%s\n' "${crate_name:0:2}" "${crate_name:2:2}" "$crate_name"
  fi
}

if [ "$MODE" = "sparse-url" ]; then
  if [ -z "$SPARSE_CRATE" ]; then
    echo "error: --sparse-url requires a crate name" >&2
    exit 2
  fi
  sparse_index_url "$SPARSE_CRATE"
  exit 0
fi

maybe_refresh_oidc_token() {
  local force="${1:-false}"
  if [ "$DRY_RUN" = "true" ]; then
    return 0
  fi
  if [ -n "${CRATES_IO_BOOTSTRAP_TOKEN:-}" ]; then
    return 0
  fi
  if [ -z "${ACTIONS_ID_TOKEN_REQUEST_URL:-}" ] || [ -z "${ACTIONS_ID_TOKEN_REQUEST_TOKEN:-}" ]; then
    return 0
  fi

  local now elapsed
  now="$(date +%s)"
  elapsed=$(( now - OIDC_MINTED_AT ))
  if [ "$force" != "true" ] && [ -n "${CARGO_REGISTRY_TOKEN:-}" ] && [ "$elapsed" -lt "$OIDC_REFRESH_INTERVAL_SECONDS" ]; then
    return 0
  fi

  local req_url="${ACTIONS_ID_TOKEN_REQUEST_URL}"
  case "$req_url" in
    *\?*) req_url="${req_url}&audience=crates.io" ;;
    *) req_url="${req_url}?audience=crates.io" ;;
  esac

  local oidc_resp jwt payload token_resp new_token
  oidc_resp="$(curl -fsSL -H "Authorization: bearer ${ACTIONS_ID_TOKEN_REQUEST_TOKEN}" "$req_url")"
  jwt="$(repo_tool json get /value <<<"$oidc_resp")"
  # A JWT is base64url segments joined by dots: nothing in it needs JSON escaping.
  payload="$(printf '{"jwt":"%s"}' "$jwt")"
  token_resp="$(curl -fsSL -X POST \
    -H "Content-Type: application/json" \
    -H "User-Agent: nativeview-release-publisher" \
    -d "$payload" \
    "$CRATES_OIDC_TOKEN_URL")"
  new_token="$(repo_tool json get /token <<<"$token_resp")"

  export CARGO_REGISTRY_TOKEN="$new_token"
  OIDC_MINTED_AT="$(date +%s)"
  echo "  [auth] Refreshed crates.io OIDC Trusted Publishing token (elapsed=${elapsed}s)."
}

if [ "$MODE" = "refresh-oidc-once" ]; then
  before_token="${CARGO_REGISTRY_TOKEN:-}"
  maybe_refresh_oidc_token "false"
  if [ "${CARGO_REGISTRY_TOKEN:-}" != "$before_token" ]; then
    echo "REFRESHED=true"
  else
    echo "REFRESHED=false"
  fi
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

if ! [[ "$MAX_WAIT_SECONDS" =~ ^[0-9]+$ ]]; then
  echo "error: --max-wait-seconds must be a non-negative integer" >&2
  exit 2
fi

if ! [[ "$PACE_SECONDS" =~ ^[0-9]+$ ]]; then
  echo "error: --pace-seconds / NV_CRATES_PACE_SECONDS must be a non-negative integer" >&2
  exit 2
fi

sparse_index_has_version() {
  local crate="$1"
  local ver="$2"
  curl -fsSL -H 'User-Agent: nativeview-release-publisher' "$(sparse_index_url "$crate")" 2>/dev/null \
    | repo_tool crates index-has "$ver"
}

wait_for_sparse_index() {
  local crate="$1"
  local ver="$2"
  local start_ts now elapsed delay
  start_ts="$(date +%s)"
  delay=5

  while true; do
    if sparse_index_has_version "$crate" "$ver"; then
      echo "  [indexed] ${crate}@${ver} is visible in crates.io sparse index."
      return 0
    fi
    now="$(date +%s)"
    elapsed=$(( now - start_ts ))
    if [ "$elapsed" -ge "$MAX_WAIT_SECONDS" ]; then
      echo "error: timed out after ${elapsed}s waiting for ${crate}@${ver} in sparse index" >&2
      return 1
    fi
    echo "  [wait] ${crate}@${ver} not yet in sparse index (${elapsed}s/${MAX_WAIT_SECONDS}s); retrying in ${delay}s..."
    sleep "$delay"
    if [ "$delay" -lt 30 ]; then
      delay=$(( delay * 2 ))
      [ "$delay" -gt 30 ] && delay=30
    fi
  done
}

publish_one_crate() {
  local crate="$1"
  local ver="$2"
  local attempt=1
  local backoff=60
  local tmp_log
  LAST_CRATE_PUBLISHED="false"
  tmp_log="$(mktemp)"

  local allow_dirty_args=()
  if [ "$DRY_RUN" != "true" ] \
    && command -v git >/dev/null 2>&1 \
    && git rev-parse --is-inside-work-tree >/dev/null 2>&1 \
    && [ -z "$(git status --porcelain)" ]; then
    # Working tree has zero uncommitted tracked/untracked changes; allow Cargo to
    # package gitignored generated C/C++ headers explicitly listed in crate `include`.
    allow_dirty_args=(--allow-dirty)
  fi

  while [ "$attempt" -le "$MAX_PUBLISH_ATTEMPTS" ]; do
    echo "  [publish] cargo publish --locked -p ${crate} (attempt ${attempt}/${MAX_PUBLISH_ATTEMPTS})"
    if cargo publish --locked "${allow_dirty_args[@]}" --manifest-path "$MANIFEST_PATH" -p "$crate" >"$tmp_log" 2>&1; then
      cat "$tmp_log"
      rm -f "$tmp_log"
      LAST_CRATE_PUBLISHED="true"
      return 0
    fi

    cat "$tmp_log" >&2
    if grep -qiE 'already exists on crates\.io|already uploaded' "$tmp_log"; then
      echo "  [skip] ${crate}@${ver} already exists on crates.io (race-safe skip)."
      rm -f "$tmp_log"
      LAST_CRATE_PUBLISHED="false"
      return 0
    fi

    if grep -qiE '429|too many requests|rate limit|please try again after' "$tmp_log"; then
      local wait_s="$backoff"
      local parsed_wait
      parsed_wait="$(repo_tool crates retry-after "$tmp_log")"
      if [ -n "$parsed_wait" ] && [[ "$parsed_wait" =~ ^[0-9]+$ ]]; then
        wait_s="$parsed_wait"
      fi
      echo "  [rate-limit] HTTP 429 for ${crate}; sleeping ${wait_s}s before retry..." >&2
      sleep "$wait_s"
      maybe_refresh_oidc_token
      backoff=$(( backoff * 2 ))
      [ "$backoff" -gt 600 ] && backoff=600
      attempt=$(( attempt + 1 ))
      continue
    fi

    rm -f "$tmp_log"
    return 1
  done

  rm -f "$tmp_log"
  echo "error: exceeded max publish attempts (${MAX_PUBLISH_ATTEMPTS}) for ${crate}@${ver}" >&2
  return 1
}

echo "Computing topological publish layers from ${MANIFEST_PATH}..."
# One line per layer, crate names separated by spaces.
LAYERS_TEXT="$(cargo metadata --no-deps --format-version 1 --manifest-path "$MANIFEST_PATH" \
  | repo_tool crates layers --version "$VERSION")"
LAYERS=()
while IFS= read -r layer_line; do
  [ -n "$layer_line" ] && LAYERS+=("$layer_line")
done <<<"$LAYERS_TEXT"
LAYER_COUNT="${#LAYERS[@]}"
TOTAL_CRATES="$(printf '%s\n' "${LAYERS[@]}" | wc -w | tr -d ' ')"
echo "Resolved ${TOTAL_CRATES} publishable workspace crate(s) across ${LAYER_COUNT} topological layer(s) for version ${VERSION}."

DRY_RUN_NO_VERIFY_FLAGS=(--no-verify)
if cargo package --help 2>&1 | grep -q -- '--exclude-lockfile'; then
  DRY_RUN_NO_VERIFY_FLAGS+=(--exclude-lockfile)
fi

CRATES_PROCESSED=0

for (( idx = 0; idx < LAYER_COUNT; idx++ )); do
  read -r -a LAYER_CRATES <<<"${LAYERS[$idx]}"
  echo "=== Layer ${idx} (${#LAYER_CRATES[@]} crate(s)) ==="
  maybe_refresh_oidc_token
  PUBLISHED_IN_LAYER=()

  for crate in "${LAYER_CRATES[@]}"; do
    CRATES_PROCESSED=$(( CRATES_PROCESSED + 1 ))
    if [ "$DRY_RUN" = "true" ]; then
      echo "  [dry-run] layer=${idx} crate=${crate} version=${VERSION}"
      if [ "$idx" -eq 0 ]; then
        cargo package --locked --manifest-path "$MANIFEST_PATH" -p "$crate"
      else
        cargo package --locked --manifest-path "$MANIFEST_PATH" -p "$crate" "${DRY_RUN_NO_VERIFY_FLAGS[@]}"
      fi
      continue
    fi

    if sparse_index_has_version "$crate" "$VERSION"; then
      echo "  [skip] ${crate}@${VERSION} already present in crates.io sparse index."
      continue
    fi

    publish_one_crate "$crate" "$VERSION"
    if [ "$LAST_CRATE_PUBLISHED" = "true" ]; then
      PUBLISHED_IN_LAYER+=("$crate")
      if [ "$PACE_SECONDS" -gt 0 ] && [ "$CRATES_PROCESSED" -lt "$TOTAL_CRATES" ]; then
        echo "  [pace] Sleeping ${PACE_SECONDS}s before next crate (${CRATES_PROCESSED}/${TOTAL_CRATES})..."
        sleep "$PACE_SECONDS"
        maybe_refresh_oidc_token
      fi
    fi
  done

  if [ "$DRY_RUN" != "true" ] && [ "${#PUBLISHED_IN_LAYER[@]}" -gt 0 ]; then
    echo "Waiting for Layer ${idx} crates to appear in crates.io sparse index..."
    for crate in "${PUBLISHED_IN_LAYER[@]}"; do
      wait_for_sparse_index "$crate" "$VERSION"
    done
  fi
done

echo "crates.io publish pipeline complete for version ${VERSION} (dry_run=${DRY_RUN})."
