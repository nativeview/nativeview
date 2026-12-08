//! Pure-Rust showcase catalog, runtime `NVIP` v1 pack builder, `IconRegistry` mount, and UI
//! state presets shared across Skia desktop and Web/WASM.

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_icons::{IconFlags, IconPack, IconPackBuilder, IconRegistry, OwnedIconPack};
use nativeview_svg::SvgPicture;
use nativeview_ui::IconSize;

/// Collection prefix for the runtime-built `NVIP` v1 showcase pack.
pub const SHOWCASE_PREFIX: &str = "showcase";

/// Static descriptor for one icon staged into the runtime `NVIP` v1 pack.
#[derive(Debug, Clone, Copy)]
pub struct IconCatalogItem {
    /// Short icon name inside the `"showcase"` pack (e.g. `"arrow-right"`).
    pub name: &'static str,
    /// Full canonical `"showcase:<name>"` identifier resolved through `IconRegistry`.
    pub full_id: &'static str,
    /// Accessible label bound onto the `Icon` node.
    pub label: &'static str,
    /// `data-testid` bound directly onto the rendered `<svg>` `Icon` leaf node.
    pub svg_test_id: &'static str,
    /// `data-testid` bound onto the card container.
    pub card_test_id: &'static str,
    /// Icon metadata flags (`IconFlags::NONE` or `IconFlags::MIRROR_RTL`).
    pub flags: IconFlags,
    /// 24x24 stroked SVG path strings (`currentColor`, `stroke-width="2"`).
    pub paths: &'static [&'static str],
}

impl IconCatalogItem {
    /// Returns `true` if this icon sets `IconFlags::MIRROR_RTL`.
    #[must_use]
    pub const fn mirror_rtl(&self) -> bool {
        self.flags.mirror_rtl()
    }
}

/// All 8 vector icons included in the showcase pack: 4 non-directional + 4 `MIRROR_RTL`.
pub const CATALOG: [IconCatalogItem; 8] = [
    IconCatalogItem {
        name: "search",
        full_id: "showcase:search",
        label: "Search",
        svg_test_id: "icon-svg-search",
        card_test_id: "icon-card-search",
        flags: IconFlags::NONE,
        paths: &[
            "M18.5 11 A7.5 7.5 0 1 1 3.5 11 A7.5 7.5 0 1 1 18.5 11 Z",
            "M21 21 L16.35 16.35",
        ],
    },
    IconCatalogItem {
        name: "star",
        full_id: "showcase:star",
        label: "Star",
        svg_test_id: "icon-svg-star",
        card_test_id: "icon-card-star",
        flags: IconFlags::NONE,
        paths: &[
            "M12 2 L15.09 8.26 L22 9.27 L17 14.14 L18.18 21.02 L12 17.77 L5.82 21.02 L7 14.14 L2 9.27 L8.91 8.26 Z",
        ],
    },
    IconCatalogItem {
        name: "bell",
        full_id: "showcase:bell",
        label: "Bell",
        svg_test_id: "icon-svg-bell",
        card_test_id: "icon-card-bell",
        flags: IconFlags::NONE,
        paths: &[
            "M18 8 A6 6 0 0 0 6 8 C6 15 3 17 3 17 H21 C21 17 18 15 18 8",
            "M10.3 21 A1.94 1.94 0 0 0 13.7 21",
        ],
    },
    IconCatalogItem {
        name: "settings",
        full_id: "showcase:settings",
        label: "Settings",
        svg_test_id: "icon-svg-settings",
        card_test_id: "icon-card-settings",
        flags: IconFlags::NONE,
        paths: &[
            "M15 12 A3 3 0 1 1 9 12 A3 3 0 1 1 15 12 Z",
            "M12.22 2 h-.44 a2 2 0 0 0 -2 2 v.18 a2 2 0 0 1 -1 1.73 l-.43 .25 a2 2 0 0 1 -2 0 l-.15 -.08 a2 2 0 0 0 -2.73 .73 l-.22 .38 a2 2 0 0 0 .73 2.73 l.15 .1 a2 2 0 0 1 1 1.72 v.51 a2 2 0 0 1 -1 1.74 l-.15 .09 a2 2 0 0 0 -.73 2.73 l.22 .38 a2 2 0 0 0 2.73 .73 l.15 -.08 a2 2 0 0 1 2 0 l.43 .25 a2 2 0 0 1 1 1.73 V20 a2 2 0 0 0 2 2 h.44 a2 2 0 0 0 2 -2 v-.18 a2 2 0 0 1 1 -1.73 l.43 -.25 a2 2 0 0 1 2 0 l.15 .08 a2 2 0 0 0 2.73 -.73 l.22 -.39 a2 2 0 0 0 -.73 -2.73 l-.15 -.08 a2 2 0 0 1 -1 -1.74 v-.5 a2 2 0 0 1 1 -1.74 l.15 -.09 a2 2 0 0 0 .73 -2.73 l-.22 -.38 a2 2 0 0 0 -2.73 -.73 l-.15 .08 a2 2 0 0 1 -2 0 l-.43 -.25 a2 2 0 0 1 -1 -1.73 V4 a2 2 0 0 0 -2 -2 z",
        ],
    },
    IconCatalogItem {
        name: "arrow-right",
        full_id: "showcase:arrow-right",
        label: "Arrow Right",
        svg_test_id: "icon-svg-arrow-right",
        card_test_id: "icon-card-arrow-right",
        flags: IconFlags::MIRROR_RTL,
        paths: &["M4 12 H19", "M13 6 L19 12 L13 18"],
    },
    IconCatalogItem {
        name: "chevron-right",
        full_id: "showcase:chevron-right",
        label: "Chevron Right",
        svg_test_id: "icon-svg-chevron-right",
        card_test_id: "icon-card-chevron-right",
        flags: IconFlags::MIRROR_RTL,
        paths: &["M9 5 L16 12 L9 19"],
    },
    IconCatalogItem {
        name: "reply",
        full_id: "showcase:reply",
        label: "Reply",
        svg_test_id: "icon-svg-reply",
        card_test_id: "icon-card-reply",
        flags: IconFlags::MIRROR_RTL,
        paths: &["M9 17 L4 12 L9 7", "M20 18 V14 A4 4 0 0 0 16 10 H4"],
    },
    IconCatalogItem {
        name: "log-out",
        full_id: "showcase:log-out",
        label: "Log Out",
        svg_test_id: "icon-svg-log-out",
        card_test_id: "icon-card-log-out",
        flags: IconFlags::MIRROR_RTL,
        paths: &[
            "M9 21 H5 A2 2 0 0 1 3 19 V5 A2 2 0 0 1 5 3 H9",
            "M16 17 L21 12 L16 7",
            "M21 12 H9",
        ],
    },
];

