//! Web manifests: the MV3 extension `manifest.json` and the PWA web app manifest.


use serde_json::{json, Value};

use crate::manifest::{
    validate_non_empty_label, validate_rel_asset_path, ManifestAppInfo, ManifestError, NvManifest,
    WebSection,
};

fn sanitize_mv3_version(raw: &str) -> Result<String, ManifestError> {
    let base = raw.trim().split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = base.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return Err(ManifestError::InvalidField {
            field: "package.version",
            reason: "MV3 version must have 1 to 4 numeric segments (0..=65535)".to_owned(),
        });
    }
    for part in &parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) || part.parse::<u16>().is_err() {
            return Err(ManifestError::InvalidField {
                field: "package.version",
                reason: format!("invalid MV3 version segment '{part}' in '{raw}'"),
            });
        }
    }
    Ok(base.to_owned())
}

pub(super) fn emit_web_mv3_manifest_json(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<String, ManifestError> {
    let ext = manifest.web.extension.as_ref().ok_or_else(|| ManifestError::InvalidField {
        field: "web.extension",
        reason: "cannot emit MV3 manifest.json without [web.extension]".to_owned(),
    })?;
    let name = match ext.name.as_deref() {
        Some(n) => validate_non_empty_label("web.extension.name", n)?,
        None => validate_non_empty_label("app.name", &manifest.resolved_name(info))?,
    };
    let version = sanitize_mv3_version(&info.package_version)?;
    let popup = validate_rel_asset_path("web.extension.popup", &ext.popup)?;
    let service_worker = validate_rel_asset_path("web.extension.service_worker", &ext.service_worker)?;
    let mut doc: Value = json!({
        "manifest_version": 3,
        "name": name,
        "version": version,
        "action": {
            "default_popup": popup,
        },
        "background": {
            "service_worker": service_worker,
            "type": "module",
        },
        "content_security_policy": {
            "extension_pages": "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'",
        },
    });
    if manifest.app.icon.is_some() {
        let icons = WebSection::EXTENSION_ICON_SIZES.into_iter()
            .map(|side| (side.to_string(), Value::String(WebSection::icon_filename(side))))
            .collect::<serde_json::Map<_, _>>();
        doc["action"]["default_icon"] = Value::Object(icons.clone());
        doc["icons"] = Value::Object(icons);
    }
    serde_json::to_string_pretty(&doc)
        .map(|s| s + "\n")
        .map_err(|e| ManifestError::InvalidField { field: "manifest.json", reason: e.to_string() })
}

pub(super) fn emit_web_pwa_manifest_json(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<String, ManifestError> {
    let pwa = manifest.web.pwa.as_ref();
    let name = match pwa.and_then(|p| p.name.as_deref()) {
        Some(n) => validate_non_empty_label("web.pwa.name", n)?,
        None => validate_non_empty_label("app.name", &manifest.resolved_name(info))?,
    };
    let short_name = match pwa.and_then(|p| p.short_name.as_deref()) {
        Some(sn) => validate_non_empty_label("web.pwa.short_name", sn)?,
        None => name.clone(),
    };
    let display = pwa
        .and_then(|p| p.display)
        .map_or("standalone", crate::manifest::WebPwaDisplay::as_str);
    let start_url = pwa
        .and_then(|p| p.start_url.as_deref())
        .unwrap_or(".");

    let mut obj = serde_json::Map::new();
    if let Some(id) = pwa.and_then(|p| p.id.as_deref()) {
        obj.insert("id".to_owned(), Value::String(id.to_owned()));
    }
    obj.insert("name".to_owned(), Value::String(name));
    obj.insert("short_name".to_owned(), Value::String(short_name));
    if let Some(desc) = pwa.and_then(|p| p.description.as_deref()) {
        obj.insert("description".to_owned(), Value::String(desc.to_owned()));
    }
    obj.insert("display".to_owned(), Value::String(display.to_owned()));
    obj.insert("start_url".to_owned(), Value::String(start_url.to_owned()));
    if let Some(scope) = pwa.and_then(|p| p.scope.as_deref()) {
        obj.insert("scope".to_owned(), Value::String(scope.to_owned()));
    }

    let mut icons: Vec<Value> = Vec::new();
    if manifest.app.icon.is_some() {
        for side in WebSection::PWA_ICON_SIZES {
            icons.push(json!({
                "src": WebSection::icon_filename(side),
                "sizes": format!("{side}x{side}"),
                "type": "image/png",
            }));
        }
    }
    if let Some(pwa) = pwa {
        for icon in &pwa.icons {
            let mut icon_obj = serde_json::Map::new();
            icon_obj.insert("src".to_owned(), Value::String(icon.src.clone()));
            if let Some(ref sizes) = icon.sizes {
                icon_obj.insert("sizes".to_owned(), Value::String(sizes.clone()));
            }
            if let Some(ref mime) = icon.mime_type {
                icon_obj.insert("type".to_owned(), Value::String(mime.clone()));
            }
            if let Some(ref purpose) = icon.purpose {
                icon_obj.insert("purpose".to_owned(), Value::String(purpose.clone()));
            }
            icons.push(Value::Object(icon_obj));
        }
    }
    if !icons.is_empty() {
        obj.insert("icons".to_owned(), Value::Array(icons));
    }

    let bg = pwa
        .and_then(|p| p.background_color.as_deref())
        .or_else(|| manifest.app.splash.as_ref().map(|s| s.background.as_str()));
    let theme = pwa
        .and_then(|p| p.theme_color.as_deref())
        .or_else(|| manifest.app.splash.as_ref().map(|s| s.background.as_str()));
    if let Some(bg) = bg {
        obj.insert("background_color".to_owned(), Value::String(bg.to_owned()));
    }
    if let Some(theme) = theme {
        obj.insert("theme_color".to_owned(), Value::String(theme.to_owned()));
    }
    serde_json::to_string_pretty(&Value::Object(obj))
        .map(|s| s + "\n")
        .map_err(|e| ManifestError::InvalidField {
            field: "manifest.webmanifest",
            reason: e.to_string(),
        })
}
