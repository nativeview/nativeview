//! Instant Companion Shell launching (`nv dev --companion`, `--companion-target`, and `[c]` TTY
//! shortcut), strict `nv://pair?...` URI validation, and optional LAN mDNS discovery wiring.

pub(crate) mod mdns;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_wire::{NvWireUri, parse_wire_uri};

use crate::build::android::run::posix_shell_quote;
use crate::build::android::tools::{detect_adb, detect_android_sdk_root};
use crate::cargo_env::AppContext;

use super::launch::DevLaunchContext;
use super::session::discover_live_session;
use super::shutdown::DevShutdownCoordinator;
use super::tty::DevLogSink;
use super::{
    DEFAULT_DEV_HOST, DEFAULT_DEV_PORT, DEFAULT_DEV_WEB_PORT, DEFAULT_PAIR_UDP_PORT,
    DEFAULT_PAIR_WS_PORT, DevOptions,
};

const MAX_COMPANION_URI_BYTES: usize = 2048;

/// Platform target for launching an already-installed Native View Companion Shell via `nv://pair`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompanionTarget {
    Macos,
    IosSim,
    Android,
    Windows,
    Linux,
}

impl CompanionTarget {
    /// Parses `--companion-target <macos|ios-sim|android|windows|linux>`.
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("macos")
            || s.eq_ignore_ascii_case("mac")
            || s.eq_ignore_ascii_case("darwin")
        {
            Ok(Self::Macos)
        } else if s.eq_ignore_ascii_case("ios-sim")
            || s.eq_ignore_ascii_case("sim")
            || s.eq_ignore_ascii_case("simulator")
        {
            Ok(Self::IosSim)
        } else if s.eq_ignore_ascii_case("android") {
            Ok(Self::Android)
        } else if s.eq_ignore_ascii_case("windows") || s.eq_ignore_ascii_case("win") {
            Ok(Self::Windows)
        } else if s.eq_ignore_ascii_case("linux") {
            Ok(Self::Linux)
        } else {
            Err(format!(
                "unknown `--companion-target` '{raw}' (expected one of: macos, ios-sim, android, windows, linux)"
            ))
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::IosSim => "ios-sim",
            Self::Android => "android",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Macos => "macOS Companion",
            Self::IosSim => "iOS Simulator Companion",
            Self::Android => "Android Companion",
            Self::Windows => "Windows Companion",
            Self::Linux => "Linux Companion",
        }
    }

    /// Resolves the default Companion Shell target for `host_os` (`std::env::consts::OS`).
    pub(crate) fn default_for_os(host_os: &str) -> Result<Self, String> {
        match host_os {
            "macos" => Ok(Self::Macos),
            "windows" => Ok(Self::Windows),
            "linux" => Ok(Self::Linux),
            other => Err(format!(
                "unsupported host OS '{other}' for default Companion Shell launch (pass `--companion-target`)"
            )),
        }
    }

    /// Validates that `self` can be invoked from `host_os`.
    pub(crate) fn validate_for_host_os(self, host_os: &str) -> Result<(), String> {
        match self {
            Self::Macos | Self::IosSim if host_os != "macos" => Err(format!(
                "`--companion-target {}` requires macOS (current host OS: '{host_os}')",
                self.as_str()
            )),
            Self::Windows if host_os != "windows" => Err(format!(
                "`--companion-target windows` requires Windows (current host OS: '{host_os}')"
            )),
            Self::Linux if host_os != "linux" => Err(format!(
                "`--companion-target linux` requires Linux (current host OS: '{host_os}')"
            )),
            Self::Macos | Self::IosSim | Self::Android | Self::Windows | Self::Linux => Ok(()),
        }
    }
}

