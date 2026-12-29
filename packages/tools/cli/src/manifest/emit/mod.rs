//! Deterministic XML & JSON platform manifest emitters for [`super::NvManifest`].

mod android;
mod apple;
mod web;
#[cfg(test)]
mod export_compliance_tests;
#[cfg(test)]
mod keyboard_mode_tests;
#[cfg(test)]
mod privacy_tests;

pub(crate) use apple::validate_apple_version;

use super::validate::{sanitize_android_package_id, validate_android_package_id};
use super::{AndroidShell, AppPresenceConfig, ManifestAppInfo, ManifestError, NvManifest, WindowsArch};

impl NvManifest {
    /// Returns `true` when macOS requires a signed `.app` bundle (TCC usage descriptions,
    /// entitlements, non-standard `LSUIElement` presence, or Apple signing/provisioning config).
    #[must_use]
    pub fn requires_macos_app_bundle(&self) -> bool {
        !self.apple.usage_descriptions.is_empty()
            || !self.apple.entitlements.is_empty()
            || self.app.presence != AppPresenceConfig::Standard
            || self.signing.apple.provisioning_profile.is_some()
            || self.signing.apple.entitlements_file.is_some()
            || self.signing.apple.identity.is_some()
    }

    /// Emits a complete macOS XML `Info.plist`.
    #[must_use]
    pub fn emit_macos_info_plist(&self, info: &ManifestAppInfo, bundle_id_override: Option<&str>) -> String {
        apple::emit_macos_info_plist(self, info, bundle_id_override, false)
    }

    /// Emits a complete macOS XML `Info.plist`, optionally setting `NvAutoInstallFromDMG = true`
    /// so double-clicking the app from a mounted `.dmg` self-installs into `/Applications` (or `~/Applications`).
    #[must_use]
    pub fn emit_macos_info_plist_with_dmg_install(
        &self,
        info: &ManifestAppInfo,
        bundle_id_override: Option<&str>,
        auto_install_from_dmg: bool,
    ) -> String {
        apple::emit_macos_info_plist(self, info, bundle_id_override, auto_install_from_dmg)
    }

    /// Emits a complete iOS/iPadOS XML `Info.plist` (including `NvIosSceneDelegate`).
    #[must_use]
    pub fn emit_ios_info_plist(&self, info: &ManifestAppInfo) -> String {
        apple::emit_ios_info_plist(self, info, false)
    }

    /// Emits an iOS Simulator `Info.plist` including the `nv://` pairing scheme and local-network usage description.
    #[must_use]
    pub fn emit_ios_sim_info_plist(&self, info: &ManifestAppInfo) -> String {
        apple::emit_ios_info_plist(self, info, true)
    }

    /// Emits an Apple entitlements XML plist when `[apple.entitlements]` is non-empty,
    /// expanding `$(AppIdentifierPrefix)` / `$(TeamIdentifierPrefix)` if a team ID is configured.
    #[must_use]
    pub fn emit_apple_entitlements_plist(&self) -> Option<String> {
        let team = self.signing.apple.team_id.as_deref().or(self.apple.team_id.as_deref());
        apple::emit_apple_entitlements_plist(self, false, team)
    }

