//! `xcrun simctl` device discovery, Simulator/DeviceHub GUI resolution, and app launcher.

use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_abi::contains_ignore_ascii_case;

use super::super::macos_bundle::run_checked;

/// Resolved iOS Simulator device entry parsed from `xcrun simctl list devices available -j`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimDevice {
    pub udid: String,
    pub name: String,
    pub state: String,
    pub runtime: String,
}

/// GUI launcher strategy preserving Xcode 27 `Simulator.app` -> `DeviceHub.app` fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SimulatorGuiApp {
    SimulatorApp(PathBuf),
    DeviceHubApp(PathBuf),
    OpenByName,
}

fn parse_ios_runtime_version(runtime: &str) -> (u32, u32, u32) {
    let Some(pos) = runtime.find("iOS-") else {
        return (0, 0, 0);
    };
    let mut nums = runtime[pos + 4..]
        .split('-')
        .take_while(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|seg| seg.parse::<u32>().ok());
    (nums.next().unwrap_or(0), nums.next().unwrap_or(0), nums.next().unwrap_or(0))
}

/// Parses `xcrun simctl list devices available -j` JSON and picks a target iOS Simulator device.
///
/// Precedence:
/// - With `query`: exact UDID or name match, then ASCII case-insensitive substring on name; among
///   matches, prefers `Booted` then newest numeric iOS runtime.
/// - Without `query`: newest `Booted` iPhone -> newest `Booted` iOS device (e.g. iPad) ->
///   newest available iPhone -> newest available iOS device.
pub(crate) fn select_simulator_device(
    devices_json: &str,
    query: Option<&str>,
) -> Result<SimDevice, String> {
    let parsed: serde_json::Value = serde_json::from_str(devices_json)
        .map_err(|e| format!("failed to parse `xcrun simctl list` JSON: {e}"))?;
    let map = parsed
        .get("devices")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "`xcrun simctl list` JSON missing `devices` map".to_owned())?;

    let mut candidates: Vec<SimDevice> = Vec::new();
    for (runtime, list) in map {
        if !runtime.contains("iOS") {
            continue;
        }
        let Some(arr) = list.as_array() else {
            continue;
        };
        for dev in arr {
            if !dev.get("isAvailable").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                continue;
            }
            let Some(udid) = dev.get("udid").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(name) = dev.get("name").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let state = dev
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Shutdown");
            candidates.push(SimDevice {
                udid: udid.to_owned(),
                name: name.to_owned(),
                state: state.to_owned(),
                runtime: runtime.clone(),
            });
        }
    }

    if candidates.is_empty() {
        return Err("no available iOS Simulator devices found (check Xcode Simulator runtimes)".to_owned());
    }
    candidates.sort_by(|a, b| {
        parse_ios_runtime_version(&a.runtime)
            .cmp(&parse_ios_runtime_version(&b.runtime))
            .then_with(|| a.runtime.cmp(&b.runtime))
            .then_with(|| a.name.cmp(&b.name))
    });

    if let Some(raw) = query.map(str::trim).filter(|s| !s.is_empty()) {
        let exact: Vec<&SimDevice> =
            candidates.iter().filter(|d| d.udid == raw || d.name == raw).collect();
        let matches: Vec<&SimDevice> = if !exact.is_empty() {
            exact
        } else {
            candidates.iter().filter(|d| contains_ignore_ascii_case(&d.name, raw)).collect()
        };
        if let Some(booted) = matches.iter().rev().find(|d| d.state == "Booted") {
            return Ok((*booted).clone());
        }
        if let Some(newest) = matches.last() {
            return Ok((*newest).clone());
        }
        return Err(format!("no available iOS Simulator matching '{raw}'"));
    }

    if let Some(booted_iphone) =
        candidates.iter().rev().find(|d| d.state == "Booted" && d.name.contains("iPhone"))
    {
        return Ok(booted_iphone.clone());
    }
    if let Some(booted_any) = candidates.iter().rev().find(|d| d.state == "Booted") {
        return Ok(booted_any.clone());
    }
    if let Some(newest_iphone) = candidates.iter().rev().find(|d| d.name.contains("iPhone")) {
        return Ok(newest_iphone.clone());
    }
    Ok(candidates[candidates.len() - 1].clone())
}

