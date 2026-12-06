#!/usr/bin/env bash
# Idempotent, rate-limit-aware topological publisher for workspace crates on crates.io.
#
# Dynamically computes publish layers from `cargo metadata --no-deps --format-version 1`
# using Kahn's topological sort over all workspace crates where `publish != false`.
#
# Usage:
#   scripts/publish-crates.sh --version <X.Y.Z> [--dry-run] [--max-wait-seconds <N>] [--pace-seconds <N>]
#   scripts/publish-crates.sh --topo-sort-stdin   # reads cargo metadata JSON on stdin, emits JSON layers
#   scripts/publish-crates.sh --sparse-url <crate>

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

usage() {
  cat <<'EOF'
Usage: scripts/publish-crates.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>         Release version to verify and publish (required in publish mode)
  --dry-run                 Print publish layers and validate packages without uploading
  --max-wait-seconds <N>    Max seconds to wait for sparse index visibility per layer (default: 300)
  --pace-seconds <N>        Proactive sleep seconds after each published crate when more remain (default: 0; env: NV_CRATES_PACE_SECONDS)
  --manifest-path <path>    Path to root Cargo.toml (default: Cargo.toml)
  --topo-sort-stdin         Internal/test helper: read cargo metadata JSON on stdin and print layers JSON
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
    --topo-sort-stdin)
      MODE="topo-sort-stdin"
      shift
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

compute_topo_layers() {
  local expected_version="${1:-}"
  python3 -c '
import collections
import json
import sys

expected_version = sys.argv[1]
meta = json.load(sys.stdin)

workspace_ids = set(meta.get("workspace_members", []))
packages = [p for p in meta.get("packages", []) if p.get("id") in workspace_ids]

publishable = {}
unpublished = set()

for pkg in packages:
    name = pkg["name"]
    pub = pkg.get("publish")
    # Cargo metadata: publish is None (default allowed) or non-empty list of registries; [] means publish = false.
    if pub is not None and len(pub) == 0:
        unpublished.add(name)
    else:
        publishable[name] = pkg

if expected_version:
    mismatches = [
        (name, pkg["version"])
        for name, pkg in sorted(publishable.items())
        if pkg["version"] != expected_version
    ]
    if mismatches:
        sys.stderr.write(
            f"error: publishable crate version mismatch (expected {expected_version}):\n"
        )
        for name, ver in mismatches:
            sys.stderr.write(f"  - {name}: {ver}\n")
        sys.exit(1)

# Build DAG over the dependencies `cargo publish` resolves against crates.io: normal, build, and
# dev-dependencies that carry a version requirement. Cargo strips path-only dev-dependencies
# (req `*`) from the published manifest, but keeps versioned ones, so those must be published first.
in_degree = {name: 0 for name in publishable}
dependents = collections.defaultdict(set)
closure_violations = []

for name, pkg in publishable.items():
    seen_deps = set()
    for dep in pkg.get("dependencies", []):
        kind = dep.get("kind")
        if kind == "dev" and dep.get("req", "*") == "*":
            continue
        dep_name = dep["name"]
        if dep_name == name:
            continue
        if dep_name in unpublished:
            closure_violations.append((name, dep_name, kind or "normal"))
        elif dep_name in publishable and dep_name not in seen_deps:
            seen_deps.add(dep_name)
            dependents[dep_name].add(name)
            in_degree[name] += 1

if closure_violations:
    sys.stderr.write("error: publishable crate depends on publish = false workspace crate:\n")
    for src, dst, kind in sorted(closure_violations):
        sys.stderr.write(f"  - {src} --({kind})--> {dst}\n")
    sys.exit(1)

layers = []
ready = sorted(name for name, deg in in_degree.items() if deg == 0)
visited = 0

while ready:
    layers.append(ready)
    next_ready = []
    for node in ready:
        visited += 1
        for nxt in dependents[node]:
            in_degree[nxt] -= 1
            if in_degree[nxt] == 0:
                next_ready.append(nxt)
    ready = sorted(next_ready)

if visited != len(publishable):
    remaining = sorted(name for name, deg in in_degree.items() if deg > 0)
    sys.stderr.write(f"error: dependency cycle detected among publishable crates: {remaining}\n")
    sys.exit(1)

print(json.dumps(layers))
' "$expected_version"
}

