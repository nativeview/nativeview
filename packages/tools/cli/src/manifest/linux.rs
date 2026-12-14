//! `[linux]` section of `nativeview.toml` and freedesktop `.desktop` entry emitter.

use serde::Deserialize;

use super::types::{ManifestAppInfo, ManifestError, NvManifest};
use super::{merge_url_schemes, validate_non_empty_label, validate_url_scheme};

/// `[linux]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LinuxSection {
    /// Optional freedesktop `Comment=` description line.
    pub comment: Option<String>,
    /// Freedesktop `.desktop` `Categories=` tokens (defaults to `["Utility"]` on emission).
    pub categories: Vec<String>,
    /// Custom URL schemes registered as `MimeType=x-scheme-handler/<scheme>;`.
    pub url_schemes: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawLinuxSection {
    comment: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    url_schemes: Vec<String>,
}

pub(crate) fn parse_linux_section(
    raw: RawLinuxSection,
    app_url_schemes: &[String],
) -> Result<LinuxSection, ManifestError> {
    let comment = raw
        .comment
        .as_deref()
        .map(|v| validate_non_empty_label("linux.comment", v))
        .transpose()?;
    let mut categories = Vec::with_capacity(raw.categories.len());
    for cat in raw.categories {
        let clean = validate_non_empty_label("linux.categories", &cat)?;
        if clean.contains(';') {
            return Err(ManifestError::InvalidField {
                field: "linux.categories",
                reason: format!("category '{clean}' must not contain ';'"),
            });
        }
        categories.push(clean);
    }
    let mut explicit_schemes = Vec::with_capacity(raw.url_schemes.len());
    for s in raw.url_schemes {
        explicit_schemes.push(validate_url_scheme("linux.url_schemes", &s)?);
    }
    let url_schemes = merge_url_schemes(app_url_schemes, &explicit_schemes);
    Ok(LinuxSection { comment, categories, url_schemes })
}

fn desktop_escape(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// Emits a freedesktop `.desktop` entry file for Linux desktop / AppImage packaging.
pub(super) fn emit_linux_desktop_entry(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    executable: &str,
    icon_name: &str,
) -> String {
    let name = desktop_escape(&manifest.resolved_name(info));
    let app_id = desktop_escape(&manifest.resolved_id(info));
    let exe = desktop_escape(executable).replace('%', "%%");
    let icon = desktop_escape(icon_name);
    let exec_line = if manifest.linux.url_schemes.is_empty() {
        exe
    } else {
        format!("{exe} %u")
    };
    let categories = if manifest.linux.categories.is_empty() {
        "Utility;".to_owned()
    } else {
        let escaped: Vec<String> =
            manifest.linux.categories.iter().map(|c| desktop_escape(c)).collect();
        format!("{};", escaped.join(";"))
    };

    let mut out = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.5\n\
         Name={name}\n"
    );
    if let Some(comment) = &manifest.linux.comment {
        out.push_str(&format!("Comment={}\n", desktop_escape(comment)));
    }
    out.push_str(&format!(
        "Exec={exec_line}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories={categories}\n\
         StartupWMClass={app_id}\n"
    ));
    if !manifest.linux.url_schemes.is_empty() {
        let mimes: Vec<String> = manifest
            .linux
            .url_schemes
            .iter()
            .map(|s| {
                let lower: String = s.chars().map(|c| c.to_ascii_lowercase()).collect();
                format!("x-scheme-handler/{lower}")
            })
            .collect();
        out.push_str(&format!("MimeType={};\n", mimes.join(";")));
    }
    out
}
