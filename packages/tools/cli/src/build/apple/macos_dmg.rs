//! macOS `.dmg` disk-image packager for `nv build --target macos --dmg`.
//!
//! Produces a clean single-icon compressed UDIF `.dmg` (matching the double-click-to-install UX
//! where the packaged `.app` carries `NvAutoInstallFromDMG = true` and self-installs to
//! `/Applications` or `~/Applications` without a password prompt or drag-to-Applications dialog).
//! When `[apple.dmg].auto_install = false`, falls back to a classic two-icon drag-to-Applications
//! layout with an `/Applications` symlink.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_image::cache::encode_rgba_png;
use tiny_skia::{
    Color, GradientStop, Paint, PathBuilder, Pixmap, RadialGradient, SpreadMode, Transform,
};

use super::macos_bundle::run_checked;
use crate::build::signing::apple::{
    build_apple_dmg_codesign_commands, build_apple_dmg_notarize_commands, ResolvedAppleSigning,
};
use crate::build::signing::{run_resolved_command, ResolvedCommand};

const DMG_WINDOW_WIDTH: u32 = 640;
const DMG_WINDOW_HEIGHT: u32 = 373;

/// Inputs for packaging a signed macOS `.app` bundle into a compressed `.dmg`.
pub(crate) struct MacosDmgSpec<'a> {
    pub out_dir: &'a Path,
    pub manifest_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub app_bundle: &'a Path,
    pub signing: &'a ResolvedAppleSigning,
    /// Optional explicit output `.dmg` path (defaults to `<out_dir>/<Executable>.dmg`).
    pub dmg_path: Option<&'a Path>,
    /// Single-icon auto-install layout (`true`) vs two-icon drag-to-Applications (`false`).
    pub auto_install: bool,
}

/// Output artifact metadata from [`package_macos_dmg`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacosDmgOutput {
    pub dmg_path: PathBuf,
    pub volume_name: String,
    pub auto_install: bool,
}

/// Returns whether the `.app` inside a `.dmg` should auto-install on double-click (default `true`).
pub(crate) fn should_enable_dmg_auto_install(manifest: &NvManifest) -> bool {
    manifest.apple.dmg.as_ref().is_none_or(|d| d.auto_install)
}

/// Resolves the mounted `.dmg` volume name (`[apple.dmg].volume_name` or app display name).
pub(crate) fn resolved_dmg_volume_name(manifest: &NvManifest, info: &ManifestAppInfo) -> String {
    manifest
        .apple
        .dmg
        .as_ref()
        .and_then(|d| d.volume_name.clone())
        .unwrap_or_else(|| manifest.resolved_name(info))
}

/// Resolves the output `.dmg` path (`<out_dir>/<Executable>.dmg`).
pub(crate) fn resolved_dmg_path(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> PathBuf {
    out_dir.join(format!("{}.dmg", manifest.resolved_executable(info)))
}

/// Renders a deterministic pure-Rust fallback DMG background PNG (soft centered radial glow on a
/// clean white canvas) used when custom artwork is not provided and AppKit JXA is unavailable.
pub(crate) fn render_fallback_dmg_background_png() -> Result<Vec<u8>, String> {
    let mut pixmap = Pixmap::new(DMG_WINDOW_WIDTH, DMG_WINDOW_HEIGHT)
        .ok_or_else(|| "failed to allocate DMG background pixmap".to_owned())?;
    pixmap.fill(Color::WHITE);

    let cx = DMG_WINDOW_WIDTH as f32 * 0.5;
    let cy = DMG_WINDOW_HEIGHT as f32 * 0.42;
    let radius = 155.0_f32;
    if let Some(shader) = RadialGradient::new(
        tiny_skia::Point::from_xy(cx, cy),
        0.0,
        tiny_skia::Point::from_xy(cx, cy),
        radius,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(120, 168, 255, 64)),
            GradientStop::new(0.55, Color::from_rgba8(168, 198, 255, 28)),
            GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
            pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
        }
    }

    encode_rgba_png(DMG_WINDOW_WIDTH, DMG_WINDOW_HEIGHT, pixmap.data())
        .map_err(|e| format!("failed to encode fallback DMG background PNG: {e}"))
}