/// Interactive icon size presets (`16px`, `24px`, `36px`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShowcaseSize {
    Px16,
    #[default]
    Px24,
    Px36,
}

impl ShowcaseSize {
    pub const ALL: [Self; 3] = [Self::Px16, Self::Px24, Self::Px36];

    #[must_use]
    pub const fn px(self) -> f32 {
        match self {
            Self::Px16 => 16.0,
            Self::Px24 => 24.0,
            Self::Px36 => 36.0,
        }
    }

    #[must_use]
    pub const fn icon_size(self) -> IconSize {
        IconSize::Px(self.px())
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Px16 => "16px",
            Self::Px24 => "24px",
            Self::Px36 => "36px",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Px16 => "size-btn-16",
            Self::Px24 => "size-btn-24",
            Self::Px36 => "size-btn-36",
        }
    }
}

/// Interactive tint color swatches (`Cyan`, `Amber`, `Rose`, `Emerald`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShowcaseSwatch {
    #[default]
    Cyan,
    Amber,
    Rose,
    Emerald,
}

impl ShowcaseSwatch {
    pub const ALL: [Self; 4] = [Self::Cyan, Self::Amber, Self::Rose, Self::Emerald];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cyan => "Cyan",
            Self::Amber => "Amber",
            Self::Rose => "Rose",
            Self::Emerald => "Emerald",
        }
    }

    #[must_use]
    pub const fn rgba(self) -> ColorRgba {
        match self {
            Self::Cyan => ColorRgba::rgb(56, 189, 248),
            Self::Amber => ColorRgba::rgb(251, 191, 36),
            Self::Rose => ColorRgba::rgb(251, 113, 133),
            Self::Emerald => ColorRgba::rgb(52, 211, 153),
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Cyan => "swatch-btn-cyan",
            Self::Amber => "swatch-btn-amber",
            Self::Rose => "swatch-btn-rose",
            Self::Emerald => "swatch-btn-emerald",
        }
    }
}

/// Runtime-constructed `NVIP` v1 pack mounted into a scoped [`IconRegistry`].
pub struct ShowcasePack {
    owned: OwnedIconPack,
    registry: Arc<IconRegistry>,
    pack_hash: u64,
    resolved_count: usize,
}

impl ShowcasePack {
    /// Builds the `NVIP` v1 binary pack via [`IconPackBuilder`], verifies it via [`IconPack::parse`],
    /// wraps it in [`OwnedIconPack::from_bytes`], and mounts it into a fresh [`IconRegistry`].
    pub fn build() -> Result<Self, String> {
        let mut builder = IconPackBuilder::new(SHOWCASE_PREFIX)
            .license_spdx("MIT")
            .author("NativeView")
            .version("1.0.0");

        for item in CATALOG {
            let pic = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, item.paths);
            builder
                .add_icon(item.name, &pic, item.flags)
                .map_err(|err| format!("stage icon `{}`: {err}", item.name))?;
        }

        let bytes = builder
            .build()
            .map_err(|err| format!("build NVIP pack: {err}"))?;
        let parsed = IconPack::parse(&bytes).map_err(|err| format!("parse NVIP pack: {err}"))?;
        let pack_hash = parsed.header().pack_hash;

        let owned = OwnedIconPack::from_bytes(bytes)
            .map_err(|err| format!("create OwnedIconPack: {err}"))?;
        let registry = Arc::new(IconRegistry::new());
        registry.mount_pack(owned.clone());

