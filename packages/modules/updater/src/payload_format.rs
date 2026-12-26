//! Typed [`PayloadFormat`] parsing, URL suffix inference, and installer classification.

use crate::spec::PayloadFormat;

impl PayloadFormat {
    /// Parses a manifest `format` field case-insensitively without heap allocations.
    #[must_use]
    pub fn parse_manifest_format(raw: &str) -> Self {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("raw")
            || s.eq_ignore_ascii_case("raw_binary")
            || s.eq_ignore_ascii_case("raw-binary")
            || s.eq_ignore_ascii_case("binary")
            || s.eq_ignore_ascii_case("bin")
        {
            Self::RawBinary
        } else if s.eq_ignore_ascii_case("tar.zst")
            || s.eq_ignore_ascii_case("tar_zst")
            || s.eq_ignore_ascii_case("tar-zst")
            || s.eq_ignore_ascii_case("tarzst")
            || s.eq_ignore_ascii_case("tzst")
        {
            Self::TarZst
        } else if s.eq_ignore_ascii_case("zip") {
            Self::Zip
        } else if s.eq_ignore_ascii_case("appimage") || s.eq_ignore_ascii_case("app_image") {
            Self::AppImage
        } else if s.eq_ignore_ascii_case("dmg") {
            Self::Dmg
        } else if s.eq_ignore_ascii_case("pkg") {
            Self::Pkg
        } else if s.eq_ignore_ascii_case("msix")
            || s.eq_ignore_ascii_case("msixbundle")
            || s.eq_ignore_ascii_case("appinstaller")
        {
            Self::Msix
        } else if s.eq_ignore_ascii_case("deb") {
            Self::Deb
        } else if s.eq_ignore_ascii_case("rpm") {
            Self::Rpm
        } else if s.eq_ignore_ascii_case("exe_installer")
            || s.eq_ignore_ascii_case("exe-installer")
            || s.eq_ignore_ascii_case("installer")
            || s.eq_ignore_ascii_case("msi")
            || s.eq_ignore_ascii_case("nsis")
        {
            Self::ExeInstaller
        } else {
            Self::Unknown
        }
    }

    /// Infers a [`PayloadFormat`] safely from the path suffix of `url` (ignoring query/fragment).
    #[must_use]
    pub fn infer_from_url(url: &str) -> Self {
        let stripped = url
            .split('#')
            .next()
            .unwrap_or(url)
            .split('?')
            .next()
            .unwrap_or(url);
        let file = stripped.rsplit('/').next().unwrap_or(stripped);
        if ends_with_ignore_ascii_case(file, ".tar.zst")
            || ends_with_ignore_ascii_case(file, ".tzst")
        {
            Self::TarZst
        } else if ends_with_ignore_ascii_case(file, ".zip") {
            Self::Zip
        } else if ends_with_ignore_ascii_case(file, ".appimage") {
            Self::AppImage
        } else if ends_with_ignore_ascii_case(file, ".dmg") {
            Self::Dmg
        } else if ends_with_ignore_ascii_case(file, ".pkg") {
            Self::Pkg
        } else if ends_with_ignore_ascii_case(file, ".msix")
            || ends_with_ignore_ascii_case(file, ".msixbundle")
            || ends_with_ignore_ascii_case(file, ".appinstaller")
        {
            Self::Msix
        } else if ends_with_ignore_ascii_case(file, ".deb") {
            Self::Deb
        } else if ends_with_ignore_ascii_case(file, ".rpm") {
            Self::Rpm
        } else if ends_with_ignore_ascii_case(file, ".msi")
            || ends_with_ignore_ascii_case(file, "-setup.exe")
            || ends_with_ignore_ascii_case(file, "_setup.exe")
            || ends_with_ignore_ascii_case(file, "-installer.exe")
            || ends_with_ignore_ascii_case(file, "_installer.exe")
            || ends_with_ignore_ascii_case(file, "setup.exe")
        {
            Self::ExeInstaller
        } else if ends_with_ignore_ascii_case(file, ".bin")
            || ends_with_ignore_ascii_case(file, ".exe")
            || ends_with_ignore_ascii_case(file, ".wasm")
        {
            Self::RawBinary
        } else {
            Self::Unknown
        }
    }

    /// Resolves a [`PayloadFormat`] preferring an explicit manifest `format` field and falling
    /// back safely to URL extension inference only when `explicit` is absent or empty.
    #[must_use]
    pub fn resolve(explicit: Option<&str>, url: &str) -> Self {
        match explicit.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => Self::parse_manifest_format(raw),
            None => Self::infer_from_url(url),
        }
    }

    /// Returns `true` for OS installer container formats that must NEVER be written over a live
    /// binary by desktop swap appliers.
    #[must_use]
    pub const fn is_installer_only(self) -> bool {
        matches!(
            self,
            Self::Dmg | Self::Pkg | Self::Msix | Self::Deb | Self::Rpm | Self::ExeInstaller
        )
    }
}

#[inline]
fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    let hb = haystack.as_bytes();
    let sb = suffix.as_bytes();
    hb.len() >= sb.len() && hb[hb.len() - sb.len()..].eq_ignore_ascii_case(sb)
}