#[cfg(target_os = "macos")]
fn try_render_appkit_dmg_background(
    app_name: &str,
    auto_install: bool,
    out_path: &Path,
) -> bool {
    let headline = if auto_install {
        format!("Double-click {app_name} to open")
    } else {
        format!("Drag {app_name} to Applications")
    };
    let subtitle = if auto_install {
        "Installs automatically to Applications"
    } else {
        "Drop onto the Applications folder to install"
    };
    let jxa = r#"
ObjC.import('AppKit');
ObjC.import('Foundation');

function run(argv) {
  var headline = argv[0];
  var subtitle = argv[1];
  var outPath = argv[2];
  var w = 640, h = 373, scale = 2;
  var rep = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(
    null, w * scale, h * scale, 8, 4, true, false, $.NSCalibratedRGBColorSpace, 0, 0
  );
  rep.setSize($.NSMakeSize(w, h));
  var ctx = $.NSGraphicsContext.graphicsContextWithBitmapImageRep(rep);
  $.NSGraphicsContext.saveGraphicsState;
  $.NSGraphicsContext.setCurrentContext(ctx);

  $.NSColor.whiteColor.setFill;
  $.NSRectFill($.NSMakeRect(0, 0, w, h));

  var colors = $.NSMutableArray.array;
  colors.addObject($.NSColor.colorWithCalibratedRedGreenBlueAlpha(0.45, 0.65, 1.0, 0.24));
  colors.addObject($.NSColor.colorWithCalibratedRedGreenBlueAlpha(0.65, 0.78, 1.0, 0.08));
  colors.addObject($.NSColor.colorWithCalibratedRedGreenBlueAlpha(1.0, 1.0, 1.0, 0.0));
  colors.addObject($.NSColor.colorWithCalibratedRedGreenBlueAlpha(1.0, 1.0, 1.0, 0.0));
  var grad = $.NSGradient.alloc.initWithColors(colors);
  var oval = $.NSBezierPath.bezierPathWithOvalInRect($.NSMakeRect(w * 0.5 - 165, h * 0.58 - 165, 330, 330));
  grad.drawInBezierPathRelativeCenterPosition(oval, $.NSMakePoint(0, 0));

  var style = $.NSMutableParagraphStyle.alloc.init;
  style.setAlignment(1);

  var titleAttrs = $.NSMutableDictionary.dictionary;
  titleAttrs.setObjectForKey($.NSFont.systemFontOfSizeWeight(19, $.NSFontWeightSemibold), $.NSFontAttributeName);
  titleAttrs.setObjectForKey($.NSColor.colorWithCalibratedWhiteAlpha(0.10, 1.0), $.NSForegroundColorAttributeName);
  titleAttrs.setObjectForKey(style, $.NSParagraphStyleAttributeName);
  $(headline).drawInRectWithAttributes($.NSMakeRect(24, 68, w - 48, 30), titleAttrs);

  var subAttrs = $.NSMutableDictionary.dictionary;
  subAttrs.setObjectForKey($.NSFont.systemFontOfSizeWeight(13, $.NSFontWeightRegular), $.NSFontAttributeName);
  subAttrs.setObjectForKey($.NSColor.colorWithCalibratedWhiteAlpha(0.42, 1.0), $.NSForegroundColorAttributeName);
  subAttrs.setObjectForKey(style, $.NSParagraphStyleAttributeName);
  $(subtitle).drawInRectWithAttributes($.NSMakeRect(24, 42, w - 48, 22), subAttrs);

  $.NSGraphicsContext.restoreGraphicsState;
  var png = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $.NSDictionary.dictionary);
  return png.writeToFileAtomically(outPath, true);
}
"#;
    Command::new("osascript")
        .args(["-l", "JavaScript", "-e", jxa, "--", &headline, subtitle, &out_path.display().to_string()])
        .output()
        .is_ok_and(|o| o.status.success() && out_path.is_file())
}

fn stage_dmg_background(
    manifest_dir: &Path,
    manifest: &NvManifest,
    app_name: &str,
    auto_install: bool,
    bg_dir: &Path,
) -> Result<String, String> {
    fs::create_dir_all(bg_dir)
        .map_err(|e| format!("failed to create '{}': {e}", bg_dir.display()))?;
    if let Some(rel) = manifest.apple.dmg.as_ref().and_then(|d| d.background.as_deref()) {
        let src = manifest_dir.join(rel);
        if !src.is_file() {
            return Err(format!("DMG background image not found at '{}'", src.display()));
        }
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
        let name = format!("bg.{ext}");
        let dst = bg_dir.join(&name);
        fs::copy(&src, &dst).map_err(|e| {
            format!("failed to copy DMG background '{}' -> '{}': {e}", src.display(), dst.display())
        })?;
        return Ok(name);
    }

    let name = "bg.png".to_owned();
    let dst = bg_dir.join(&name);
    #[cfg(target_os = "macos")]
    if try_render_appkit_dmg_background(app_name, auto_install, &dst) {
        return Ok(name);
    }
    let _ = (app_name, auto_install);
    let png = render_fallback_dmg_background_png()?;
    fs::write(&dst, png).map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
    Ok(name)
}

