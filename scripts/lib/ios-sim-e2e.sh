#!/usr/bin/env bash
# Shared headless iOS Simulator E2E lifecycle helpers sourced by:
#   - hosts/ios-shell/e2e/run.sh
#   - hosts/nitro-ui-kit/e2e/run.sh
#   - hosts/rn-kit/e2e/run.sh
#
# Callers set `BUNDLE_ID` and `TMP_DIR`, call `nv_ios_sim_register_traps` + `nv_ios_sim_discover`,
# assemble their `.app` bundle, then call `nv_ios_sim_boot` and `nv_ios_sim_install_and_launch`.

SIM_UDID=""
SIM_INITIAL_STATE=""
SIM_NAME=""
SIM_RUNTIME=""
WE_BOOTED_SIM=0
ACTIVE_CHILD_PID=""

# Discovers an available iPhone Simulator: `NV_IOS_SIM_UDID` if set (others may be in use), else an already-booted iPhone,
# else the newest.
nv_ios_sim_discover() {
  local sim_info
  sim_info="$(xcrun simctl list devices available -j | jq -r --arg udid "${NV_IOS_SIM_UDID:-}" '
    [
      .devices | to_entries[]
      | select(.key | contains("iOS"))
      | .key as $rt
      | .value[]
      | select(.isAvailable == true and ((.name // "") | contains("iPhone")) and ($udid == "" or .udid == $udid))
      | { rt: $rt, name: .name, udid: .udid, state: (.state // "") }
    ]
    | ([ .[] | select(.state == "Booted") ] | last)
      // (sort_by(.rt, .name) | last)
    | if . == null then empty else "\(.udid)\t\(.state)\t\(.name)\t\(.rt)" end
  ')" || sim_info=""

  if [ -z "$sim_info" ]; then
    echo "error: no available iPhone iOS Simulator device found (check 'xcrun simctl list devices available')" >&2
    return 1
  fi

  IFS=$'\t' read -r SIM_UDID SIM_INITIAL_STATE SIM_NAME SIM_RUNTIME <<<"$sim_info"
}

nv_ios_sim_log_device() {
  local label="$1"
  echo "${label}: device='$SIM_NAME' udid=$SIM_UDID runtime=$SIM_RUNTIME (initial=$SIM_INITIAL_STATE)"
}

# Locates a simulator slice framework inside an `.xcframework` without `find | head` (pipefail-safe).
nv_ios_sim_find_framework() {
  local xcframework="$1"
  local fw_name="$2"
  if [ ! -d "$xcframework" ]; then
    return 0
  fi
  local slice candidate
  shopt -s nullglob
  for slice in "$xcframework"/*simulator*; do
    candidate="$slice/$fw_name"
    if [ -d "$candidate" ]; then
      shopt -u nullglob
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  shopt -u nullglob
  return 0
}

nv_ios_sim_run_with_timeout() {
  local timeout_sec="$1"
  shift
  "$@" &
  ACTIVE_CHILD_PID=$!
  local elapsed=0
  while kill -0 "$ACTIVE_CHILD_PID" 2>/dev/null; do
    if [ "$elapsed" -ge "$timeout_sec" ]; then
      kill "$ACTIVE_CHILD_PID" 2>/dev/null || true
      sleep 1
      kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
      wait "$ACTIVE_CHILD_PID" 2>/dev/null || true
      ACTIVE_CHILD_PID=""
      return 124
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done
  local rc=0
  wait "$ACTIVE_CHILD_PID" || rc=$?
  ACTIVE_CHILD_PID=""
  return "$rc"
}

nv_ios_sim_cleanup() {
  if [ -n "${ACTIVE_CHILD_PID:-}" ]; then
    kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
    wait "$ACTIVE_CHILD_PID" 2>/dev/null || true
    ACTIVE_CHILD_PID=""
  fi
  if [ -n "${SIM_UDID:-}" ] && [ -n "${BUNDLE_ID:-}" ]; then
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    xcrun simctl uninstall "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    if [ "${WE_BOOTED_SIM:-0}" -eq 1 ]; then
      xcrun simctl shutdown "$SIM_UDID" >/dev/null 2>&1 || true
    fi
  fi
  if [ -n "${TMP_DIR:-}" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}

nv_ios_sim_register_traps() {
  trap nv_ios_sim_cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
}

nv_ios_sim_boot() {
  local boot_timeout_sec="${1:-120}"
  if [ "$SIM_INITIAL_STATE" != "Booted" ]; then
    xcrun simctl boot "$SIM_UDID" >/dev/null 2>&1 || true
    WE_BOOTED_SIM=1
  fi
  set +e
  nv_ios_sim_run_with_timeout "$boot_timeout_sec" xcrun simctl bootstatus "$SIM_UDID" -b >/dev/null
  local boot_rc=$?
  set -e
  if [ "$boot_rc" -ne 0 ]; then
    if [ "$boot_rc" -eq 124 ]; then
      echo "error: iOS Simulator bootstatus timed out after ${boot_timeout_sec}s (udid=$SIM_UDID)" >&2
    else
      echo "error: iOS Simulator bootstatus failed with exit=$boot_rc (udid=$SIM_UDID)" >&2
    fi
    return 1
  fi
}

# Installs `$1` (`.app`), launches `$BUNDLE_ID` with `--console` + extra `KEY=VAL` env vars (`$5...`),
# enforces `$2` timeout seconds, and verifies `$3` result marker exists on clean exit.
nv_ios_sim_install_and_launch() {
  local app_bundle="$1"
  local timeout_sec="$2"
  local result_file="$3"
  local app_log="$4"
  shift 4

  xcrun simctl install "$SIM_UDID" "$app_bundle"

  set +e
  env "$@" xcrun simctl launch --console --terminate-running-process "$SIM_UDID" "$BUNDLE_ID" >"$app_log" 2>&1 &
  ACTIVE_CHILD_PID=$!
  local elapsed=0
  local timed_out=0
  while kill -0 "$ACTIVE_CHILD_PID" 2>/dev/null; do
    if [ "$elapsed" -ge "$timeout_sec" ]; then
      timed_out=1
      kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
      xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
      break
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done
  wait "$ACTIVE_CHILD_PID"
  local launch_rc=$?
  ACTIVE_CHILD_PID=""
  set -e

  if [ "$timed_out" -ne 0 ] || [ "$launch_rc" -ne 0 ]; then
    if [ "$timed_out" -ne 0 ]; then
      echo "error: iOS Simulator E2E timed out after ${timeout_sec}s" >&2
    else
      echo "error: iOS Simulator E2E process exited non-zero (exit=$launch_rc)" >&2
    fi
    if [ -f "$result_file" ]; then
      echo "--- result marker ---" >&2
      cat "$result_file" >&2
    fi
    if [ -s "$app_log" ]; then
      echo "--- app console log ---" >&2
      cat "$app_log" >&2
    fi
    return 1
  fi

  if [ ! -f "$result_file" ]; then
    echo "error: iOS Simulator E2E exited 0 but produced no result marker" >&2
    if [ -s "$app_log" ]; then
      echo "--- app console log ---" >&2
      cat "$app_log" >&2
    fi
    return 1
  fi
}
