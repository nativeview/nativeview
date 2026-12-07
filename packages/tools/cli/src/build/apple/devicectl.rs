//! Apple signing team resolution (`security find-identity`) and physical iPhone discovery,
//! installation, and launch via `xcrun devicectl`.

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::contains_ignore_ascii_case;

use super::macos_bundle::run_checked;

/// Physical iOS device discovered from `xcrun devicectl list devices --json-output`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosPhysicalDevice {
    pub identifier: String,
    pub udid: String,
    pub name: String,
    pub marketing_name: String,
    pub os_version: String,
    pub connection_state: String,
    pub pairing_state: String,
    pub developer_mode_enabled: Option<bool>,
}

impl IosPhysicalDevice {
    fn is_connected(&self) -> bool {
        self.connection_state.eq_ignore_ascii_case("connected")
            || self.connection_state.eq_ignore_ascii_case("available")
    }

    fn is_paired(&self) -> bool {
        self.pairing_state.eq_ignore_ascii_case("paired")
    }
}

/// Extracts unique 10-character Apple Team IDs from `security find-identity -v -p codesigning` output.
pub(crate) fn parse_codesigning_team_ids(stdout: &str) -> Vec<String> {
    let mut teams = Vec::new();
    for line in stdout.lines() {
        let Some(q1) = line.find('"') else { continue };
        let Some(q2) = line[q1 + 1..].find('"') else { continue };
        let label = &line[q1 + 1..q1 + 1 + q2];
        if !label.starts_with("Apple Development:")
            && !label.starts_with("iPhone Developer:")
            && !label.starts_with("Apple Distribution:")
            && !label.starts_with("iPhone Distribution:")
        {
            continue;
        }
        if let (Some(lp), Some(rp)) = (label.rfind('('), label.rfind(')'))
            && rp > lp + 1
        {
            let cand = label[lp + 1..rp].trim();
            if cand.len() == 10 && cand.bytes().all(|b| b.is_ascii_alphanumeric()) {
                let upper = cand.to_ascii_uppercase();
                if !teams.contains(&upper) {
                    teams.push(upper);
                }
            }
        }
    }
    teams
}

fn validate_team_id_arg(raw: &str, source: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.len() != 10 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(format!(
            "invalid Apple Team ID '{raw}' from {source} (expected 10 ASCII alphanumeric characters, e.g. 'A1B2C3D4E5')"
        ));
    }
    Ok(trimmed.to_ascii_uppercase())
}

/// Resolves the Apple Development Team ID using precedence:
/// `--team` > `NV_APPLE_TEAM_ID` > `nativeview.toml [apple].team_id` > unique auto-detected keychain cert.
pub(crate) fn resolve_apple_team_id(
    cli_team: Option<&str>,
    env_team: Option<&str>,
    manifest_team: Option<&str>,
    probe_keychain: bool,
) -> Result<(Option<String>, Vec<String>), String> {
    if let Some(t) = cli_team.filter(|s| !s.trim().is_empty()) {
        return Ok((Some(validate_team_id_arg(t, "--team")?), Vec::new()));
    }
    if let Some(t) = env_team.filter(|s| !s.trim().is_empty()) {
        return Ok((Some(validate_team_id_arg(t, "NV_APPLE_TEAM_ID")?), Vec::new()));
    }
    if let Some(t) = manifest_team.filter(|s| !s.trim().is_empty()) {
        return Ok((Some(validate_team_id_arg(t, "nativeview.toml [apple].team_id")?), Vec::new()));
    }
    if !probe_keychain || !cfg!(target_os = "macos") {
        return Ok((None, Vec::new()));
    }
    let Ok(out) = Command::new("security")
        .args(["find-identity", "-v", "-p", "codesigning"])
        .output()
    else {
        return Ok((None, Vec::new()));
    };
    if !out.status.success() {
        return Ok((None, Vec::new()));
    }
    let found = parse_codesigning_team_ids(&String::from_utf8_lossy(&out.stdout));
    if found.len() == 1 {
        Ok((Some(found[0].clone()), found))
    } else {
        Ok((None, found))
    }
}

