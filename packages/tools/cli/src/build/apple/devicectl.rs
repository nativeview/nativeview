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
    pub transport_type: Option<String>,
    pub boot_state: Option<String>,
    pub developer_mode_enabled: Option<bool>,
}

impl IosPhysicalDevice {
    fn is_actively_connected(&self) -> bool {
        self.connection_state.eq_ignore_ascii_case("connected")
            || self.connection_state.eq_ignore_ascii_case("available")
    }

    /// True when the device is reachable by `xcrun devicectl` (`available (paired)`).
    ///
    /// In Xcode 15–27 CoreDevice JSON, `properties.connection.state == "disconnected"` (or
    /// legacy `tunnelState == "disconnected"`) means the CoreDevice tunnel is idle/on-demand,
    /// not that the phone is unplugged — `devicectl install`/`launch` opens the tunnel
    /// automatically when paired over USB (`wired`) or Wi-Fi (`localNetwork`).
    fn is_connected(&self) -> bool {
        if self.is_actively_connected() {
            return true;
        }
        self.connection_state.eq_ignore_ascii_case("disconnected")
            && self.is_paired()
            && (self.transport_type.is_some()
                || self
                    .boot_state
                    .as_deref()
                    .is_some_and(|b| b.eq_ignore_ascii_case("booted")))
    }

    fn is_wired(&self) -> bool {
        self.transport_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("wired"))
    }

    fn is_paired(&self) -> bool {
        self.pairing_state.eq_ignore_ascii_case("paired")
    }
}

/// Extracts unique valid codesigning certificate SHA-1 fingerprints (40 uppercase hex chars)
/// for Apple/iPhone Development & Distribution identities from `security find-identity -v -p codesigning`.
pub(crate) fn parse_valid_codesigning_hashes(stdout: &str) -> Vec<String> {
    let mut hashes = Vec::new();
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
        let prefix = line[..q1].trim();
        if let Some(sha1) = prefix.split_whitespace().last()
            && sha1.len() == 40
            && sha1.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let upper = sha1.to_ascii_uppercase();
            if !hashes.contains(&upper) {
                hashes.push(upper);
            }
        }
    }
    hashes
}

/// Extracts the 10-character Apple Team ID from an `openssl x509 -noout -subject` line's `OU=` field.
///
/// In Apple Development certificates, the 10-char parenthetical in `CN=Apple Development: Name (XXXX)`
/// is the member/certificate ID — the actual `DEVELOPMENT_TEAM` is the X.509 `OU=` attribute.
pub(crate) fn parse_x509_ou_team_id(subject: &str) -> Option<String> {
    let line = subject
        .lines()
        .find(|l| l.trim_start().starts_with("subject="))
        .unwrap_or(subject);
    let body = line.trim().strip_prefix("subject=").unwrap_or(line.trim());
    for part in body.split([',', '/']) {
        let trimmed = part.trim();
        let Some(val) = trimmed
            .strip_prefix("OU=")
            .or_else(|| trimmed.strip_prefix("OU ="))
        else {
            continue;
        };
        let cand = val.trim();
        if cand.len() == 10 && cand.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Some(cand.to_ascii_uppercase());
        }
    }
    None
}

fn parse_openssl_sha1_fingerprint(out: &str) -> Option<String> {
    for line in out.lines() {
        let trimmed = line.trim();
        if let Some((_, rhs)) = trimmed.split_once("Fingerprint=") {
            let hex: String = rhs.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            if hex.len() == 40 {
                return Some(hex.to_ascii_uppercase());
            }
        }
    }
    None
}

