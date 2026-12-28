//! `adb` device selection, APK install, and hardened `am start -W` launch verification for
//! `nv run -t android`.

use std::path::Path;
use std::process::Command;

use nativeview_cli::manifest::AndroidShell;

use super::bundle::run_checked;
use super::tools::{detect_adb, detect_android_sdk_root};

/// Android `am start -n` component name for `view` vs `compose`.
pub(crate) fn android_launch_component(app_id: &str, shell: AndroidShell) -> String {
    match shell {
        AndroidShell::Compose => format!("{app_id}/.MainActivity"),
        AndroidShell::View => format!("{app_id}/io.github.nativeview.android.NvMainActivity"),
    }
}

fn extract_port_from_authority(raw: &str) -> Option<u16> {
    let after_scheme = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let port_str = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split_once("]:")?.1
    } else {
        host_port.rsplit_once(':')?.1
    };
    let port = port_str.parse::<u16>().ok()?;
    (port > 0).then_some(port)
}

/// Extracts the pairing TCP/WS port from `pair_uri` (for `adb reverse tcp:<port> tcp:<port>`).
/// Supports canonical `nv://pair?host=...&wss=8092&...`, `nv://pair?host=127.0.0.1:8092`,
/// `nv://pair?endpoint=ws://127.0.0.1:8092`, and direct `ws://` / `wss://` endpoints.
pub(crate) fn extract_pair_ws_port(pair_uri: &str) -> Option<u16> {
    let trimmed = pair_uri.trim();
    if let Some((_, query)) = trimmed.split_once('?') {
        let mut wss_port = None;
        let mut ws_port = None;
        let mut endpoint_port = None;
        let mut host_port = None;
        for kv in query.split('&') {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            if k.eq_ignore_ascii_case("wss") {
                wss_port = v.parse::<u16>().ok().filter(|&p| p > 0);
            } else if k.eq_ignore_ascii_case("ws") {
                ws_port = v.parse::<u16>().ok().filter(|&p| p > 0);
            } else if k.eq_ignore_ascii_case("endpoint") {
                endpoint_port = extract_port_from_authority(v);
            } else if k.eq_ignore_ascii_case("host") {
                host_port = extract_port_from_authority(v);
            }
        }
        if let Some(p) = wss_port.or(ws_port).or(endpoint_port).or(host_port) {
            return Some(p);
        }
    }
    if trimmed.contains("://") {
        return extract_port_from_authority(trimmed);
    }
    None
}

/// Extracts the `token` query parameter from `pair_uri`, if present and non-empty.
pub(crate) fn extract_pair_token(pair_uri: &str) -> Option<String> {
    let (_, query) = pair_uri.trim().split_once('?')?;
    for kv in query.split('&') {
        let Some((k, v)) = kv.split_once('=') else {
            continue;
        };
        if k.eq_ignore_ascii_case("token") {
            let tok = v.trim();
            if !tok.is_empty() {
                return Some(tok.to_owned());
            }
        }
    }
    None
}

/// Single-quotes an argument for Android's remote `/system/bin/sh` (`adb shell` joins argv with spaces).
pub(crate) fn posix_shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

/// Builds the `adb` argument vector for `adb -s <serial> shell am start -W -n <component>` with
/// optional `--es pair_connect ...` / `--es pair_token ...` extras (POSIX-quoted for `adb shell`).
pub(crate) fn android_am_start_args(
    serial: &str,
    component: &str,
    pair_uri: Option<&str>,
    route: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        "-s".to_owned(),
        serial.to_owned(),
        "shell".to_owned(),
        "am".to_owned(),
        "start".to_owned(),
        "-W".to_owned(),
        "-n".to_owned(),
        component.to_owned(),
    ];
    if let Some(uri) = pair_uri.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--es".to_owned());
        args.push("pair_connect".to_owned());
        args.push(posix_shell_quote(uri));
        if let Some(tok) = extract_pair_token(uri) {
            args.push("--es".to_owned());
            args.push("pair_token".to_owned());
            args.push(posix_shell_quote(&tok));
        }
    }
    if let Some(r) = route.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--es".to_owned());
        args.push("route".to_owned());
        args.push(posix_shell_quote(r));
    }
    args
}