    /// Emits an Apple entitlements XML plist with an explicit Apple Team ID for expanding
    /// `$(AppIdentifierPrefix)` / `$(TeamIdentifierPrefix)` placeholders (e.g. for macOS Data
    /// Protection Keychain `com.apple.application-identifier` and `keychain-access-groups`).
    #[must_use]
    pub fn emit_apple_entitlements_plist_with_team(&self, team_id: Option<&str>) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref());
        apple::emit_apple_entitlements_plist(self, false, team)
    }

    /// Emits iOS-compatible Apple entitlements (omitting macOS App Sandbox-only `com.apple.security.*`
    /// and macOS-only `com.apple.application-identifier` keys).
    #[must_use]
    pub fn emit_ios_entitlements_plist(&self) -> Option<String> {
        let team = self.signing.apple.team_id.as_deref().or(self.apple.team_id.as_deref());
        apple::emit_apple_entitlements_plist(self, true, team)
    }

    /// Emits iOS-compatible Apple entitlements with an explicit Apple Team ID for prefix expansion.
    #[must_use]
    pub fn emit_ios_entitlements_plist_with_team(&self, team_id: Option<&str>) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref());
        apple::emit_apple_entitlements_plist(self, true, team)
    }

    /// Resolved iOS App Clip display name (defaults to parent app display name).
    #[must_use]
    pub fn resolved_app_clip_name(&self, info: &ManifestAppInfo) -> String {
        self.apple
            .app_clip
            .as_ref()
            .and_then(|c| c.name.clone())
            .unwrap_or_else(|| self.resolved_name(info))
    }

    /// Resolved iOS App Clip bundle ID (defaults to `<parent_bundle_id>.Clip`).
    #[must_use]
    pub fn resolved_app_clip_id(&self, info: &ManifestAppInfo) -> String {
        self.apple
            .app_clip
            .as_ref()
            .and_then(|c| c.id.clone())
            .unwrap_or_else(|| format!("{}.Clip", self.resolved_id(info)))
    }

    /// Resolved iOS App Clip executable name (defaults to `<parent_executable>Clip`).
    #[must_use]
    pub fn resolved_app_clip_executable(&self, info: &ManifestAppInfo) -> String {
        self.apple
            .app_clip
            .as_ref()
            .and_then(|c| c.executable.clone())
            .unwrap_or_else(|| format!("{}Clip", self.resolved_executable(info)))
    }

    /// Emits a complete iOS App Clip XML `Info.plist` (including `NSAppClip` and `NvIosSceneDelegate`).
    #[must_use]
    pub fn emit_ios_app_clip_info_plist(&self, info: &ManifestAppInfo) -> Option<String> {
        apple::emit_ios_app_clip_info_plist(self, info, false)
    }

    /// Emits an iOS Simulator App Clip XML `Info.plist`.
    #[must_use]
    pub fn emit_ios_app_clip_sim_info_plist(&self, info: &ManifestAppInfo) -> Option<String> {
        apple::emit_ios_app_clip_info_plist(self, info, true)
    }

    /// Emits iOS App Clip `.entitlements` XML including `com.apple.developer.parent-application-identifiers`
    /// and `com.apple.developer.associated-domains`, expanding `$(AppIdentifierPrefix)` with the
    /// resolved team ID (used by direct `codesign --entitlements` flows such as iOS Simulator).
    #[must_use]
    pub fn emit_ios_app_clip_entitlements_plist_with_team(
        &self,
        info: &ManifestAppInfo,
        team_id: Option<&str>,
    ) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref());
        apple::emit_ios_app_clip_entitlements_plist(self, info, team)
    }

    /// Emits iOS App Clip `.entitlements` XML for Xcode projects (`.xcodeproj` / `xcodebuild`),
    /// preserving `$(AppIdentifierPrefix)` verbatim as required by Xcode's App Clip entitlements
    /// validation and automatic provisioning.
    #[must_use]
    pub fn emit_ios_app_clip_entitlements_plist_for_xcode(
        &self,
        info: &ManifestAppInfo,
    ) -> Option<String> {
        apple::emit_ios_app_clip_entitlements_plist(self, info, None)
    }

    /// Emits `.well-known/apple-app-site-association` JSON when `[apple.app_clip]` or
    /// `applinks:` associated domains are configured and a team ID is available.
    #[must_use]
    pub fn emit_apple_app_site_association(
        &self,
        info: &ManifestAppInfo,
        team_id: Option<&str>,
    ) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref())?;
        apple::emit_apple_app_site_association(self, info, team)
    }

    /// Emits a Safari Smart App Banner `<meta name="apple-itunes-app" ...>` tag when
    /// `[apple].app_store_id` is configured (including App Clip metadata when `[apple.app_clip]`
    /// is also present).
    #[must_use]
    pub fn emit_apple_smart_app_banner_meta(&self, info: &ManifestAppInfo) -> Option<String> {
        apple::emit_apple_smart_app_banner_meta(self, info)
    }

    /// Emits `.well-known/assetlinks.json` when both `[[android.app_links]]` and
    /// `[android].sha256_cert_fingerprints` are configured.
    #[must_use]
    pub fn emit_android_asset_links(&self, info: &ManifestAppInfo) -> Option<String> {
        android::emit_android_asset_links(self, info)
    }

    /// Resolved Android `applicationId` / Java & Kotlin package identifier.
    ///
    /// Strictly validates explicit `[app].id` (requires `>= 2` dot-separated segments, each starting
    /// with `[A-Za-z]` and avoiding Java/Kotlin keywords) and sanitizes fallback `lib_name` segments.
    pub fn resolved_android_id(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        if let Some(explicit) = &self.app.id {
            return validate_android_package_id(explicit);
        }
        let fallback = sanitize_android_package_id(&self.resolved_id(info));
        validate_android_package_id(&fallback)
    }

    /// Emits a complete Android `AndroidManifest.xml` (Compose / AGP form).
    ///
    /// Fails if `[android.updater].distribution = "play"` (default) and
    /// `REQUEST_INSTALL_PACKAGES` is declared.
    pub fn emit_android_manifest_xml(
        &self,
        info: &ManifestAppInfo,
    ) -> Result<String, ManifestError> {
        android::emit_android_manifest_xml(self, info, AndroidShell::Compose)
    }

    /// Emits a complete Android `AndroidManifest.xml` tailored for `view` (`aapt2`) or `compose` (AGP).
    ///
    /// Fails if `[android.updater].distribution = "play"` (default) and
    /// `REQUEST_INSTALL_PACKAGES` is declared.
    pub fn emit_android_manifest_xml_for(
        &self,
        info: &ManifestAppInfo,
        shell: AndroidShell,
    ) -> Result<String, ManifestError> {
        android::emit_android_manifest_xml(self, info, shell)
    }

    /// Emits a complete MSIX `AppxManifest.xml` for a full-trust desktop app whose entry
    /// executable inside the package is `executable` (e.g. `"nativeview-windows-shell.exe"`),
    /// built for `arch`. Capabilities come from `[permissions]` plus `[windows.capabilities]`;
    /// logos are the [`WINDOWS_LOGOS`] files.
    #[must_use]
    pub fn emit_windows_appxmanifest(
        &self,
        info: &ManifestAppInfo,
        executable: &str,
        arch: WindowsArch,
    ) -> String {
        super::windows::emit_windows_appxmanifest(self, info, executable, arch)
    }

    /// Emits a freedesktop `.desktop` entry file for Linux desktop / AppImage packaging.
    #[must_use]
    pub fn emit_linux_desktop_entry(
        &self,
        info: &ManifestAppInfo,
        executable: &str,
        icon_name: &str,
    ) -> String {
        super::linux::emit_linux_desktop_entry(self, info, executable, icon_name)
    }

    /// Emits a Manifest V3 browser extension `manifest.json` (always including `'wasm-unsafe-eval'` CSP).
    pub fn emit_web_mv3_manifest_json(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        web::emit_web_mv3_manifest_json(self, info)
    }

    /// Emits a Web App (PWA) `manifest.webmanifest` JSON document, including `background_color`
    /// and `theme_color` when `[app.splash]` is configured.
    pub fn emit_web_pwa_manifest_json(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        web::emit_web_pwa_manifest_json(self, info)
    }
}
