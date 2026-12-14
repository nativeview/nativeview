//! iOS export method, build number validation, App Store Connect API auth, and plist helpers.

use std::path::{Path, PathBuf};

use nativeview_codegen::xml_escape;

use crate::build::signing::{resolve_first_env, EnvLookup, OsEnv};

/// Supported `xcodebuild -exportArchive` distribution methods for `--export <METHOD>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IosExportMethod {
    AppStoreConnect,
    AdHoc,
    Development,
    Enterprise,
}

impl IosExportMethod {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "app-store-connect" => Ok(Self::AppStoreConnect),
            "ad-hoc" => Ok(Self::AdHoc),
            "development" => Ok(Self::Development),
            "enterprise" => Ok(Self::Enterprise),
            _ => Err(format!(
                "unknown --export method '{trimmed}' (expected one of: app-store-connect, ad-hoc, development, enterprise)"
            )),
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AppStoreConnect => "app-store-connect",
            Self::AdHoc => "ad-hoc",
            Self::Development => "development",
            Self::Enterprise => "enterprise",
        }
    }
}

/// App Store Connect API key credentials passed to `xcodebuild` (`-authenticationKey*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AscAuthKey {
    pub key_path: PathBuf,
    pub key_id: String,
    pub issuer_id: String,
}

/// Validates `--build-number <STR>` as a non-empty dotted ASCII `[0-9.]` version string.
pub(crate) fn validate_build_number(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
    {
        return Err(format!(
            "invalid --build-number '{raw}': expected a non-empty ASCII [0-9.] value (e.g. '1', '42', or '1.2.3')"
        ));
    }
    Ok(trimmed.to_owned())
}

/// Resolves App Store Connect API credentials from CLI flags and environment fallbacks
/// (`NV_ASC_*` / `APP_STORE_CONNECT_*`), rejecting partial configurations (1 or 2 of 3 set).
pub(crate) fn resolve_asc_auth_from(
    cli_key_path: Option<&Path>,
    cli_key_id: Option<&str>,
    cli_issuer_id: Option<&str>,
    env: &dyn EnvLookup,
) -> Result<Option<AscAuthKey>, String> {
    let key_path = cli_key_path
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            resolve_first_env(env, &["NV_ASC_KEY_PATH", "APP_STORE_CONNECT_KEY_PATH"])
                .map(|(_, v)| PathBuf::from(v))
        });
    let key_id = cli_key_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            resolve_first_env(env, &["NV_ASC_KEY_ID", "APP_STORE_CONNECT_KEY_ID"])
                .map(|(_, v)| v)
        });
    let issuer_id = cli_issuer_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            resolve_first_env(env, &["NV_ASC_ISSUER_ID", "APP_STORE_CONNECT_ISSUER_ID"])
                .map(|(_, v)| v)
        });

    match (key_path, key_id, issuer_id) {
        (None, None, None) => Ok(None),
        (Some(key_path), Some(key_id), Some(issuer_id)) => {
            Ok(Some(AscAuthKey { key_path, key_id, issuer_id }))
        }
        (kp, ki, ii) => {
            let mut missing = Vec::new();
            if kp.is_none() {
                missing.push("--asc-key-path (or NV_ASC_KEY_PATH / APP_STORE_CONNECT_KEY_PATH)");
            }
            if ki.is_none() {
                missing.push("--asc-key-id (or NV_ASC_KEY_ID / APP_STORE_CONNECT_KEY_ID)");
            }
            if ii.is_none() {
                missing.push("--asc-issuer-id (or NV_ASC_ISSUER_ID / APP_STORE_CONNECT_ISSUER_ID)");
            }
            Err(format!(
                "incomplete App Store Connect API credentials; all 3 values are required, missing: {}",
                missing.join(", ")
            ))
        }
    }
}

/// Resolves App Store Connect API credentials using process environment variables.
#[allow(dead_code)]
pub(crate) fn resolve_asc_auth(
    cli_key_path: Option<&Path>,
    cli_key_id: Option<&str>,
    cli_issuer_id: Option<&str>,
) -> Result<Option<AscAuthKey>, String> {
    resolve_asc_auth_from(cli_key_path, cli_key_id, cli_issuer_id, &OsEnv)
}

/// Replaces `<key>CFBundleVersion</key><string>...</string>` in an Apple XML plist when
/// `build_number` is `Some(...)`.
pub(crate) fn apply_plist_build_number(plist_xml: &str, build_number: Option<&str>) -> String {
    let Some(bn) = build_number.map(str::trim).filter(|s| !s.is_empty()) else {
        return plist_xml.to_owned();
    };
    const KEY: &str = "<key>CFBundleVersion</key>";
    let Some(key_pos) = plist_xml.find(KEY) else {
        return plist_xml.to_owned();
    };
    let after_key = &plist_xml[key_pos + KEY.len()..];
    let Some(open_rel) = after_key.find("<string>") else {
        return plist_xml.to_owned();
    };
    let val_start = key_pos + KEY.len() + open_rel + "<string>".len();
    let Some(close_rel) = plist_xml[val_start..].find("</string>") else {
        return plist_xml.to_owned();
    };
    let val_end = val_start + close_rel;
    let escaped = xml_escape(bn);
    let mut out = String::with_capacity(plist_xml.len() + escaped.len());
    out.push_str(&plist_xml[..val_start]);
    out.push_str(&escaped);
    out.push_str(&plist_xml[val_end..]);
    out
}

/// Renders an Apple `ExportOptions.plist` for `xcodebuild -exportArchive`.
pub(crate) fn render_export_options_plist(
    method: IosExportMethod,
    upload: bool,
    team_id: Option<&str>,
) -> String {
    let destination = if upload { "upload" } else { "export" };
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>destination</key>\n\
         \x20 <string>{destination}</string>\n\
         \x20 <key>method</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>signingStyle</key>\n\
         \x20 <string>automatic</string>\n\
         \x20 <key>stripSwiftSymbols</key>\n\
         \x20 <true/>\n",
        xml_escape(method.as_str()),
    );
    if let Some(tid) = team_id.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!(
            "  <key>teamID</key>\n  <string>{}</string>\n",
            xml_escape(tid),
        ));
    }
    if method == IosExportMethod::AppStoreConnect {
        out.push_str(
            "  <key>manageAppVersionAndBuildNumber</key>\n\
             \x20 <false/>\n\
             \x20 <key>uploadSymbols</key>\n\
             \x20 <true/>\n",
        );
    }
    out.push_str("</dict>\n</plist>\n");
    out
}