/// Deterministic OS launcher command specification (explicit program + argv, zero shell interpolation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompanionLaunchCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// Strictly validates a live `nv://pair?...` URI before passing it to an OS deep-link launcher.
///
/// Rejects non-`nv://pair?` schemes, ASCII control characters, whitespace, quotes, shell
/// metacharacters, any percent-encoded control byte (`0x00..=0x1F`, `0x7F`), malformed
/// percent-encoding (e.g. `%CD%`), overly long URIs, and URIs missing required `host` / port
/// parameters.
pub(crate) fn validate_companion_pair_uri(uri: &str) -> Result<NvWireUri, String> {
    if uri.is_empty() {
        return Err("companion pair URI is empty".to_owned());
    }
    if uri.len() > MAX_COMPANION_URI_BYTES {
        return Err(format!(
            "companion pair URI exceeds maximum length of {MAX_COMPANION_URI_BYTES} bytes"
        ));
    }
    if !uri.starts_with("nv://pair?") {
        return Err(format!(
            "companion launch requires an `nv://pair?...` URI (got '{}')",
            redact_pair_uri_secrets(uri)
        ));
    }
    for b in uri.bytes() {
        if b < 0x20 || b == 0x7F {
            return Err("companion pair URI contains forbidden ASCII control character".to_owned());
        }
        let allowed = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b':' | b'/' | b'?' | b'&' | b'=' | b'[' | b']' | b'%' | b'+'
            );
        if !allowed {
            return Err(format!(
                "companion pair URI contains disallowed character '{}'",
                b as char
            ));
        }
    }
    let bytes = uri.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%' {
            if i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit()
            {
                return Err("companion pair URI contains malformed percent-encoding".to_owned());
            }
            let hex = &uri[i + 1..i + 3];
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| "companion pair URI contains malformed percent-encoding".to_owned())?;
            if val < 0x20 || val == 0x7F {
                return Err(
                    "companion pair URI contains percent-encoded control character".to_owned(),
                );
            }
        }
    }
    parse_wire_uri(uri).map_err(|e| format!("invalid companion `nv://pair` URI: {e}"))
}

/// Validates a `--device` selector (iOS Simulator name/UDID or Android `adb` serial).
///
/// Allows ASCII spaces inside iOS Simulator device names (e.g. `"iPhone 16 Pro"`), while rejecting
/// empty/whitespace-only selectors, leading `-` option injection, quotes, control characters, and
/// shell metacharacters.
pub(crate) fn validate_device_selector(raw: &str) -> Result<&str, String> {
    if raw.trim().is_empty() {
        return Err("companion device selector must not be empty".to_owned());
    }
    if raw.starts_with('-') || raw.trim_start().starts_with('-') {
        return Err(format!(
            "companion device selector '{raw}' must not start with '-'"
        ));
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b' '))
    {
        return Err(format!(
            "companion device selector '{raw}' contains disallowed characters"
        ));
    }
    Ok(raw)
}

/// Builds the deterministic OS command + explicit argv for opening `uri` in the Companion Shell.
pub(crate) fn build_companion_launch_command(
    target: CompanionTarget,
    uri: &str,
    device: Option<&str>,
) -> Result<CompanionLaunchCommand, String> {
    validate_companion_pair_uri(uri)?;
    let validated_device = match device {
        Some(raw) => Some(validate_device_selector(raw)?),
        None => None,
    };

    let cmd = match target {
        CompanionTarget::Macos => CompanionLaunchCommand {
            program: "open".to_owned(),
            args: vec![uri.to_owned()],
        },
        CompanionTarget::IosSim => CompanionLaunchCommand {
            program: "xcrun".to_owned(),
            args: vec![
                "simctl".to_owned(),
                "openurl".to_owned(),
                validated_device.unwrap_or("booted").to_owned(),
                uri.to_owned(),
            ],
        },
        CompanionTarget::Android => {
            // `adb shell` joins argv with spaces and evaluates via Android's `/system/bin/sh`, so
            // POSIX single-quoting prevents `&` query separators in `nv://pair?...` from splitting.
            let mut args = Vec::with_capacity(10);
            if let Some(serial) = validated_device {
                args.push("-s".to_owned());
                args.push(serial.to_owned());
            }
            args.extend([
                "shell".to_owned(),
                "am".to_owned(),
                "start".to_owned(),
                "-a".to_owned(),
                "android.intent.action.VIEW".to_owned(),
                "-d".to_owned(),
                posix_shell_quote(uri),
            ]);
            CompanionLaunchCommand {
                program: "adb".to_owned(),
                args,
            }
        }
        CompanionTarget::Windows => CompanionLaunchCommand {
            // Invoke `rundll32.exe url.dll,FileProtocolHandler <uri>` directly so `cmd.exe` is
            // never spawned (zero shell parsing or `%VAR%` environment expansion).
            program: "rundll32.exe".to_owned(),
            args: vec!["url.dll,FileProtocolHandler".to_owned(), uri.to_owned()],
        },
        CompanionTarget::Linux => CompanionLaunchCommand {
            program: "xdg-open".to_owned(),
            args: vec![uri.to_owned()],
        },
    };
    Ok(cmd)
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host.trim(), "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

/// Redacts `token=<secret>` query values so error messages never leak pairing tokens.
pub(crate) fn redact_pair_uri_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find("token=") {
        let prefix_end = idx + "token=".len();
        out.push_str(&rest[..prefix_end]);
        let after = &rest[prefix_end..];
        let val_end = after
            .find(|c: char| {
                c == '&' || c.is_whitespace() || matches!(c, '\'' | '"' | '}' | ')' | ']')
            })
            .unwrap_or(after.len());
        out.push_str("<redacted>");
        rest = &after[val_end..];
    }
    out.push_str(rest);
    out
}

