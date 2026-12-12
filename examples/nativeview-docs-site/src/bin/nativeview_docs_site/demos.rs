//! Build-time `--demos-dir` staging for `nativeview-docs-site build`.
//!
//! Copies `<demos-dir>/<demo-id>/<platform>-<theme>.{webp,png}` captures into
//! `<out>/assets/docs/demos/<demo-id>/`, reads natural pixel dimensions from PNG/WebP headers,
//! writes `<out>/assets/docs/demos/manifest.json`, and returns the resulting [`DemoManifest`].

use std::collections::BTreeMap;
use std::fs;
use std::io::Read as _;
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
///
/// Clears any stale `<out>/assets/docs/demos/` directory first (including when `demos_dir` is
/// omitted) so deleted captures never linger across rebuilds.
pub(crate) fn stage_demos(
    demos_dir: Option<&Path>,
    out_dir: &Path,
) -> Result<(DemoManifest, usize), String> {
    let out_demos_root = out_dir.join(DEMOS_OUT_REL);
    clear_stale_demos_dir(&out_demos_root)?;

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

fn clear_stale_demos_dir(out_demos_root: &Path) -> Result<(), String> {
    match fs::remove_dir_all(out_demos_root) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "failed to clear stale demos dir {}: {e}",
            out_demos_root.display()
        )),
    }
}

fn probe_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = fs::File::open(path).ok()?;
    let mut buf = [0u8; 32];
    let mut read = 0usize;
    while read < buf.len() {
        match file.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    let header = &buf[..read];
    probe_png_dimensions(header).or_else(|| probe_webp_dimensions(header))
}

fn probe_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let ihdr_len = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if ihdr_len != 13 {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

fn probe_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 20 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let chunk_size = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    match &bytes[12..16] {
        // Extended WebP (VP8X): chunk size must be 10; 24-bit (w - 1) at 24..27, (h - 1) at 27..30.
        b"VP8X" if bytes.len() >= 30 && chunk_size == 10 => {
            let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
            let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
            Some((w, h))
        }
        // Lossless WebP (VP8L): 25-byte minimum header, signature 0x2f at byte 20, packed 14-bit
        // (w - 1) and (h - 1) in 21..25, and top 3 version bits == 0.
        b"VP8L" if bytes.len() >= 25 && chunk_size >= 5 && bytes[20] == 0x2f => {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            if (bits >> 29) != 0 {
                return None;
            }
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            Some((w, h))
        }
        // Lossy WebP (VP8 ): keyframe bit (bit 0 of byte 20) == 0, start code 9d 01 2a at 23..26,
        // 14-bit w/h at 26..30.
        b"VP8 "
            if bytes.len() >= 30
                && chunk_size >= 10
                && (bytes[20] & 0x01) == 0
                && bytes[23..26] == [0x9d, 0x01, 0x2a] =>
        {
            let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            (w > 0 && h > 0).then_some((w, h))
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

        // Missing or None demos_dir clears stale staged assets and returns an empty manifest.
        let (empty, empty_count) =
            stage_demos(Some(&root.join("nonexistent")), &out_dir).expect("missing dir ok");
        assert!(empty.is_empty());
        assert_eq!(empty_count, 0);
        assert!(
            !out_dir.join("assets/docs/demos").exists(),
            "stale assets/docs/demos must be removed when demos_dir is absent"
        );

        // Re-stage then rebuild with `None`: stale directory is removed cleanly.
        let (_, copied2) = stage_demos(Some(&demos_src), &out_dir).expect("re-stage");
        assert_eq!(copied2, 4);
        assert!(out_dir.join("assets/docs/demos/manifest.json").is_file());
        let (none_manifest, none_count) = stage_demos(None, &out_dir).expect("None demos_dir");
        assert!(none_manifest.is_empty());
        assert_eq!(none_count, 0);
        assert!(!out_dir.join("assets/docs/demos").exists());

        let _ = fs::remove_dir_all(&root);
    }

    fn minimal_webp_vp8l(width: u32, height: u32, version: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(25);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&17u32.to_le_bytes());
        out.extend_from_slice(b"WEBP");
        out.extend_from_slice(b"VP8L");
        out.extend_from_slice(&5u32.to_le_bytes());
        out.push(0x2f);
        let bits = ((width - 1) & 0x3FFF) | (((height - 1) & 0x3FFF) << 14) | ((version & 0x7) << 29);
        out.extend_from_slice(&bits.to_le_bytes());
        out
    }

    fn minimal_webp_vp8_lossy(width: u16, height: u16, interframe: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(30);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&22u32.to_le_bytes());
        out.extend_from_slice(b"WEBP");
        out.extend_from_slice(b"VP8 ");
        out.extend_from_slice(&10u32.to_le_bytes());
        out.extend_from_slice(&[u8::from(interframe), 0, 0]);
        out.extend_from_slice(&[0x9d, 0x01, 0x2a]);
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out
    }

    #[test]
    fn probe_image_dimensions_validates_png_vp8x_vp8l_vp8_and_rejects_malformed() {
        // Valid 25-byte VP8L (shorter than 30 bytes!).
        let vp8l = minimal_webp_vp8l(1280, 720, 0);
        assert_eq!(vp8l.len(), 25);
        assert_eq!(probe_webp_dimensions(&vp8l), Some((1280, 720)));
        assert_eq!(probe_webp_dimensions(&vp8l[..24]), None);
        // Non-zero VP8L version bits rejected.
        assert_eq!(probe_webp_dimensions(&minimal_webp_vp8l(1280, 720, 1)), None);

        // Valid VP8 lossy keyframe vs interframe / bad start code / truncated.
        let vp8 = minimal_webp_vp8_lossy(800, 600, false);
        assert_eq!(probe_webp_dimensions(&vp8), Some((800, 600)));
        assert_eq!(probe_webp_dimensions(&vp8[..29]), None);
        assert_eq!(probe_webp_dimensions(&minimal_webp_vp8_lossy(800, 600, true)), None);
        let mut bad_start = vp8.clone();
        bad_start[23] = 0x00;
        assert_eq!(probe_webp_dimensions(&bad_start), None);
        assert_eq!(probe_webp_dimensions(&minimal_webp_vp8_lossy(0, 600, false)), None);

        // VP8X chunk size != 10 rejected.
        let mut bad_vp8x = minimal_webp_vp8x(1440, 900);
        bad_vp8x[16..20].copy_from_slice(&12u32.to_le_bytes());
        assert_eq!(probe_webp_dimensions(&bad_vp8x), None);
        assert_eq!(probe_webp_dimensions(&minimal_webp_vp8x(1440, 900)[..29]), None);

        // PNG IHDR length != 13 or zero dimensions or truncated rejected.
        let mut bad_png = minimal_png(640, 480);
        bad_png[8..12].copy_from_slice(&12u32.to_be_bytes());
        assert_eq!(probe_png_dimensions(&bad_png), None);
        assert_eq!(probe_png_dimensions(&minimal_png(0, 480)), None);
        assert_eq!(probe_png_dimensions(&minimal_png(640, 480)[..23]), None);
    }
}
