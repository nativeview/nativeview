#!/usr/bin/env bash
# Headless iOS Simulator runtime E2E runner for `hosts/ios-shell` (`nv_ios_shell`).
# Packages `nv_ios_shell` into an ad-hoc signed `.app` bundle, boots an available iPhone
# Simulator (never shutting down a user-booted simulator), launches `NV_IOS_E2E_PROBE=1`,
# asserts the structured JSON pass marker, and cleans up deterministically on exit.
set -euo pipefail

BIN="${1:-}"
if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  echo "usage: $0 <path/to/nv_ios_shell>" >&2
  exit 1
fi

BUNDLE_ID="io.github.nativeview.ios-shell-e2e"
TIMEOUT_SEC="${NV_IOS_E2E_TIMEOUT_SEC:-60}"

# Discover available iOS Simulator devices (prefer an already-booted iPhone, else newest iPhone).
SIM_INFO="$(python3 - <<'PY'
import json, subprocess, sys
raw = subprocess.check_output(["xcrun", "simctl", "list", "devices", "available", "-j"], text=True)
data = json.loads(raw)
booted = []
shutdown = []
for runtime, devs in data.get("devices", {}).items():
    if "iOS" not in runtime:
        continue
    for d in devs:
        if not d.get("isAvailable", False):
            continue
        name = d.get("name", "")
        if "iPhone" not in name:
            continue
        entry = (runtime, name, d["udid"], d.get("state", ""))
        if d.get("state") == "Booted":
            booted.append(entry)
        else:
            shutdown.append(entry)
if booted:
    rt, name, udid, state = booted[-1]
    print(f"{udid}\t{state}\t{name}\t{rt}")
elif shutdown:
    # Sort by runtime string descending so newest iOS runtime wins.
    shutdown.sort(key=lambda e: (e[0], e[1]))
    rt, name, udid, state = shutdown[-1]
    print(f"{udid}\t{state}\t{name}\t{rt}")
PY
)" || SIM_INFO=""

if [ -z "$SIM_INFO" ]; then
  if [ -n "${CI:-}" ]; then
    echo "skip: no available iOS Simulator runtime installed on CI" >&2
    exit 0
  fi
  echo "error: no available iPhone iOS Simulator device found (check 'xcrun simctl list devices available')" >&2
  exit 1
fi

IFS=$'\t' read -r SIM_UDID SIM_INITIAL_STATE SIM_NAME SIM_RUNTIME <<<"$SIM_INFO"
WE_BOOTED_SIM=0
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-ios-e2e.XXXXXX")"
APP_BUNDLE="$TMP_DIR/NvIosShellE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
APP_PID=""

cleanup() {
  if [ -n "${SIM_UDID:-}" ]; then
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    xcrun simctl uninstall "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    if [ "$WE_BOOTED_SIM" -eq 1 ]; then
      xcrun simctl shutdown "$SIM_UDID" >/dev/null 2>&1 || true
    fi
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

echo "iOS Simulator E2E: device='$SIM_NAME' udid=$SIM_UDID runtime=$SIM_RUNTIME (initial=$SIM_INITIAL_STATE)"

# 1. Assemble minimal canonical .app bundle matching `nv build -t ios-sim`.
mkdir -p "$APP_BUNDLE"
cp "$BIN" "$APP_BUNDLE/nv_ios_shell"
chmod +x "$APP_BUNDLE/nv_ios_shell"
cat >"$APP_BUNDLE/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NvIosShellE2E</string>
  <key>CFBundleExecutable</key>
  <string>nv_ios_shell</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvIosShellE2E</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>17.0</string>
  <key>UILaunchScreen</key>
  <dict/>
  <key>UIDeviceFamily</key>
  <array>
    <integer>1</integer>
    <integer>2</integer>
  </array>
  <key>UIApplicationSupportsIndirectInputEvents</key>
  <true/>
  <key>UISupportedInterfaceOrientations</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
  </array>
  <key>UIViewControllerBasedStatusBarAppearance</key>
  <true/>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key>
    <false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key>
          <string>Default Configuration</string>
          <key>UISceneDelegateClassName</key>
          <string>NvIosSceneDelegate</string>
        </dict>
      </array>
    </dict>
  </dict>
</dict>
</plist>
EOF
codesign --force --sign - "$APP_BUNDLE" >/dev/null 2>&1

# 2. Boot simulator headlessly (if not already booted) and wait for SpringBoard readiness.
if [ "$SIM_INITIAL_STATE" != "Booted" ]; then
  xcrun simctl boot "$SIM_UDID" >/dev/null 2>&1 || true
  WE_BOOTED_SIM=1
fi
xcrun simctl bootstatus "$SIM_UDID" -b >/dev/null

# 3. Install and launch the E2E probe app synchronously with `--console`, guarded by a hard timeout.
xcrun simctl install "$SIM_UDID" "$APP_BUNDLE"

set +e
python3 - "$SIM_UDID" "$BUNDLE_ID" "$RESULT_FILE" "$APP_LOG" "$TIMEOUT_SEC" <<'PY'
import os, subprocess, sys

udid, bundle_id, result_file, log_path, timeout_s = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5])
env = os.environ.copy()
env["SIMCTL_CHILD_NV_IOS_E2E_PROBE"] = "1"
env["SIMCTL_CHILD_NV_IOS_E2E_RESULT_PATH"] = result_file

with open(log_path, "wb") as logf:
    proc = subprocess.Popen(
        ["xcrun", "simctl", "launch", "--console", "--terminate-running-process", udid, bundle_id],
        env=env,
        stdout=logf,
        stderr=subprocess.STDOUT,
    )
    try:
        rc = proc.wait(timeout=timeout_s)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait()
        subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        sys.stderr.write(f"error: iOS Simulator E2E timed out after {timeout_s}s\n")
        sys.exit(124)
    sys.exit(rc)
PY
LAUNCH_RC=$?
set -e

if [ ! -f "$RESULT_FILE" ]; then
  echo "error: iOS Simulator E2E produced no result marker (exit=$LAUNCH_RC)" >&2
  if [ -s "$APP_LOG" ]; then
    echo "--- app console log ---" >&2
    cat "$APP_LOG" >&2
  fi
  exit 1
fi

echo "iOS Simulator E2E result: $(cat "$RESULT_FILE")"

python3 - "$RESULT_FILE" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as f:
    r = json.load(f)
if r.get("status") != "PASS":
    sys.stderr.write(f"error: iOS Simulator E2E FAILED: {r.get('detail')}\n")
    sys.exit(1)
assert r["node_count"] == 5, f"expected 5 nodes, got {r['node_count']}"
assert r["initial_label"] == "Clicks: 0", f"bad initial_label: {r['initial_label']}"
assert r["post_props_title"] == "NV iOS Sim E2E", f"bad post_props_title: {r['post_props_title']}"
assert r["post_tap_label"] == "Clicks: 2", f"bad post_tap_label: {r['post_tap_label']}"
assert r["emitted_events"] >= 2, f"expected >=2 emitted_events, got {r['emitted_events']}"
bf = r["button_frame"]
assert bf[2] > 0 and abs(bf[3] - 44.0) <= 1.0, f"bad button_frame: {bf}"
PY