fn parse_devicectl_dev_mode(dev: &serde_json::Value) -> Option<bool> {
    if let Some(obj) = dev
        .pointer("/properties/state/developerModeStatus")
        .and_then(serde_json::Value::as_object)
    {
        if obj.contains_key("enabled") {
            return Some(true);
        }
        if obj.contains_key("disabled") {
            return Some(false);
        }
    }
    if let Some(s) = dev
        .pointer("/deviceProperties/developerModeStatus")
        .and_then(serde_json::Value::as_str)
    {
        if s.eq_ignore_ascii_case("enabled") {
            return Some(true);
        }
        if s.eq_ignore_ascii_case("disabled") {
            return Some(false);
        }
    }
    None
}

fn str_at<'a>(val: &'a serde_json::Value, pointers: &[&str]) -> &'a str {
    for p in pointers {
        if let Some(s) = val.pointer(p).and_then(serde_json::Value::as_str)
            && !s.trim().is_empty()
        {
            return s;
        }
    }
    ""
}

/// Parses `xcrun devicectl list devices --json-output` JSON (supporting both Xcode 27 `properties.*`
/// and Xcode 15–16 `hardwareProperties`/`deviceProperties`/`connectionProperties`) and selects
/// the target physical iPhone / iPad.
pub(crate) fn select_physical_ios_device(
    devices_json: &str,
    query: Option<&str>,
) -> Result<IosPhysicalDevice, String> {
    let parsed: serde_json::Value = serde_json::from_str(devices_json)
        .map_err(|e| format!("failed to parse `xcrun devicectl list devices` JSON: {e}"))?;
    let list = parsed
        .pointer("/result/devices")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "`xcrun devicectl` JSON missing `result.devices` array".to_owned())?;

    let mut candidates = Vec::new();
    for dev in list {
        let platform = str_at(dev, &["/properties/hardware/platform", "/hardwareProperties/platform"]);
        let reality = str_at(dev, &["/properties/hardware/reality", "/hardwareProperties/reality"]);
        if !platform.eq_ignore_ascii_case("iOS") || !reality.eq_ignore_ascii_case("physical") {
            continue;
        }
        let identifier = str_at(dev, &["/identifier"]).to_owned();
        if identifier.is_empty() {
            continue;
        }
        let udid = str_at(dev, &["/properties/hardware/udid", "/hardwareProperties/udid"]).to_owned();
        let name = str_at(dev, &["/properties/state/name", "/deviceProperties/name"]).to_owned();
        let marketing_name = str_at(
            dev,
            &["/properties/hardware/marketingName", "/hardwareProperties/marketingName"],
        )
        .to_owned();
        let os_version = str_at(
            dev,
            &[
                "/properties/software/osVersionNumber/stringValue",
                "/deviceProperties/osVersionNumber",
            ],
        )
        .to_owned();
        let connection_state = str_at(
            dev,
            &["/properties/connection/state", "/connectionProperties/tunnelState"],
        )
        .to_owned();
        let pairing_state = str_at(
            dev,
            &["/properties/connection/pairingState", "/connectionProperties/pairingState"],
        )
        .to_owned();
        candidates.push(IosPhysicalDevice {
            identifier,
            udid,
            name,
            marketing_name,
            os_version,
            connection_state,
            pairing_state,
            developer_mode_enabled: parse_devicectl_dev_mode(dev),
        });
    }

    if candidates.is_empty() {
        return Err(
            "no physical iOS devices found via `xcrun devicectl`. Connect your iPhone over USB (or enable Wi-Fi debugging in Xcode -> Window -> Devices and Simulators) and trust this Mac."
                .to_owned(),
        );
    }

    let rank = |d: &IosPhysicalDevice| {
        (
            d.is_connected(),
            d.is_paired(),
            d.developer_mode_enabled == Some(true),
            d.marketing_name.contains("iPhone"),
        )
    };

    if let Some(raw) = query.map(str::trim).filter(|s| !s.is_empty()) {
        let exact: Vec<&IosPhysicalDevice> = candidates
            .iter()
            .filter(|d| d.identifier == raw || d.udid == raw || d.name == raw)
            .collect();
        let matches: Vec<&IosPhysicalDevice> = if !exact.is_empty() {
            exact
        } else {
            candidates
                .iter()
                .filter(|d| {
                    contains_ignore_ascii_case(&d.name, raw)
                        || contains_ignore_ascii_case(&d.marketing_name, raw)
                })
                .collect()
        };
        return matches
            .into_iter()
            .max_by_key(|d| rank(d))
            .cloned()
            .ok_or_else(|| format!("no physical iOS device matching '{raw}'"));
    }

    let best = candidates
        .iter()
        .max_by_key(|d| rank(d))
        .expect("non-empty candidates")
        .clone();
    if !best.is_connected() {
        let names: Vec<String> = candidates
            .iter()
            .map(|d| format!("{} ({}, state={})", d.name, d.marketing_name, d.connection_state))
            .collect();
        return Err(format!(
            "found paired iOS device(s) but none are currently connected/available: {}.\nUnlock your iPhone and connect it via USB or the same Wi-Fi network.",
            names.join(", ")
        ));
    }
    Ok(best)
}

