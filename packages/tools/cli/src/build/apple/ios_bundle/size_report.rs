//! Uncompressed bundle size accounting and App Clip limit reporting.

use std::fs;
use std::path::Path;

/// Recursively computes the uncompressed byte size of a bundle directory.
pub(crate) fn directory_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.is_dir() {
                total = total.saturating_add(directory_size_bytes(&p));
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn entry_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        directory_size_bytes(path)
    } else if meta.is_file() {
        meta.len()
    } else {
        0
    }
}

fn collect_app_clip_components(bundle_dir: &Path) -> Vec<(String, u64)> {
    let mut components = Vec::new();
    let Ok(entries) = fs::read_dir(bundle_dir) else {
        return components;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() && name == "Frameworks" {
            if let Ok(fw_entries) = fs::read_dir(&path) {
                for fw in fw_entries.flatten() {
                    let fw_name = fw.file_name().to_string_lossy().into_owned();
                    let sz = entry_size_bytes(&fw.path());
                    components.push((format!("Frameworks/{fw_name}"), sz));
                }
            }
        } else {
            components.push((name, entry_size_bytes(&path)));
        }
    }
    components.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    components
}

/// Formats a deterministic per-component uncompressed size report for an App Clip bundle against
/// Apple's 15 MB (physical/NFC/QR) and 50 MB (digital) limits.
pub(crate) fn format_app_clip_size_report(bundle_dir: &Path) -> String {
    const PHYSICAL_LIMIT: u64 = 15 * 1024 * 1024;
    const DIGITAL_LIMIT: u64 = 50 * 1024 * 1024;
    const MAX_SHOWN: usize = 8;

    let components = collect_app_clip_components(bundle_dir);
    let bytes: u64 = components.iter().map(|(_, sz)| *sz).fold(0u64, u64::saturating_add);
    let mb = bytes as f64 / (1024.0 * 1024.0);

    let mut out = if bytes > DIGITAL_LIMIT {
        format!(
            "warning: App Clip bundle '{}' is {mb:.2} MB uncompressed (exceeds Apple's 50 MB digital limit and 15 MB physical/QR/NFC limit).",
            bundle_dir.display()
        )
    } else if bytes > PHYSICAL_LIMIT {
        format!(
            "note: App Clip bundle '{}' is {mb:.2} MB uncompressed (within Apple's 50 MB digital limit, exceeds 15 MB physical/QR/NFC limit).",
            bundle_dir.display()
        )
    } else {
        format!(
            "==> App Clip uncompressed size: {mb:.2} MB (within Apple's 15 MB physical/QR/NFC limit)"
        )
    };

    if !components.is_empty() {
        out.push_str("\n  breakdown:");
        let shown = components.len().min(MAX_SHOWN);
        for (name, sz) in &components[..shown] {
            let item_mb = *sz as f64 / (1024.0 * 1024.0);
            let pct = if bytes > 0 { (*sz as f64 / bytes as f64) * 100.0 } else { 0.0 };
            out.push_str(&format!("\n    {name:<34} {item_mb:>6.2} MB ({pct:>5.1}%)"));
        }
        if components.len() > MAX_SHOWN {
            let rem = &components[MAX_SHOWN..];
            let rem_bytes: u64 = rem.iter().map(|(_, sz)| *sz).fold(0u64, u64::saturating_add);
            let rem_mb = rem_bytes as f64 / (1024.0 * 1024.0);
            let rem_pct = if bytes > 0 { (rem_bytes as f64 / bytes as f64) * 100.0 } else { 0.0 };
            let label = format!("other ({} items)", rem.len());
            out.push_str(&format!("\n    {label:<34} {rem_mb:>6.2} MB ({rem_pct:>5.1}%)"));
        }
    }
    out
}

/// Reports the uncompressed App Clip bundle size and per-component breakdown against Apple's
/// 15 MB (physical/NFC/QR) and 50 MB (digital) limits.
pub(crate) fn report_app_clip_size(bundle_dir: &Path) {
    println!("{}", format_app_clip_size_report(bundle_dir));
}