/// Resolves the Simulator GUI app path, preserving the Xcode 27 `Simulator.app` -> `DeviceHub.app`
/// fallback documented in `docs/UPSTREAM.md`.
pub(crate) fn resolve_simulator_gui_app(dev_dir: Option<&Path>) -> SimulatorGuiApp {
    if let Some(dir) = dev_dir {
        let sim_app = dir.join("Applications").join("Simulator.app");
        if sim_app.is_dir() {
            return SimulatorGuiApp::SimulatorApp(sim_app);
        }
        if let Some(parent) = dir.parent() {
            let hub_app = parent.join("Applications").join("DeviceHub.app");
            if hub_app.is_dir() {
                return SimulatorGuiApp::DeviceHubApp(hub_app);
            }
        }
    }
    SimulatorGuiApp::OpenByName
}

/// Resolves an iOS Simulator device, boots it, optionally opens Simulator/DeviceHub GUI,
/// installs the `.app` bundle, and launches it via `xcrun simctl`.
pub(crate) fn launch_ios_sim_app(
    app_bundle: &Path,
    bundle_id: &str,
    device_query: Option<&str>,
    headless: bool,
    pair_uri: Option<&str>,
    clip_url: Option<&str>,
    shell_args: &[String],
) -> Result<(), String> {
    let list_out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "-j"])
        .output()
        .map_err(|e| format!("failed to run `xcrun simctl list`: {e}"))?;
    if !list_out.status.success() {
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        return Err(format!("`xcrun simctl list` failed: {}", stderr.trim()));
    }
    let json = String::from_utf8_lossy(&list_out.stdout);
    let device = select_simulator_device(&json, device_query)?;
    println!("==> Simulator: {} ({}, state={})", device.name, device.udid, device.state);

    if device.state == "Shutdown" {
        run_checked("xcrun", &["simctl".to_owned(), "boot".to_owned(), device.udid.clone()])?;
    }
    run_checked(
        "xcrun",
        &["simctl".to_owned(), "bootstatus".to_owned(), device.udid.clone(), "-b".to_owned()],
    )?;

    if !headless {
        let dev_dir = Command::new("xcode-select")
            .arg("-p")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
        match resolve_simulator_gui_app(dev_dir.as_deref()) {
            SimulatorGuiApp::SimulatorApp(path) => {
                let _ = Command::new("open")
                    .arg(&path)
                    .args(["--args", "-CurrentDeviceUDID", &device.udid])
                    .status();
            }
            SimulatorGuiApp::DeviceHubApp(path) => {
                let _ = Command::new("open").arg(&path).status();
            }
            SimulatorGuiApp::OpenByName => {
                let ok = Command::new("open")
                    .args(["-a", "Simulator", "--args", "-CurrentDeviceUDID", &device.udid])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !ok {
                    println!(
                        "note: Simulator GUI app not found; continuing install/launch on booted device {}",
                        device.udid
                    );
                }
            }
        }
    }

    let _ = Command::new("xcrun")
        .args(["simctl", "terminate", &device.udid, bundle_id])
        .output();
    println!("==> Installing {}...", app_bundle.display());
    run_checked(
        "xcrun",
        &[
            "simctl".to_owned(),
            "install".to_owned(),
            device.udid.clone(),
            app_bundle.display().to_string(),
        ],
    )?;

    println!("==> Launching {bundle_id} on {}...", device.name);
    let mut launch = Command::new("xcrun");
    launch.args(["simctl", "launch", &device.udid, bundle_id]).args(shell_args);
    if let Some(uri) = pair_uri {
        launch.env("SIMCTL_CHILD_NV_PAIR_CONNECT", uri);
    }
    if let Some(url) = clip_url {
        launch.env("SIMCTL_CHILD__XCAppClipURL", url);
    }
    let status = launch
        .status()
        .map_err(|e| format!("failed to run `xcrun simctl launch`: {e}"))?;
    if !status.success() {
        return Err(format!("`xcrun simctl launch` failed with {status}"));
    }
    Ok(())
}