/// Parses `adb devices` output when `--device` is omitted:
/// - 1 online (`device`) device -> returns its serial
/// - >1 online devices -> errors listing all attached online serials
/// - 0 online devices -> errors mentioning any `unauthorized`/`offline` devices
pub(crate) fn parse_adb_devices_output(stdout: &str) -> Result<String, String> {
    let mut online: Vec<&str> = Vec::new();
    let mut other: Vec<(&str, &str)> = Vec::new();
    for line in stdout.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let mut cols = trimmed.split_whitespace();
        let (Some(serial), Some(state)) = (cols.next(), cols.next()) else {
            continue;
        };
        if state == "device" {
            online.push(serial);
        } else {
            other.push((serial, state));
        }
    }
    match online.len() {
        1 => Ok(online[0].to_owned()),
        n if n > 1 => Err(format!(
            "multiple online Android devices detected ({}); pass --device <SERIAL> to choose one",
            online.join(", ")
        )),
        _ => {
            if other.is_empty() {
                Err(
                    "no online Android device/emulator found via `adb devices`; start an emulator or pass --device <SERIAL>"
                        .to_owned(),
                )
            } else {
                let details: Vec<String> =
                    other.into_iter().map(|(s, st)| format!("{s} ({st})")).collect();
                Err(format!(
                    "no online Android device ready (found non-ready devices: {}); authorize/boot a device or pass --device <SERIAL>",
                    details.join(", ")
                ))
            }
        }
    }
}

/// Validates `adb shell am start -W` output (Android `am start` exits 0 even on launch errors).
pub(crate) fn validate_am_start_output(stdout: &str, stderr: &str) -> Result<(), String> {
    let combined = format!("{stdout}\n{stderr}");
    for line in combined.lines() {
        let trimmed = line.trim();
        if trimmed.contains("Error:") || trimmed.contains("Exception") {
            return Err(format!("`adb shell am start -W` reported an error: {trimmed}"));
        }
    }
    let has_ok = combined.lines().any(|l| {
        let t = l.trim();
        t.eq_ignore_ascii_case("status: ok") || t.eq_ignore_ascii_case("complete")
    });
    if !has_ok {
        let snippet = combined.trim();
        return Err(if snippet.is_empty() {
            "`adb shell am start -W` produced no launch confirmation (expected 'Status: ok' or 'Complete')".to_owned()
        } else {
            format!(
                "`adb shell am start -W` did not confirm launch ('Status: ok'/'Complete'): {snippet}"
            )
        });
    }
    Ok(())
}

fn select_online_adb_device(adb: &Path) -> Result<String, String> {
    let out = Command::new(adb)
        .arg("devices")
        .output()
        .map_err(|e| format!("failed to run `{} devices`: {e}", adb.display()))?;
    if !out.status.success() {
        return Err(format!("`{} devices` failed with {}", adb.display(), out.status));
    }
    parse_adb_devices_output(&String::from_utf8_lossy(&out.stdout))
}

/// Installs and launches a built Android APK via `adb`, forwarding optional `pair_uri` and `route`
/// intent extras.
pub(crate) fn run_android_apk(
    apk_path: &Path,
    app_id: &str,
    shell: AndroidShell,
    device_serial: Option<&str>,
    pair_uri: Option<&str>,
    route: Option<&str>,
) -> Result<(), String> {
    let sdk_root = detect_android_sdk_root().ok();
    let adb = detect_adb(sdk_root.as_deref())?;
    let serial = match device_serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_owned(),
        None => select_online_adb_device(&adb)?,
    };
    let component = android_launch_component(app_id, shell);

    println!("==> Installing {} onto {serial}...", apk_path.display());
    run_checked(
        Command::new(&adb).args(["-s", &serial, "install", "-r"]).arg(apk_path),
        "adb install -r",
    )?;
    if let Some(uri) = pair_uri.map(str::trim).filter(|s| !s.is_empty())
        && let Some(ws_port) = extract_pair_ws_port(uri)
    {
        let tcp = format!("tcp:{ws_port}");
        println!("==> Forwarding Android TCP port {ws_port} via `adb reverse` on {serial}...");
        run_checked(
            Command::new(&adb).args(["-s", &serial, "reverse", &tcp, &tcp]),
            "adb reverse",
        )?;
    }
    println!("==> Launching {component} on {serial}...");
    let am_args = android_am_start_args(&serial, &component, pair_uri, route);
    let out = Command::new(&adb)
        .args(&am_args)
        .output()
        .map_err(|e| format!("failed to run `adb shell am start`: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !stdout.is_empty() {
        print!("{stdout}");
    }
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    if !out.status.success() {
        return Err(format!("`adb shell am start` failed with {}", out.status));
    }
    validate_am_start_output(&stdout, &stderr)
}
