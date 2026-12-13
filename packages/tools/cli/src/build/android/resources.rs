//! Android launcher mipmaps, splash drawables and XML resources for both
//! `aapt2` (View shell) and Gradle/AGP (Compose shell) builds.

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{
    ANDROID_COLOR_BG, ANDROID_DRAWABLE_ICON, ANDROID_DRAWABLE_LAYER, ANDROID_LAUNCHER_ICON,
    ANDROID_STYLE_NAME, AppSection,
};
use nativeview_codegen::xml_escape;

use crate::build::artwork::{Artwork, transparent_1x1_png};

/// Android resource density buckets `(qualifier, scale_factor)`.
pub(crate) const ANDROID_DENSITIES: &[(&str, f32)] = &[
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

/// Use the same density scale for both launcher mipmaps and splash drawables.
/// Launchers request 48dp icons, independently of the splash screen's size and mask.
const LAUNCHER_DP: f32 = 48.0;

/// Synchronize the generated subset of res/ in both the temporary aapt2 directory
/// and cached Gradle projects. Missing options remove just the files they own.
pub(crate) fn sync_android_resources(
    manifest_dir: &Path,
    app: &AppSection,
    res_dir: &Path,
) -> Result<(), String> {
    if res_dir.is_symlink() {
        return Err(format!(
            "refusing to update symlinked res directory '{}'",
            res_dir.display()
        ));
    }
    let mut artwork = Artwork::new(manifest_dir);
    let launcher = app
        .icon
        .as_deref()
        .map(|rel| artwork.image(rel))
        .transpose()?;
    for &(qual, scale) in ANDROID_DENSITIES {
        let path = res_dir.join(format!("mipmap-{qual}/{ANDROID_LAUNCHER_ICON}.png"));
        let png = launcher
            .map(|image| image.icon((LAUNCHER_DP * scale) as u32))
            .transpose()?;
        sync_resource(&path, png.as_deref())?;
    }

    let splash = app.splash.as_ref();
    let xml = |name: &str, value: Option<String>| {
        sync_resource(&res_dir.join(name), value.as_deref().map(str::as_bytes))
    };
    xml(
        "values/colors.xml",
        splash.map(|s| render_android_colors_xml(&s.background)),
    )?;
    xml(
        "values-night/colors.xml",
        splash
            .and_then(|s| s.dark_background.as_deref())
            .map(render_android_colors_xml),
    )?;
    xml(
        "values/styles.xml",
        splash.map(|_| render_android_styles_xml()),
    )?;
    xml(
        "values-v31/styles.xml",
        splash.map(|s| render_android_styles_v31_xml(s.has_any_image())),
    )?;
    xml(
        &format!("drawable/{ANDROID_DRAWABLE_LAYER}.xml"),
        splash.map(|s| render_android_layer_xml(s.has_any_image())),
    )?;

    let light = splash.and_then(|s| s.image.as_deref());
    let dark = splash.and_then(|s| s.dark_image.as_deref());
    for (mode, rel) in [("", light), ("-night", dark)] {
        let source = rel.map(|path| artwork.image(path)).transpose()?;
        for &(qual, scale) in ANDROID_DENSITIES {
            let path = res_dir.join(format!("drawable{mode}-{qual}/{ANDROID_DRAWABLE_ICON}.png"));
            let png = match (source, splash) {
                (Some(image), Some(s)) => Some(image.android_splash(s.image_width, scale)?.bytes),
                _ if mode.is_empty() && qual == "mdpi" && dark.is_some() => {
                    Some(transparent_1x1_png()?)
                }
                _ => None,
            };
            sync_resource(&path, png.as_deref())?;
        }
    }
    Ok(())
}

fn sync_resource(path: &Path, bytes: Option<&[u8]>) -> Result<(), String> {
    if path.is_symlink() || path.parent().is_some_and(Path::is_symlink) {
        return Err(format!(
            "refusing to update symlinked resource '{}'",
            path.display()
        ));
    }
    if let Some(bytes) = bytes {
        write_if_changed(path, bytes)
    } else {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!(
                "failed to remove resource '{}': {e}",
                path.display()
            )),
        }
    }
}

/// Keep Gradle inputs stable when their contents have not changed.
pub(crate) fn write_if_changed(
    path: &Path,
    content: &(impl AsRef<[u8]> + ?Sized),
) -> Result<(), String> {
    let bytes = content.as_ref();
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