fn format_process_failure(label: &str, status: std::process::ExitStatus, stderr: &str) -> String {
    let detail = redact_pair_uri_secrets(stderr.trim());
    if detail.is_empty() {
        format!("{label} exited with {status}")
    } else {
        format!("{label} exited with {status}: {detail}")
    }
}

/// Inspects `adb shell am start` output for Activity Manager failures while skipping `Starting:`
/// echo lines (which contain the `nv://pair` URI) and redacting any embedded `token=...` secrets.
pub(crate) fn check_android_am_start_output(stdout: &str, stderr: &str) -> Result<(), String> {
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        if trimmed.starts_with("Starting:") {
            continue;
        }
        if trimmed.starts_with("Error:") || trimmed.starts_with("Exception") {
            return Err(format!(
                "`adb shell am start` failed to open Companion Shell: {}",
                redact_pair_uri_secrets(trimmed)
            ));
        }
    }
    Ok(())
}

/// Launches the installed Companion Shell for `target` with the validated `nv://pair?...` URI.
pub(crate) fn launch_companion_uri(
    target: CompanionTarget,
    uri: &str,
    device: Option<&str>,
) -> Result<(), String> {
    target.validate_for_host_os(std::env::consts::OS)?;
    let parsed = validate_companion_pair_uri(uri)?;
    let spec = build_companion_launch_command(target, uri, device)?;

    if target == CompanionTarget::Android {
        let sdk_root = detect_android_sdk_root().ok();
        let adb_bin = detect_adb(sdk_root.as_deref())
            .unwrap_or_else(|_| std::path::PathBuf::from(&spec.program));
        if is_loopback_host(&parsed.host)
            && let Some(ws_port) = parsed.wss_port.filter(|&p| p > 0)
        {
            let tcp = format!("tcp:{ws_port}");
            let mut rev = Command::new(&adb_bin);
            if let Some(serial) = device.and_then(|d| validate_device_selector(d).ok()) {
                rev.args(["-s", serial]);
            }
            let _ = rev.args(["reverse", &tcp, &tcp]).output();
        }
        let out = Command::new(&adb_bin)
            .args(&spec.args)
            .output()
            .map_err(|e| {
                format!(
                    "failed to run `{}` for Android Companion: {e}",
                    adb_bin.display()
                )
            })?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            return Err(format_process_failure(
                "`adb shell am start`",
                out.status,
                &stderr,
            ));
        }
        return check_android_am_start_output(&stdout, &stderr);
    }

    let out = Command::new(&spec.program)
        .args(&spec.args)
        .output()
        .map_err(|e| {
            format!(
                "failed to launch {} via `{}`: {e}",
                target.label(),
                spec.program
            )
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format_process_failure(
            &format!("{} (`{}`)", target.label(), spec.program),
            out.status,
            &stderr,
        ));
    }
    Ok(())
}

/// Resolves the active [`CompanionTarget`] for a session (explicit `--companion-target` or host OS default).
pub(crate) fn resolve_active_companion_target(
    configured: Option<CompanionTarget>,
    host_os: &str,
) -> Result<CompanionTarget, String> {
    let target = match configured {
        Some(t) => t,
        None => CompanionTarget::default_for_os(host_os)?,
    };
    target.validate_for_host_os(host_os)?;
    Ok(target)
}

/// Parses and validates `--companion` / `--companion-target` flags for `host_os`.
pub(crate) fn resolve_cli_companion_target(
    companion: bool,
    companion_target: Option<&str>,
    host_os: &str,
) -> Result<Option<CompanionTarget>, String> {
    let target = match companion_target {
        Some(raw) => Some(CompanionTarget::parse(raw)?),
        None if companion => Some(CompanionTarget::default_for_os(host_os)?),
        None => None,
    };
    if let Some(ct) = target {
        ct.validate_for_host_os(host_os)?;
    }
    Ok(target)
}

