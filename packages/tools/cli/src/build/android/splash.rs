//! Deterministic Android `res/` XML and density-bucket splash drawable generation for both
//! `aapt2` (View shell) and Gradle/AGP (Compose shell) builds.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{
    SplashSection, ANDROID_COLOR_BG, ANDROID_DRAWABLE_ICON, ANDROID_DRAWABLE_LAYER,
    ANDROID_STYLE_NAME,
};
use nativeview_codegen::xml_escape;

use crate::build::splash_assets::{
    rasterize_android_splash_icon, read_splash_asset, transparent_1x1_png,
};

/// Android splash screen density buckets `(qualifier, scale_factor)`.
pub(crate) const ANDROID_SPLASH_DENSITIES: &[(&str, f32)] = &[
    ("mdpi", 1.0),
    ("hdpi", 1.5),
    ("xhdpi", 2.0),
    ("xxhdpi", 3.0),
    ("xxxhdpi", 4.0),
];

pub(crate) fn render_android_colors_xml(hex: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <resources>\n\
         \x20   <color name=\"{ANDROID_COLOR_BG}\">{}</color>\n\
         </resources>\n",
        xml_escape(hex),
    )
}

pub(crate) fn render_android_styles_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <resources>\n\
         \x20   <style name=\"{ANDROID_STYLE_NAME}\" parent=\"@android:style/Theme.Material.NoActionBar\">\n\
         \x20       <item name=\"android:windowBackground\">@drawable/{ANDROID_DRAWABLE_LAYER}</item>\n\
         \x20   </style>\n\
         </resources>\n"
    )
}

pub(crate) fn render_android_styles_v31_xml(has_image: bool) -> String {
    let icon_item = if has_image {
        format!(
            "        <item name=\"android:windowSplashScreenAnimatedIcon\">@drawable/{ANDROID_DRAWABLE_ICON}</item>\n"
        )
    } else {
        String::new()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <resources>\n\
         \x20   <style name=\"{ANDROID_STYLE_NAME}\" parent=\"@android:style/Theme.Material.NoActionBar\">\n\
         \x20       <item name=\"android:windowBackground\">@drawable/{ANDROID_DRAWABLE_LAYER}</item>\n\
         \x20       <item name=\"android:windowSplashScreenBackground\">@color/{ANDROID_COLOR_BG}</item>\n\
         {icon_item}\
         \x20   </style>\n\
         </resources>\n"
    )
}

pub(crate) fn render_android_layer_xml(has_image: bool) -> String {
    if has_image {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <layer-list xmlns:android=\"http://schemas.android.com/apk/res/android\">\n\
             \x20   <item android:drawable=\"@color/{ANDROID_COLOR_BG}\" />\n\
             \x20   <item>\n\
             \x20       <bitmap\n\
             \x20           android:gravity=\"center\"\n\
             \x20           android:src=\"@drawable/{ANDROID_DRAWABLE_ICON}\" />\n\
             \x20   </item>\n\
             </layer-list>\n"
        )
    } else {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <layer-list xmlns:android=\"http://schemas.android.com/apk/res/android\">\n\
             \x20   <item android:drawable=\"@color/{ANDROID_COLOR_BG}\" />\n\
             </layer-list>\n"
        )
    }
}

/// Generates the full Android `res/` resource tree for `[app.splash]`.
pub(crate) fn generate_android_splash_res(
    manifest_dir: &Path,
    splash: &SplashSection,
    res_dir: &Path,
) -> Result<(), String> {
    sync_android_splash_res(manifest_dir, Some(splash), res_dir)
}

/// Synchronizes generated Android splash resources into `res_dir`, preserving unchanged files
/// and pruning stale splash files when splash or dark-mode variants are removed.
pub(crate) fn sync_android_splash_res(
    manifest_dir: &Path,
    splash: Option<&SplashSection>,
    res_dir: &Path,
) -> Result<(), String> {
    let mut managed_paths = vec![
        PathBuf::from("values/colors.xml"),
        PathBuf::from("values-night/colors.xml"),
        PathBuf::from("values/styles.xml"),
        PathBuf::from("values-v31/styles.xml"),
        PathBuf::from(format!("drawable/{ANDROID_DRAWABLE_LAYER}.xml")),
    ];
    for (qual, _) in ANDROID_SPLASH_DENSITIES {
        managed_paths.push(PathBuf::from(format!("drawable-{qual}/{ANDROID_DRAWABLE_ICON}.png")));
        managed_paths.push(PathBuf::from(format!("drawable-night-{qual}/{ANDROID_DRAWABLE_ICON}.png")));
    }

    let Some(splash) = splash else {
        for rel in &managed_paths {
            let p = res_dir.join(rel);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
        return Ok(());
    };

    let mut desired: Vec<(PathBuf, Vec<u8>)> = vec![
        (PathBuf::from("values/colors.xml"), render_android_colors_xml(&splash.background).into_bytes()),
        (PathBuf::from("values/styles.xml"), render_android_styles_xml().into_bytes()),
        (
            PathBuf::from("values-v31/styles.xml"),
            render_android_styles_v31_xml(splash.has_any_image()).into_bytes(),
        ),
        (
            PathBuf::from(format!("drawable/{ANDROID_DRAWABLE_LAYER}.xml")),
            render_android_layer_xml(splash.has_any_image()).into_bytes(),
        ),
    ];
    if let Some(dark_bg) = &splash.dark_background {
        desired.push((
            PathBuf::from("values-night/colors.xml"),
            render_android_colors_xml(dark_bg).into_bytes(),
        ));
    }
    if let Some(light_rel) = &splash.image {
        let (raw, fmt) = read_splash_asset(manifest_dir, light_rel)?;
        for &(qual, scale) in ANDROID_SPLASH_DENSITIES {
            let png = rasterize_android_splash_icon(&raw, fmt, splash.image_width, scale)?;
            desired.push((
                PathBuf::from(format!("drawable-{qual}/{ANDROID_DRAWABLE_ICON}.png")),
                png.bytes,
            ));
        }
    } else if splash.dark_image.is_some() {
        desired.push((
            PathBuf::from(format!("drawable-mdpi/{ANDROID_DRAWABLE_ICON}.png")),
            transparent_1x1_png()?,
        ));
    }
    if let Some(dark_rel) = &splash.dark_image {
        let (raw, fmt) = read_splash_asset(manifest_dir, dark_rel)?;
        for &(qual, scale) in ANDROID_SPLASH_DENSITIES {
            let png = rasterize_android_splash_icon(&raw, fmt, splash.image_width, scale)?;
            desired.push((
                PathBuf::from(format!("drawable-night-{qual}/{ANDROID_DRAWABLE_ICON}.png")),
                png.bytes,
            ));
        }
    }

    for (rel, bytes) in &desired {
        write_bytes_if_changed(&res_dir.join(rel), bytes)?;
    }
    for rel in &managed_paths {
        if !desired.iter().any(|(d, _)| d == rel) {
            let p = res_dir.join(rel);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    Ok(())
}

fn write_bytes_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(existing) = fs::read(path)
        && existing == bytes
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}