        let resolved_count = CATALOG
            .iter()
            .filter(|item| registry.resolve(item.full_id).is_some())
            .count();

        Ok(Self {
            owned,
            registry,
            pack_hash,
            resolved_count,
        })
    }

    /// Returns the mounted scoped [`IconRegistry`].
    #[must_use]
    pub fn registry(&self) -> Arc<IconRegistry> {
        Arc::clone(&self.registry)
    }

    /// Returns the total encoded `NVIP` v1 byte length.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.owned.byte_len()
    }

    /// Returns the XXH64 integrity digest sealed into the `NVIP` v1 header.
    #[must_use]
    pub const fn pack_hash(&self) -> u64 {
        self.pack_hash
    }

    /// Returns the number of catalog icons resolved through [`IconRegistry`].
    #[must_use]
    pub const fn resolved_count(&self) -> usize {
        self.resolved_count
    }

    /// Borrows the underlying zero-copy [`IconPack`] reader.
    #[must_use]
    pub fn as_pack(&self) -> IconPack<'_> {
        self.owned.as_pack()
    }

    /// Computes fuzzy typo suggestions via [`IconPack::suggest`] (Levenshtein distance <= 3) for a
    /// non-empty normalized query.
    #[must_use]
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<String> {
        let trimmed = query.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Vec::new();
        }
        let mut buf = [0u8; 128];
        for (dst, &b) in buf.iter_mut().zip(trimmed.as_bytes()) {
            *dst = b.to_ascii_lowercase();
        }
        let Ok(lower) = core::str::from_utf8(&buf[..trimmed.len()]) else {
            return Vec::new();
        };
        self.owned
            .as_pack()
            .suggest(lower, limit)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}

/// Returns `true` when `icon_name` matches the active filter query (case-insensitive substring).
#[must_use]
pub fn matches_query(icon_name: &str, query: &str) -> bool {
    let needle = query.trim().as_bytes();
    if needle.is_empty() {
        return true;
    }
    icon_name
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Counts how many catalog icons match `query`.
#[must_use]
pub fn matching_icon_count(query: &str) -> usize {
    CATALOG
        .iter()
        .filter(|item| matches_query(item.name, query))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_nvip_pack_and_resolves_all_eight_icons() {
        let pack = ShowcasePack::build().expect("build showcase pack");
        assert_eq!(pack.resolved_count(), CATALOG.len());
        assert!(pack.byte_len() > 256, "NVIP pack must contain encoded vector blobs");
        assert_ne!(pack.pack_hash(), 0, "NVIP pack must be XXH64-sealed");

        let borrowed = pack.as_pack();
        assert_eq!(borrowed.prefix(), SHOWCASE_PREFIX);
        assert_eq!(borrowed.len(), 8);

        let reg = pack.registry();
        for item in CATALOG {
            let resolved = reg.resolve(item.full_id).expect("resolve icon");
            assert_eq!(
                resolved.mirror_rtl(),
                item.mirror_rtl(),
                "mirror_rtl mismatch for {}",
                item.name
            );
            assert!(
                resolved.picture.shape_count() >= 1,
                "icon {} must have shapes",
                item.name
            );
            assert!(
                resolved.picture.has_current_color(),
                "icon {} must use currentColor for tinting",
                item.name
            );
        }
    }

    #[test]
    fn fuzzy_suggest_handles_typos_deterministically() {
        let pack = ShowcasePack::build().expect("build showcase pack");
        assert_eq!(pack.suggest("serch", 2), vec!["search"]);
        assert_eq!(pack.suggest("SERCH", 2), vec!["search"]);
        assert_eq!(pack.suggest("arow-right", 2), vec!["arrow-right"]);
        assert_eq!(pack.suggest("rply", 2), vec!["reply", "bell"]);
        assert_eq!(pack.suggest("rply", 1), vec!["reply"]);
        assert!(pack.suggest("   ", 2).is_empty());
        assert_eq!(matching_icon_count("serch"), 0);
        assert_eq!(matching_icon_count("right"), 2);
        assert_eq!(matching_icon_count(""), 8);
    }

    #[test]
    fn icon_pack_builder_deduplicates_identical_picture_blobs() {
        let base_pack = ShowcasePack::build().expect("base showcase pack");
        let base_words = base_pack.as_pack().header().blob_word_count;

        let mut dedup_builder = IconPackBuilder::new(SHOWCASE_PREFIX);
        for item in CATALOG {
            let pic = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, item.paths);
            dedup_builder
                .add_icon(item.name, &pic, item.flags)
                .expect("add icon");
        }
        // Add an alias with identical vector geometry to `search`.
        let search_alias = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, CATALOG[0].paths);
        dedup_builder
            .add_icon("find", &search_alias, IconFlags::NONE)
            .expect("add alias");
        let bytes = dedup_builder.build().expect("build dedup pack");
        let parsed = IconPack::parse(&bytes).expect("parse dedup pack");
        assert_eq!(parsed.len(), CATALOG.len() + 1);
        assert_eq!(
            parsed.header().blob_word_count,
            base_words,
            "identical alias icon must share the existing blob slice"
        );
    }
}