/// Launches the Companion Shell against the active in-process `nv dev` pairing session.
pub(crate) fn launch_companion_for_session(
    ctx: &DevLaunchContext,
) -> Result<CompanionTarget, String> {
    let target = resolve_active_companion_target(ctx.companion_target, std::env::consts::OS)?;
    let info = ctx
        .session_info
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let uri = info.pair_uri.or(info.pair_lan_uri).ok_or_else(|| {
        "pairing server is not running (restart `nv dev` without `--no-pair` or wait for initial build)"
            .to_owned()
    })?;
    launch_companion_uri(target, &uri, ctx.device.as_deref())?;
    Ok(target)
}

/// Returns `true` only when `opts` requests a pure `--companion` launch with no conflicting
/// daemon-startup flags (`--target`, `--skia`, `--shell`, `--web`, `--no-web`, `--pair-token`,
/// `--auto-ports`, `--host`, explicit port flags, `--watch`, or `--no-mdns`), allowing safe reuse
/// of an already-running paired `nv dev` daemon for this package.
pub(crate) fn can_reuse_running_daemon_for_companion(opts: &DevOptions) -> bool {
    opts.target.is_none()
        && !opts.skia
        && opts.shell.is_none()
        && !opts.web
        && !opts.no_web
        && opts.pair_token.is_none()
        && !opts.auto_ports
        && opts.host == DEFAULT_DEV_HOST
        && opts.port == DEFAULT_DEV_PORT
        && opts.web_port == DEFAULT_DEV_WEB_PORT
        && opts.pair_udp_port == DEFAULT_PAIR_UDP_PORT
        && opts.pair_ws_port == DEFAULT_PAIR_WS_PORT
        && opts.watch.is_empty()
        && !opts.no_mdns
}

/// Auto-launches the configured Companion Shell once after the live pairing server starts.
pub(crate) fn auto_launch_companion_once(
    target: Option<CompanionTarget>,
    launched: &AtomicBool,
    uri: &str,
    device: Option<&str>,
    log: &DevLogSink,
) {
    if let Some(ct) = target
        && !launched.swap(true, Ordering::AcqRel)
    {
        log.info(&format!("==> Launching {}...", ct.label()));
        if let Err(err) = launch_companion_uri(ct, uri, device) {
            log.error(&format!("[dev] failed to launch {}: {err}", ct.label()));
            log.info("[dev] daemon remains running — press [c] to retry or scan the QR code.");
        }
    }
}

/// If a live paired `nv dev` session is already running for `(session_root, app.package_name)`,
/// reuses it to open the Companion Shell immediately without spawning a duplicate daemon.
pub(crate) fn try_reuse_running_session_for_companion(
    target: CompanionTarget,
    app: &AppContext,
    session_root: &Path,
    device: Option<&str>,
) -> Option<Result<(), String>> {
    let session =
        discover_live_session(&app.target_directory, session_root, Some(&app.package_name)).ok()?;
    let uri = session.pair_uri.or(session.pair_lan_uri)?;
    println!(
        "==> Reusing live `nv dev` session for '{}' (pid {}) -> launching {}...",
        session.package,
        session.pid,
        target.label(),
    );
    Some(launch_companion_uri(target, &uri, device))
}

/// Starts optional LAN mDNS advertisement (`_nativeview-dev._udp.local`) when enabled and a LAN
/// host address is available.
pub(crate) fn maybe_start_dev_mdns(
    package_name: &str,
    lan_host: Option<&str>,
    quic_port: u16,
    wss_port: u16,
    no_mdns: bool,
    log: &DevLogSink,
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
) -> Option<mdns::MdnsAdvertisementGuard> {
    if no_mdns {
        return None;
    }
    let host = lan_host?;
    let record = match mdns::MdnsServiceRecord::new(package_name, host, quic_port, wss_port) {
        Ok(rec) => rec,
        Err(err) => {
            log.info(&format!(
                "[mdns] skipping LAN discovery advertisement: {err}"
            ));
            return None;
        }
    };
    mdns::start_mdns_advertisement(&record, log, shutdown)
}

#[cfg(test)]
mod tests;
