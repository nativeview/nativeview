//! Build-time `--demos-dir` staging for `nativeview-docs-site build`.
//!
//! Copies `<demos-dir>/<demo-id>/<platform>-<theme>.{webp,png}` captures into
//! `<out>/assets/docs/demos/<demo-id>/`, reads natural pixel dimensions from PNG/WebP headers,
//! writes `<out>/assets/docs/demos/manifest.json`, and returns the resulting [`DemoManifest`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_docs::{DEMOS_ASSET_PREFIX, DemoCaptureEntry, DemoManifest, DemoPlatform};

/// Relative path under `<out>` where demo assets and `manifest.json` are staged.
const DEMOS_OUT_REL: &str = "assets/docs/demos";

/// File name of the generated demo capture manifest inside `<out>/assets/docs/demos/`.
pub(crate) const DEMOS_MANIFEST_FILE_NAME: &str = "manifest.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureTheme {
    Dark,
    Light,
}

#[derive(Debug, Clone)]
struct DiscoveredCapture {
    src_path: PathBuf,
    ext: &'static str,
    width: u32,
    height: u32,
}

#[derive(Default)]
struct PlatformSlot {
    dark: Option<DiscoveredCapture>,
    light: Option<DiscoveredCapture>,
}

/// Stage captured OS screenshots from `demos_dir` (when provided and present on disk) into
/// `<out>/assets/docs/demos/` and emit `<out>/assets/docs/demos/manifest.json`.
pub(crate) fn stage_demos(
    demos_dir: Option<&Path>,
    out_dir: &Path,
) -> Result<(DemoManifest, usize), String> {
    let Some(src_root) = demos_dir else {
        return Ok((DemoManifest::new(), 0));
    };
    if !src_root.is_dir() {
        return Ok((DemoManifest::new(), 0));
    }

    let mut demo_dirs = Vec::new();
    let entries = fs::read_dir(src_root)
        .map_err(|e| format!("failed to read demos dir {}: {e}", src_root.display()))?;
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("failed to read entry in {}: {e}", src_root.display()))?;
        let path = entry.path();
        if path.is_dir()
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && is_safe_segment(name)
        {
            demo_dirs.push((name.to_owned(), path));
        }
    }
    demo_dirs.sort_by(|a, b| a.0.cmp(&b.0));

    let out_demos_root = out_dir.join(DEMOS_OUT_REL);
    let mut manifest = DemoManifest::new();
    let mut copied_files = 0usize;

    for (demo_id, demo_path) in demo_dirs {
        let mut by_platform: BTreeMap<DemoPlatform, PlatformSlot> = BTreeMap::new();
        let files = fs::read_dir(&demo_path)
            .map_err(|e| format!("failed to read {}: {e}", demo_path.display()))?;
        for file_entry in files {
            let file_entry = file_entry
                .map_err(|e| format!("failed to read entry in {}: {e}", demo_path.display()))?;
            let path = file_entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some((platform, theme, ext)) = parse_capture_filename(file_name) else {
                continue;
            };
            let (width, height) = probe_image_dimensions(&path).unwrap_or((0, 0));
            let candidate = DiscoveredCapture {
                src_path: path,
                ext,
                width,
                height,
            };
            let slot = by_platform.entry(platform).or_default();
            let target = match theme {
                CaptureTheme::Dark => &mut slot.dark,
                CaptureTheme::Light => &mut slot.light,
            };
            // Prefer WebP over PNG when both exist for the same (platform, theme).
            let should_replace = match target {
                None => true,
                Some(prev) => prev.ext != "webp" && candidate.ext == "webp",
            };
            if should_replace {
                *target = Some(candidate);
            }
        }

        if by_platform.is_empty() {
            continue;
        }

        let dst_demo_dir = out_demos_root.join(&demo_id);
        fs::create_dir_all(&dst_demo_dir)
            .map_err(|e| format!("failed to create {}: {e}", dst_demo_dir.display()))?;

        let mut capture_entries = Vec::with_capacity(by_platform.len());
        for (platform, slot) in by_platform {
            let slug = platform.slug();
            let mut dark_href = None;
            let mut light_href = None;
            let mut width = 0u32;
            let mut height = 0u32;

            if let Some(dark) = slot.dark {
                let name = format!("{slug}-dark.{}", dark.ext);
                let dst = dst_demo_dir.join(&name);
                fs::copy(&dark.src_path, &dst).map_err(|e| {
                    format!(
                        "failed to copy {} -> {}: {e}",
                        dark.src_path.display(),
                        dst.display()
                    )
                })?;
                copied_files += 1;
                dark_href = Some(format!("{DEMOS_ASSET_PREFIX}/{demo_id}/{name}"));
                if dark.width > 0 && dark.height > 0 {
                    width = dark.width;
                    height = dark.height;
                }
            }
            if let Some(light) = slot.light {
                let name = format!("{slug}-light.{}", light.ext);
                let dst = dst_demo_dir.join(&name);
                fs::copy(&light.src_path, &dst).map_err(|e| {
                    format!(
                        "failed to copy {} -> {}: {e}",
                        light.src_path.display(),
                        dst.display()
                    )
                })?;
                copied_files += 1;
                light_href = Some(format!("{DEMOS_ASSET_PREFIX}/{demo_id}/{name}"));
                if width == 0 && light.width > 0 && light.height > 0 {
                    width = light.width;
                    height = light.height;
                }
            }
            capture_entries.push(DemoCaptureEntry {
                platform,
                dark: dark_href,
                light: light_href,
                width,
                height,
            });
        }
        manifest.insert(demo_id, capture_entries);
    }

    if !manifest.is_empty() {
        fs::create_dir_all(&out_demos_root)
            .map_err(|e| format!("failed to create {}: {e}", out_demos_root.display()))?;
        let manifest_path = out_demos_root.join(DEMOS_MANIFEST_FILE_NAME);
        fs::write(&manifest_path, manifest.to_json())
            .map_err(|e| format!("failed to write {}: {e}", manifest_path.display()))?;
    }

    Ok((manifest, copied_files))
}