fn discover_keychain_team_ids() -> Vec<String> {
    let Ok(ident_out) = Command::new("security")
        .args(["find-identity", "-v", "-p", "codesigning"])
        .output()
    else {
        return Vec::new();
    };
    if !ident_out.status.success() {
        return Vec::new();
    }
    let valid_hashes = parse_valid_codesigning_hashes(&String::from_utf8_lossy(&ident_out.stdout));
    if valid_hashes.is_empty() {
        return Vec::new();
    }

    let mut teams = Vec::new();
    for query in ["Apple Development", "iPhone Developer", "Apple Distribution"] {
        let Ok(cert_out) = Command::new("security")
            .args(["find-certificate", "-a", "-c", query, "-p"])
            .output()
        else {
            continue;
        };
        if !cert_out.status.success() {
            continue;
        }
        let pem_stream = String::from_utf8_lossy(&cert_out.stdout);
        let mut current = String::new();
        let mut in_cert = false;
        for line in pem_stream.lines() {
            if line.contains("BEGIN CERTIFICATE") {
                current.clear();
                in_cert = true;
            }
            if in_cert {
                current.push_str(line);
                current.push('\n');
            }
            if line.contains("END CERTIFICATE") && in_cert {
                in_cert = false;
                if let Ok(mut child) = Command::new("openssl")
                    .args(["x509", "-noout", "-subject", "-fingerprint", "-sha1"])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    if let Some(mut stdin) = child.stdin.take() {
                        use std::io::Write as _;
                        let _ = stdin.write_all(current.as_bytes());
                    }
                    if let Ok(x509) = child.wait_with_output()
                        && x509.status.success()
                    {
                        let text = String::from_utf8_lossy(&x509.stdout);
                        let hash_ok = parse_openssl_sha1_fingerprint(&text)
                            .is_some_and(|h| valid_hashes.contains(&h));
                        if hash_ok
                            && let Some(team) = parse_x509_ou_team_id(&text)
                            && !teams.contains(&team)
                        {
                            teams.push(team);
                        }
                    }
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
    let found = discover_keychain_team_ids();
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
        let transport_type = {
            let s = str_at(
                dev,
                &[
                    "/properties/connection/transportType",
                    "/connectionProperties/transportType",
                ],
            );
            (!s.is_empty()).then(|| s.to_owned())
        };
        let boot_state = {
            let s = str_at(dev, &["/properties/state/bootState"]);
            (!s.is_empty()).then(|| s.to_owned())
        };
        candidates.push(IosPhysicalDevice {
            identifier,
            udid,
            name,
            marketing_name,
            os_version,
            connection_state,
            pairing_state,
            transport_type,
            boot_state,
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
            d.is_actively_connected(),
            d.is_connected(),
            d.is_wired(),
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
    clip_url: Option<&str>,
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
    let mut env_map = serde_json::Map::new();
    if let Some(uri) = pair_uri {
        if uri.starts_with("nv://") {
            launch.args(["--payload-url", uri]);
        }
        env_map.insert("NV_PAIR_CONNECT".to_owned(), serde_json::Value::String(uri.to_owned()));
    }
    if let Some(url) = clip_url {
        env_map.insert("_XCAppClipURL".to_owned(), serde_json::Value::String(url.to_owned()));
    }
    if !env_map.is_empty() {
        let env_json = serde_json::Value::Object(env_map).to_string();
        launch.args(["--environment-variables", &env_json]);
    }
    launch.arg(bundle_id);
    if pair_uri.is_some() || !shell_args.is_empty() {
        launch.arg("--");
        if let Some(uri) = pair_uri {
            launch.args(["--pair-connect", uri]);
        }
        launch.args(shell_args);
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
    fn parses_valid_codesigning_hashes_and_x509_ou_team_ids() {
        let sample = r#"
  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Apple Development: Jane Doe (MEMBERID01)"
  2) FEDCBA9876543210FEDCBA9876543210FEDCBA98 "Apple Distribution: Acme Inc. (MEMBERID01)"
  3) 1111111111111111111111111111111111111111 "Developer ID Application: Ignored (ZZZZZZZZZZ)"
  4) 2222222222222222222222222222222222222222 "iPhone Developer: Second Team (MEMBERID02)"
     4 valid identities found
"#;
        assert_eq!(
            parse_valid_codesigning_hashes(sample),
            vec![
                "0123456789ABCDEF0123456789ABCDEF01234567",
                "FEDCBA9876543210FEDCBA9876543210FEDCBA98",
                "2222222222222222222222222222222222222222",
            ]
        );
        // OpenSSL 3 comma-separated subject (`OU=` is real team ID, not `CN=... (MEMBERID01)`)
        assert_eq!(
            parse_x509_ou_team_id(
                "subject=UID=XQ26H287D4, CN=Apple Development: Jane Doe (MEMBERID01), OU=A1B2C3D4E5, O=Jane Doe, C=US"
            )
            .as_deref(),
            Some("A1B2C3D4E5")
        );
        // LibreSSL slash-separated subject
        assert_eq!(
            parse_x509_ou_team_id(
                "subject=/UID=XQ26H287D4/CN=Apple Development: Jane Doe (MEMBERID01)/OU=9x8y7z6w5v/O=Jane Doe/C=US"
            )
            .as_deref(),
            Some("9X8Y7Z6W5V")
        );
        assert_eq!(
            parse_x509_ou_team_id(
                "subject=CN=Apple Development: Jane Doe (MEMBERID01), OU=A1B2C3D4E5\nsha1 Fingerprint=01:23:45:67:89:ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67\n"
            )
            .as_deref(),
            Some("A1B2C3D4E5")
        );
        assert_eq!(
            parse_openssl_sha1_fingerprint(
                "subject=OU=A1B2C3D4E5\nsha1 Fingerprint=01:23:45:67:89:ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67\n"
            )
            .as_deref(),
            Some("0123456789ABCDEF0123456789ABCDEF01234567")
        );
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

        // Xcode 27 CoreDevice reports wired/Wi-Fi `available (paired)` devices with an idle
        // on-demand tunnel as `connection.state = "disconnected"` + `transportType = "wired"`.
        let on_demand_tunnel_json = r#"{"result":{"devices":[
          {"identifier":"UUID-OFFLINE","properties":{"connection":{"pairingState":"paired","state":"unavailable"},"hardware":{"platform":"iOS","reality":"physical","marketingName":"iPhone 12 mini","udid":"UDID-12"},"state":{"name":"Old iPhone","developerModeStatus":{"disabled":{}}}}},
          {"identifier":"UUID-WIRED-IDLE","properties":{"connection":{"pairingState":"paired","state":"disconnected","transportType":"wired"},"hardware":{"platform":"iOS","reality":"physical","marketingName":"iPhone 15 Pro Max","udid":"UDID-15PM"},"software":{"osVersionNumber":{"stringValue":"27.2.1"}},"state":{"name":"Dev iPhone","bootState":"booted","developerModeStatus":{"enabled":{"mode":1}}}}}
        ]}}"#;
        let wired = select_physical_ios_device(on_demand_tunnel_json, None)
            .expect("paired wired device with idle CoreDevice tunnel is reachable");
        assert_eq!(wired.identifier, "UUID-WIRED-IDLE");
        assert!(wired.is_connected());
        assert!(wired.is_wired());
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
