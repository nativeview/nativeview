//! Declarative `[build]` section of `nativeview.toml` (`#[serde(deny_unknown_fields)]`)
//! controlling embedded `wire` pairing, linking mode, and size-optimization profile defaults.

use serde::Deserialize;

use super::ManifestError;

/// Controls whether `nativeview-runtime` is compiled with its default `wire` pairing feature.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WireMode {
    /// Enabled for debug builds, `nv dev`, and `--pair-only` / `--pair-uri` / `--pair-dev`;
    /// disabled for standalone `--release` builds.
    #[default]
    Auto,
    /// Always compile `nativeview-runtime` with `wire` enabled (`true` in TOML / `--wire on`).
    Enabled,
    /// Always compile `nativeview-runtime` with `--no-default-features` (`false` in TOML / `--wire off`).
    Disabled,
}

impl WireMode {
    /// Parses the `--wire <auto|on|off>` CLI override flag.
    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("on") {
            Ok(Self::Enabled)
        } else if trimmed.eq_ignore_ascii_case("off") {
            Ok(Self::Disabled)
        } else {
            Err(format!("invalid --wire '{raw}' (expected one of: auto, on, off)"))
        }
    }

    /// Resolves whether `nativeview-runtime`'s `wire` feature is enabled for a build.
    #[must_use]
    pub const fn resolve(self, release: bool, is_dev_or_pair: bool) -> bool {
        match self {
            Self::Enabled => true,
            Self::Disabled => false,
            Self::Auto => !release || is_dev_or_pair,
        }
    }

    /// Returns the canonical lowercase CLI spelling (`"auto"`, `"on"`, or `"off"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Enabled => "on",
            Self::Disabled => "off",
        }
    }
}

/// Controls how the Rust app library is linked into the host shell (`[build].link`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LinkMode {
    /// Target-appropriate default linking strategy.
    #[default]
    Auto,
    /// Statically link the Rust app into the host binary (Phase 2).
    Static,
    /// Dynamically load the Rust app `cdylib` at runtime.
    Dynamic,
}

impl LinkMode {
    /// Parses a `[build].link` string (`"auto"`, `"static"`, or `"dynamic"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        match raw.trim() {
            "auto" => Ok(Self::Auto),
            "static" => Ok(Self::Static),
            "dynamic" => Ok(Self::Dynamic),
            other => Err(ManifestError::InvalidField {
                field: "build.link",
                reason: format!("invalid value '{other}' (expected \"auto\", \"static\", or \"dynamic\")"),
            }),
        }
    }

    /// Parses the `--link <auto|static|dynamic>` CLI override flag.
    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("static") {
            Ok(Self::Static)
        } else if trimmed.eq_ignore_ascii_case("dynamic") {
            Ok(Self::Dynamic)
        } else {
            Err(format!("invalid --link '{raw}' (expected one of: auto, static, dynamic)"))
        }
    }

    /// Returns the canonical lowercase spelling (`"auto"`, `"static"`, or `"dynamic"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Static => "static",
            Self::Dynamic => "dynamic",
        }
    }
}

/// Controls whether release builds use standard `release` or size-optimized `nv-size` / `MinSizeRel`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SizeProfileMode {
    /// `min-size` for size-first targets (`wasm-guest`, future `ios-clip`); `release` elsewhere.
    #[default]
    Auto,
    /// Standard Cargo `--release` + CMake `Release` profile.
    Release,
    /// Size-optimized Cargo `nv-size` + CMake `MinSizeRel` + linker dead-strip profile.
    MinSize,
}

impl SizeProfileMode {
    /// Parses a `[build].size_profile` string (`"auto"`, `"release"`, or `"min-size"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        match raw.trim() {
            "auto" => Ok(Self::Auto),
            "release" => Ok(Self::Release),
            "min-size" => Ok(Self::MinSize),
            other => Err(ManifestError::InvalidField {
                field: "build.size_profile",
                reason: format!("invalid value '{other}' (expected \"auto\", \"release\", or \"min-size\")"),
            }),
        }
    }

    /// Resolves whether the size-optimized (`nv-size` / `MinSizeRel`) profile is active.
    ///
    /// Debug builds (`!release`) always stay on the debug profile; `--size-opt` forces `min-size`
    /// on any release build regardless of `[build].size_profile`.
    #[must_use]
    pub const fn resolve_size_opt(
        self,
        release: bool,
        cli_size_opt: bool,
        auto_min_size_target: bool,
    ) -> bool {
        if !release {
            return false;
        }
        if cli_size_opt {
            return true;
        }
        match self {
            Self::Auto => auto_min_size_target,
            Self::Release => false,
            Self::MinSize => true,
        }
    }

    /// Returns the canonical lowercase spelling (`"auto"`, `"release"`, or `"min-size"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Release => "release",
            Self::MinSize => "min-size",
        }
    }
}

/// Validated `[build]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BuildSection {
    /// Controls embedded `nativeview-runtime` `wire` pairing feature.
    pub wire: WireMode,
    /// Controls app-to-host linking strategy (`auto`, `static`, `dynamic`).
    pub link: LinkMode,
    /// Controls release build optimization profile (`auto`, `release`, `min-size`).
    pub size_profile: SizeProfileMode,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawWireValue {
    Bool(bool),
    Str(String),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawBuildSection {
    wire: Option<RawWireValue>,
    link: Option<String>,
    size_profile: Option<String>,
}

pub(super) fn parse_build_section(raw: RawBuildSection) -> Result<BuildSection, ManifestError> {
    let wire = match raw.wire {
        None => WireMode::Auto,
        Some(RawWireValue::Bool(true)) => WireMode::Enabled,
        Some(RawWireValue::Bool(false)) => WireMode::Disabled,
        Some(RawWireValue::Str(s)) => match s.trim() {
            "auto" => WireMode::Auto,
            other => {
                return Err(ManifestError::InvalidField {
                    field: "build.wire",
                    reason: format!("invalid value '{other}' (expected \"auto\", true, or false)"),
                });
            }
        },
    };
    let link = match raw.link.as_deref() {
        Some(v) => LinkMode::parse(v)?,
        None => LinkMode::Auto,
    };
    let size_profile = match raw.size_profile.as_deref() {
        Some(v) => SizeProfileMode::parse(v)?,
        None => SizeProfileMode::Auto,
    };
    Ok(BuildSection { wire, link, size_profile })
}