fn is_safe_segment(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn parse_capture_filename(name: &str) -> Option<(DemoPlatform, CaptureTheme, &'static str)> {
    let (stem, ext_raw) = name.rsplit_once('.')?;
    let ext = if ext_raw.eq_ignore_ascii_case("webp") {
        "webp"
    } else if ext_raw.eq_ignore_ascii_case("png") {
        "png"
    } else {
        return None;
    };
    let (platform_raw, theme_raw) = stem.rsplit_once('-')?;
    let theme = if theme_raw.eq_ignore_ascii_case("dark") {
        CaptureTheme::Dark
    } else if theme_raw.eq_ignore_ascii_case("light") {
        CaptureTheme::Light
    } else {
        return None;
    };
    let platform = DemoPlatform::parse(platform_raw)?;
    Some((platform, theme, ext))
}

fn probe_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let bytes = fs::read(path).ok()?;
    probe_png_dimensions(&bytes).or_else(|| probe_webp_dimensions(&bytes))
}

fn probe_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((w, h))
}

fn probe_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        // Extended WebP (VP8X): 24-bit (width - 1) at 24..27, (height - 1) at 27..30.
        b"VP8X" => {
            let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
            let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
            Some((w, h))
        }
        // Lossless WebP (VP8L): signature 0x2f at byte 20, packed 14-bit (w - 1) and (h - 1) in 21..25.
        b"VP8L" if bytes[20] == 0x2f => {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            Some((w, h))
        }
        // Lossy WebP (VP8 ): keyframe start code 9d 01 2a at bytes 23..26, 14-bit w/h at 26..30.
        b"VP8 " if bytes[23..26] == [0x9d, 0x01, 0x2a] => {
            let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            Some((w, h))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    fn minimal_webp_vp8x(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(30);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&22u32.to_le_bytes());
        out.extend_from_slice(b"WEBP");
        out.extend_from_slice(b"VP8X");
        out.extend_from_slice(&10u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let w = width - 1;
        let h = height - 1;
        out.push((w & 0xFF) as u8);
        out.push(((w >> 8) & 0xFF) as u8);
        out.push(((w >> 16) & 0xFF) as u8);
        out.push((h & 0xFF) as u8);
        out.push(((h >> 8) & 0xFF) as u8);
        out.push(((h >> 16) & 0xFF) as u8);
        out
    }

    #[test]
    fn stage_demos_copies_assets_prefers_webp_reads_dimensions_and_emits_manifest() {
        let root = std::env::temp_dir().join(format!(
            "nv_docs_stage_demos_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let demos_src = root.join("demos");
        let out_dir = root.join("dist");
        fs::create_dir_all(demos_src.join("camera")).expect("camera dir");
        fs::create_dir_all(demos_src.join("studio")).expect("studio dir");

        // Both PNG and WebP for macos-dark: WebP wins.
        fs::write(demos_src.join("camera/macos-dark.png"), minimal_png(800, 600)).expect("png");
        fs::write(
            demos_src.join("camera/macos-dark.webp"),
            minimal_webp_vp8x(1440, 900),
        )
        .expect("webp");
        fs::write(demos_src.join("camera/macos-light.png"), minimal_png(1440, 900)).expect("light");
        fs::write(demos_src.join("camera/ios-dark.png"), minimal_png(390, 844)).expect("ios");
        // Unrelated files are safely ignored.
        fs::write(demos_src.join("camera/notes.txt"), "ignore me").expect("txt");
        fs::write(demos_src.join("studio/skia-dark.webp"), minimal_webp_vp8x(1280, 720))
            .expect("skia");

        let (manifest, copied) = stage_demos(Some(&demos_src), &out_dir).expect("stage_demos");
        assert_eq!(copied, 4);
        assert_eq!(manifest.len(), 2);

        let cam = manifest.entries_for("camera");
        assert_eq!(cam.len(), 2);
        assert_eq!(cam[0].platform, DemoPlatform::MacOs);
        assert_eq!(
            cam[0].dark.as_deref(),
            Some("/assets/docs/demos/camera/macos-dark.webp")
        );
        assert_eq!(
            cam[0].light.as_deref(),
            Some("/assets/docs/demos/camera/macos-light.png")
        );
        assert_eq!((cam[0].width, cam[0].height), (1440, 900));
        assert_eq!(cam[1].platform, DemoPlatform::Ios);
        assert_eq!((cam[1].width, cam[1].height), (390, 844));

        assert!(out_dir.join("assets/docs/demos/camera/macos-dark.webp").is_file());
        assert!(out_dir.join("assets/docs/demos/camera/macos-light.png").is_file());
        assert!(out_dir.join("assets/docs/demos/camera/ios-dark.png").is_file());
        assert!(out_dir.join("assets/docs/demos/studio/skia-dark.webp").is_file());

        let manifest_file = out_dir.join("assets/docs/demos/manifest.json");
        assert!(manifest_file.is_file());
        let raw = fs::read_to_string(&manifest_file).expect("read manifest.json");
        let reparsed = DemoManifest::from_json(&raw).expect("parse manifest.json");
        assert_eq!(reparsed, manifest);

        // Missing or None demos_dir returns empty manifest cleanly.
        let (empty, empty_count) =
            stage_demos(Some(&root.join("nonexistent")), &out_dir).expect("missing dir ok");
        assert!(empty.is_empty());
        assert_eq!(empty_count, 0);

        let _ = fs::remove_dir_all(&root);
    }
}