/// Installs and launches a signed `.app` bundle on a physical iPhone via `xcrun devicectl`.
pub(crate) fn launch_ios_device_app(
    app_bundle: &Path,
    bundle_id: &str,
    device_query: Option<&str>,
    pair_uri: Option<&str>,
    shell_args: &[String],
) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp_json = env::temp_dir().join(format!("nv-devicectl-{}-{nanos}.json", std::process::id()));
    let list_status = Command::new("xcrun")
        .args(["devicectl", "list", "devices", "--json-output"])
        .arg(&tmp_json)
        .output()
        .map_err(|e| format!("failed to run `xcrun devicectl list devices`: {e}"))?;
    let json_text = fs::read_to_string(&tmp_json).ok();
    let _ = fs::remove_file(&tmp_json);
    if !list_status.status.success() {
        let stderr = String::from_utf8_lossy(&list_status.stderr);
        return Err(format!("`xcrun devicectl list devices` failed: {}", stderr.trim()));
    }
    let json = json_text
        .ok_or_else(|| "`xcrun devicectl list devices` did not emit JSON output".to_owned())?;
    let device = select_physical_ios_device(&json, device_query)?;
    println!(
        "==> iPhone: {} ({}, iOS {}, state={})",
        device.name, device.marketing_name, device.os_version, device.connection_state
    );
    if device.developer_mode_enabled == Some(false) {
        return Err(format!(
            "Developer Mode is disabled on '{}'. Enable it on your iPhone under Settings -> Privacy & Security -> Developer Mode, then retry.",
            device.name
        ));
    }

    println!("==> Installing {} onto {}...", app_bundle.display(), device.name);
    run_checked(
        "xcrun",
        &[
            "devicectl".to_owned(),
            "device".to_owned(),
            "install".to_owned(),
            "app".to_owned(),
            "--device".to_owned(),
            device.identifier.clone(),
            app_bundle.display().to_string(),
        ],
    )?;

    println!("==> Launching {bundle_id} on {}...", device.name);
    let mut launch = Command::new("xcrun");
    launch.args([
        "devicectl",
        "device",
        "process",
        "launch",
        "--terminate-existing",
        "--device",
        &device.identifier,
    ]);
    if let Some(uri) = pair_uri {
        let env_json = serde_json::json!({ "NV_PAIR_CONNECT": uri }).to_string();
        launch.args(["--environment-variables", &env_json]);
    }
    launch.arg(bundle_id);
    if !shell_args.is_empty() {
        launch.arg("--").args(shell_args);
    }
    let status = launch
        .status()
        .map_err(|e| format!("failed to run `xcrun devicectl device process launch`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`xcrun devicectl device process launch` failed with {status}.\n\
             Tip: if this is your first install with a Personal Team, trust the developer certificate on your iPhone under Settings -> General -> VPN & Device Management."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codesigning_team_ids_from_security_output() {
        let sample = r#"
  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Apple Development: Jane Doe (A1B2C3D4E5)"
  2) FEDCBA9876543210FEDCBA9876543210FEDCBA98 "Apple Distribution: Acme Inc. (A1B2C3D4E5)"
  3) 1111111111111111111111111111111111111111 "Developer ID Application: Ignored (ZZZZZZZZZZ)"
  4) 2222222222222222222222222222222222222222 "iPhone Developer: Second Team (9X8Y7Z6W5V)"
     4 valid identities found