if [ "$MODE" = "sparse-url" ]; then
  if [ -z "$SPARSE_CRATE" ]; then
    echo "error: --sparse-url requires a crate name" >&2
    exit 2
  fi
  sparse_index_url "$SPARSE_CRATE"
  exit 0
fi

if [ "$MODE" = "topo-sort-stdin" ]; then
  compute_topo_layers "$VERSION"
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
  jwt="$(python3 -c 'import json,sys; v=json.load(sys.stdin).get("value",""); sys.exit(1) if not v else print(v)' <<<"$oidc_resp")"
  payload="$(python3 -c 'import json,sys; print(json.dumps({"jwt": sys.argv[1]}))' "$jwt")"
  token_resp="$(curl -fsSL -X POST \
    -H "Content-Type: application/json" \
    -H "User-Agent: nativeview-release-publisher" \
    -d "$payload" \
    "$CRATES_OIDC_TOKEN_URL")"
  new_token="$(python3 -c 'import json,sys; t=json.load(sys.stdin).get("token",""); sys.exit(1) if not t else print(t)' <<<"$token_resp")"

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
  local url
  url="$(sparse_index_url "$crate")"
  local body
  body="$(curl -fsSL -H 'User-Agent: nativeview-release-publisher' "$url" 2>/dev/null || true)"
  if [ -z "$body" ]; then
    return 1
  fi
  python3 -c '
import json
import sys

target = sys.argv[1]
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        rec = json.loads(line)
    except json.JSONDecodeError:
        continue
    if rec.get("vers") == target:
        sys.exit(0)
sys.exit(1)
' "$ver" <<<"$body"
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

  while [ "$attempt" -le "$MAX_PUBLISH_ATTEMPTS" ]; do
    echo "  [publish] cargo publish --locked -p ${crate} (attempt ${attempt}/${MAX_PUBLISH_ATTEMPTS})"
    if cargo publish --locked --manifest-path "$MANIFEST_PATH" -p "$crate" >"$tmp_log" 2>&1; then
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
      parsed_wait="$(python3 - "$tmp_log" <<'PY'
import email.utils
import re
import sys
import time

text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
m = re.search(r"try again after\s+([A-Za-z]{3},\s+\d+\s+[A-Za-z]{3}\s+\d{4}\s+\d{2}:\d{2}:\d{2}\s+GMT)", text, re.I)
if m:
    try:
        dt = email.utils.parsedate_to_datetime(m.group(1))
        delta = int(dt.timestamp() - time.time()) + 5
        if delta > 0:
            print(min(delta, 900))
            sys.exit(0)
    except Exception:
        pass
m2 = re.search(r"retry-after[:\s]+(\d+)", text, re.I)
if m2:
    print(min(int(m2.group(1)) + 5, 900))
PY
)"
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
LAYERS_JSON="$(cargo metadata --no-deps --format-version 1 --manifest-path "$MANIFEST_PATH" | compute_topo_layers "$VERSION")"

LAYER_COUNT="$(python3 -c 'import json,sys; print(len(json.loads(sys.argv[1])))' "$LAYERS_JSON")"
TOTAL_CRATES="$(python3 -c 'import json,sys; print(sum(len(l) for l in json.loads(sys.argv[1])))' "$LAYERS_JSON")"
echo "Resolved ${TOTAL_CRATES} publishable workspace crate(s) across ${LAYER_COUNT} topological layer(s) for version ${VERSION}."

DRY_RUN_NO_VERIFY_FLAGS=(--no-verify)
if cargo package --help 2>&1 | grep -q -- '--exclude-lockfile'; then
  DRY_RUN_NO_VERIFY_FLAGS+=(--exclude-lockfile)
fi

CRATES_PROCESSED=0

for (( idx = 0; idx < LAYER_COUNT; idx++ )); do
  LAYER_CRATES=()
  while IFS= read -r crate_line; do
    [ -n "$crate_line" ] && LAYER_CRATES+=("$crate_line")
  done < <(python3 -c 'import json,sys; print("\n".join(json.loads(sys.argv[1])[int(sys.argv[2])]))' "$LAYERS_JSON" "$idx")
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