/// Builds the AppleScript that configures Finder's `.DS_Store` icon-view layout for the mounted DMG.
pub(crate) fn build_dmg_finder_applescript(
    volume_name: &str,
    app_bundle_name: &str,
    bg_filename: &str,
    auto_install: bool,
) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let vol = esc(volume_name);
    let app = esc(app_bundle_name);
    let bg = esc(bg_filename);
    let icon_positions = if auto_install {
        format!("set position of item \"{app}\" of container window to {{320, 148}}")
    } else {
        format!(
            "set position of item \"{app}\" of container window to {{180, 155}}\n\
             set position of item \"Applications\" of container window to {{460, 155}}"
        )
    };
    format!(
        "tell application \"Finder\"\n\
         \ttell disk \"{vol}\"\n\
         \t\topen\n\
         \t\tset current view of container window to icon view\n\
         \t\tset toolbar visible of container window to false\n\
         \t\tset statusbar visible of container window to false\n\
         \t\tset the bounds of container window to {{200, 140, {}, {}}}\n\
         \t\tset viewOptions to the icon view options of container window\n\
         \t\tset arrangement of viewOptions to not arranged\n\
         \t\tset icon size of viewOptions to 128\n\
         \t\tset background picture of viewOptions to file \".background:{bg}\"\n\
         \t\t{icon_positions}\n\
         \t\tclose\n\
         \t\topen\n\
         \t\tupdate without registering applications\n\
         \t\tdelay 1\n\
         \t\tclose\n\
         \tend tell\n\
         end tell\n",
        200 + DMG_WINDOW_WIDTH,
        140 + DMG_WINDOW_HEIGHT,
    )
}

fn detach_mount_best_effort(mount_point: &Path) {
    let mp = mount_point.display().to_string();
    let ok = Command::new("hdiutil")
        .args(["detach", &mp, "-quiet"])
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = Command::new("hdiutil").args(["detach", &mp, "-force", "-quiet"]).status();
    }
}

/// Builds the `hdiutil create` command producing the intermediate read-write HFS+ UDIF image.
pub(crate) fn build_macos_dmg_create_command(
    stage_dir: &Path,
    volume_name: &str,
    rw_dmg: &Path,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("hdiutil");
    cmd.args([
        "create",
        "-srcfolder",
        &stage_dir.display().to_string(),
        "-volname",
        volume_name,
        "-fs",
        "HFS+",
        "-format",
        "UDRW",
        "-ov",
        &rw_dmg.display().to_string(),
    ]);
    cmd
}

/// Builds the `hdiutil convert` command producing the final compressed UDZO `.dmg`.
pub(crate) fn build_macos_dmg_convert_command(
    rw_dmg: &Path,
    dmg_path: &Path,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("hdiutil");
    cmd.args([
        "convert",
        &rw_dmg.display().to_string(),
        "-format",
        "UDZO",
        "-imagekey",
        "zlib-level=9",
        "-ov",
        "-o",
        &dmg_path.display().to_string(),
    ]);
    cmd
}