"#;
        assert_eq!(parse_codesigning_team_ids(sample), vec!["A1B2C3D4E5", "9X8Y7Z6W5V"]);
    }

    #[test]
    fn selects_physical_ios_device_across_xcode27_and_legacy_devicectl_schemas() {
        let xcode27_json = r#"{
          "result": {
            "devices": [
              {
                "identifier": "UUID-OFFLINE",
                "properties": {
                  "connection": { "pairingState": "paired", "state": "unavailable" },
                  "hardware": { "platform": "iOS", "reality": "physical", "marketingName": "iPhone 12 mini", "udid": "UDID-12" },
                  "software": { "osVersionNumber": { "stringValue": "26.6" } },
                  "state": { "name": "Old iPhone", "developerModeStatus": { "disabled": {} } }
                }
              },
              {
                "identifier": "UUID-LIVE",
                "properties": {
                  "connection": { "pairingState": "paired", "state": "connected" },
                  "hardware": { "platform": "iOS", "reality": "physical", "marketingName": "iPhone 16 Pro", "udid": "UDID-16" },
                  "software": { "osVersionNumber": { "stringValue": "27.0" } },
                  "state": { "name": "My iPhone", "developerModeStatus": { "enabled": {} } }
                }
              }
            ]
          }
        }"#;
        let auto = select_physical_ios_device(xcode27_json, None).expect("auto-selects live iPhone");
        assert_eq!(auto.identifier, "UUID-LIVE");
        assert_eq!(auto.udid, "UDID-16");
        assert_eq!(auto.developer_mode_enabled, Some(true));

        let by_name = select_physical_ios_device(xcode27_json, Some("12 mini")).expect("query by marketing name");
        assert_eq!(by_name.identifier, "UUID-OFFLINE");
        assert_eq!(by_name.developer_mode_enabled, Some(false));

        let legacy_json = r#"{
          "result": {
            "devices": [
              {
                "identifier": "UUID-LEGACY",
                "connectionProperties": { "pairingState": "paired", "tunnelState": "connected" },
                "deviceProperties": { "name": "Dev Phone", "osVersionNumber": "18.2", "developerModeStatus": "enabled" },
                "hardwareProperties": { "platform": "iOS", "reality": "physical", "marketingName": "iPhone 15", "udid": "UDID-15" }
              }
            ]
          }
        }"#;
        let leg = select_physical_ios_device(legacy_json, None).expect("legacy schema");
        assert_eq!(leg.identifier, "UUID-LEGACY");
        assert_eq!(leg.name, "Dev Phone");
        assert_eq!(leg.os_version, "18.2");
        assert_eq!(leg.developer_mode_enabled, Some(true));
    }

    #[test]
    fn team_id_precedence_and_validation() {
        let (t, _) = resolve_apple_team_id(Some("a1b2c3d4e5"), Some("9999999999"), Some("8888888888"), false).unwrap();
        assert_eq!(t.as_deref(), Some("A1B2C3D4E5"));
        let (t, _) = resolve_apple_team_id(None, Some("9999999999"), Some("8888888888"), false).unwrap();
        assert_eq!(t.as_deref(), Some("9999999999"));
        let (t, _) = resolve_apple_team_id(None, None, Some("8888888888"), false).unwrap();
        assert_eq!(t.as_deref(), Some("8888888888"));
        assert!(resolve_apple_team_id(Some("BAD"), None, None, false).is_err());
    }
}