/// Packages a signed macOS `.app` bundle into a compressed UDIF `.dmg`, applies Finder layout,
/// signs the `.dmg` when certificate signing is active, and optionally notarizes + staples it.
pub(crate) fn package_macos_dmg(spec: &MacosDmgSpec<'_>) -> Result<MacosDmgOutput, String> {
    let MacosDmgSpec {
        out_dir,
        manifest_dir,
        manifest,
        info,
        app_bundle,
        signing,
        dmg_path: dmg_path_override,
        auto_install,
    } = *spec;
    let app_bundle_name = app_bundle
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid app bundle path '{}'", app_bundle.display()))?;
    let volume_name = resolved_dmg_volume_name(manifest, info);
    let dmg_path = dmg_path_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| resolved_dmg_path(out_dir, manifest, info));

    let pid = std::process::id();
    let work_dir = out_dir.join(format!(".dmg-work-{pid}"));
    let stage_dir = work_dir.join("stage");
    let mount_dir = work_dir.join("mnt");
    let rw_dmg = work_dir.join("rw.dmg");

    if work_dir.exists() {
        let _ = fs::remove_dir_all(&work_dir);
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage_dir.display()))?;
    fs::create_dir_all(&mount_dir)
        .map_err(|e| format!("failed to create '{}': {e}", mount_dir.display()))?;

    let result = (|| -> Result<(), String> {
        // 1. Stage `.app` via `ditto` (preserving symlinks, permissions, and signatures).
        let staged_app = stage_dir.join(app_bundle_name);
        run_checked(
            "ditto",
            &[app_bundle.display().to_string(), staged_app.display().to_string()],
        )?;

        if !auto_install {
            #[cfg(unix)]
            std::os::unix::fs::symlink("/Applications", stage_dir.join("Applications"))
                .map_err(|e| format!("failed to create /Applications symlink: {e}"))?;
        }

        // 2. Stage `.background/bg.<ext>`.
        let bg_name = stage_dmg_background(
            manifest_dir,
            manifest,
            &manifest.resolved_name(info),
            auto_install,
            &stage_dir.join(".background"),
        )?;

        // 3. Create read-write HFS+ UDIF image.
        let empty_env = BTreeMap::new();
        run_resolved_command(
            &build_macos_dmg_create_command(&stage_dir, &volume_name, &rw_dmg),
            &empty_env,
        )?;

        // 4. Mount RW image and apply Finder `.DS_Store` layout (best-effort when headless).
        let attach_ok = Command::new("hdiutil")
            .args([
                "attach",
                "-readwrite",
                "-noverify",
                "-noautoopen",
                "-mountpoint",
                &mount_dir.display().to_string(),
                &rw_dmg.display().to_string(),
            ])
            .output()
            .is_ok_and(|o| o.status.success());
        if attach_ok {
            let script = build_dmg_finder_applescript(
                &volume_name,
                app_bundle_name,
                &bg_name,
                auto_install,
            );
            let styled = Command::new("osascript")
                .args(["-e", &script])
                .output()
                .is_ok_and(|o| o.status.success());
            if !styled {
                eprintln!(
                    "warning: skipped Finder .DS_Store styling for '{}' (headless or Finder Automation unavailable)",
                    dmg_path.display()
                );
            }
            let _ = Command::new("sync").status();
            detach_mount_best_effort(&mount_dir);
        }

        // 5. Convert to compressed read-only UDIF `.dmg`.
        if dmg_path.exists() {
            let _ = fs::remove_file(&dmg_path);
        }
        run_resolved_command(&build_macos_dmg_convert_command(&rw_dmg, &dmg_path), &empty_env)?;

        // 6. Sign `.dmg` (when certificate signing is active) and optionally notarize + staple.
        for cmd in &build_apple_dmg_codesign_commands(signing, &dmg_path) {
            run_resolved_command(cmd, &empty_env)?;
        }
        if let Some(ref notarize) = signing.notarize {
            println!("==> Submitting {} for Apple notarization...", dmg_path.display());
            for cmd in &build_apple_dmg_notarize_commands(notarize, &dmg_path) {
                run_resolved_command(cmd, &empty_env)?;
            }
        }
        Ok(())
    })();

    let _ = fs::remove_dir_all(&work_dir);
    result?;
    Ok(MacosDmgOutput { dmg_path, volume_name, auto_install })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_dmg_background_png_is_valid_png() {
        let bytes = render_fallback_dmg_background_png().expect("fallback PNG");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(bytes.len() > 512);
    }

    #[test]
    fn applescript_uses_single_centered_icon_for_auto_install_and_two_icons_otherwise() {
        let auto = build_dmg_finder_applescript("Demo", "Demo.app", "bg.png", true);
        assert!(auto.contains("set position of item \"Demo.app\" of container window to {320, 148}"));
        assert!(!auto.contains("\"Applications\""));

        let drag = build_dmg_finder_applescript("Demo", "Demo.app", "bg.png", false);
        assert!(drag.contains("set position of item \"Demo.app\" of container window to {180, 155}"));
        assert!(drag.contains("set position of item \"Applications\" of container window to {460, 155}"));
    }
}
