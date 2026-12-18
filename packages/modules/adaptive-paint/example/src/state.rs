//! Pure showcase state, `SystemColor` / `SemanticTone` catalogs, 3-tier precedence resolution,
//! and real `NodeStore` sparse-row inspection for `nativeview-adaptive-paint`.

use nativeview_abi::ColorRgba;
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptivePaint, SemanticTone, SystemColor, TypedStyleAdaptiveExt,
    default_system_fallbacks,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Visual;

/// Preview color-scheme polarity toggled by the user: the canonical [`ColorScheme`] with the
/// showcase's labels from [`SchemeShowcase`].
pub use nativeview_abi::ColorScheme;

/// Showcase toggle, labels and test ids of a preview [`ColorScheme`].
pub trait SchemeShowcase: Copy {
    /// Flips between Light and Dark preview polarity.
    fn toggle(self) -> Self;
    /// Human-readable scheme label.
    fn label(self) -> &'static str;
    /// Stable `data-testid` for the direct mode button.
    fn test_id(self) -> &'static str;
}

impl SchemeShowcase for ColorScheme {
    fn toggle(self) -> Self {
        if self.is_dark() { Self::Light } else { Self::Dark }
    }

    fn label(self) -> &'static str {
        if self.is_dark() { "Dark" } else { "Light" }
    }

    fn test_id(self) -> &'static str {
        if self.is_dark() { "scheme-btn-dark" } else { "scheme-btn-light" }
    }
}

/// Active tier in the 3-tier `AdaptivePaint` resolution hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrecedenceTier {
    /// Tier 1: `*_system != SystemColor::None` wins over `dark_*` and fixed RGBA.
    SystemRole,
    /// Tier 2: `dark_*` is `Some` wins over fixed RGBA (custom Light/Dark pair + `SemanticTone`).
    CustomPair,
    /// Tier 3: plain fixed RGBA in `Visual` / `Typography` (0 `AdaptivePaint` rows).
    FixedRgba,
}

impl PrecedenceTier {
    /// Ordered list of all 3 precedence tiers.
    pub const ALL: [Self; 3] = [Self::SystemRole, Self::CustomPair, Self::FixedRgba];

    /// Short selector label.
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::SystemRole => "1 · SystemColor",
            Self::CustomPair => "2 · Custom Pair",
            Self::FixedRgba => "3 · Fixed RGBA",
        }
    }

    /// Detailed precedence rule summary.
    #[must_use]
    pub const fn rule_label(self) -> &'static str {
        match self {
            Self::SystemRole => "Tier 1: *_system != None wins",
            Self::CustomPair => "Tier 2: dark_* pair wins",
            Self::FixedRgba => "Tier 3: fixed RGBA (0 rows)",
        }
    }

    /// Stable button `data-testid`.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::SystemRole => "tier-btn-system",
            Self::CustomPair => "tier-btn-pair",
            Self::FixedRgba => "tier-btn-fixed",
        }
    }
}

/// Interactive preset exercising every [`SemanticTone`] variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TonePreset {
    pub tone: SemanticTone,
    pub label: &'static str,
    pub test_id: &'static str,
    pub light_bg: ColorRgba,
    pub dark_bg: ColorRgba,
    pub light_fg: ColorRgba,
    pub dark_fg: ColorRgba,
    pub light_border: ColorRgba,
    pub dark_border: ColorRgba,
}

/// All 6 [`SemanticTone`] variants with distinct high-contrast Light and Dark custom pairs.
pub const TONE_PRESETS: [TonePreset; 6] = [
    TonePreset {
        tone: SemanticTone::Default,
        label: "Default",
        test_id: "tone-btn-default",
        light_bg: ColorRgba::rgb(248, 250, 252),
        dark_bg: ColorRgba::rgb(30, 41, 59),
        light_fg: ColorRgba::rgb(15, 23, 42),
        dark_fg: ColorRgba::rgb(241, 245, 249),
        light_border: ColorRgba::rgb(203, 213, 225),
        dark_border: ColorRgba::rgb(71, 85, 105),
    },
    TonePreset {
        tone: SemanticTone::Emphasis,
        label: "Emphasis",
        test_id: "tone-btn-emphasis",
        light_bg: ColorRgba::rgb(241, 245, 249),
        dark_bg: ColorRgba::rgb(39, 39, 42),
        light_fg: ColorRgba::rgb(15, 23, 42),
        dark_fg: ColorRgba::rgb(250, 250, 250),
        light_border: ColorRgba::rgb(148, 163, 184),
        dark_border: ColorRgba::rgb(113, 113, 122),
    },
    TonePreset {
        tone: SemanticTone::Good,
        label: "Good",
        test_id: "tone-btn-good",
        light_bg: ColorRgba::rgb(220, 252, 231),
        dark_bg: ColorRgba::rgb(20, 83, 45),
        light_fg: ColorRgba::rgb(20, 83, 45),
        dark_fg: ColorRgba::rgb(220, 252, 231),
        light_border: ColorRgba::rgb(74, 222, 128),
        dark_border: ColorRgba::rgb(34, 197, 94),
    },
    TonePreset {
        tone: SemanticTone::Warning,
        label: "Warning",
        test_id: "tone-btn-warning",
        light_bg: ColorRgba::rgb(254, 243, 199),
        dark_bg: ColorRgba::rgb(120, 53, 15),
        light_fg: ColorRgba::rgb(120, 53, 15),
        dark_fg: ColorRgba::rgb(254, 243, 199),
        light_border: ColorRgba::rgb(245, 158, 11),
        dark_border: ColorRgba::rgb(251, 191, 36),
    },
    TonePreset {
        tone: SemanticTone::Attention,
        label: "Attention",
        test_id: "tone-btn-attention",
        light_bg: ColorRgba::rgb(254, 226, 226),
        dark_bg: ColorRgba::rgb(127, 29, 29),
        light_fg: ColorRgba::rgb(127, 29, 29),
        dark_fg: ColorRgba::rgb(254, 226, 226),
        light_border: ColorRgba::rgb(248, 113, 113),
        dark_border: ColorRgba::rgb(239, 68, 68),
    },
    TonePreset {
        tone: SemanticTone::Accent,
        label: "Accent",
        test_id: "tone-btn-accent",
        light_bg: ColorRgba::rgb(219, 234, 254),
        dark_bg: ColorRgba::rgb(30, 58, 138),
        light_fg: ColorRgba::rgb(30, 58, 138),
        dark_fg: ColorRgba::rgb(219, 234, 254),
        light_border: ColorRgba::rgb(96, 165, 250),
        dark_border: ColorRgba::rgb(59, 130, 246),
    },
];

/// Looks up the [`TonePreset`] matching `tone`.
#[must_use]
pub const fn tone_preset(tone: SemanticTone) -> TonePreset {
    match tone {
        SemanticTone::Default => TONE_PRESETS[0],
        SemanticTone::Emphasis => TONE_PRESETS[1],
        SemanticTone::Good => TONE_PRESETS[2],
        SemanticTone::Warning => TONE_PRESETS[3],
        SemanticTone::Attention => TONE_PRESETS[4],
        SemanticTone::Accent => TONE_PRESETS[5],
    }
}

/// One `SystemColor` role displayed in the interactive swatch gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwatchRole {
    pub role: SystemColor,
    pub name: &'static str,
    pub group: &'static str,
    pub card_test_id: &'static str,
    pub chip_test_id: &'static str,
}

/// 10 representative `SystemColor` roles covering surfaces, labels, borders, accent, and status.
pub const SWATCH_ROLES: [SwatchRole; 10] = [
    SwatchRole {
        role: SystemColor::SurfaceBase,
        name: "SurfaceBase",
        group: "Surface",
        card_test_id: "swatch-card-surface-base",
        chip_test_id: "swatch-chip-surface-base",
    },
    SwatchRole {
        role: SystemColor::SurfaceElevated,
        name: "SurfaceElevated",
        group: "Surface",
        card_test_id: "swatch-card-surface-elevated",
        chip_test_id: "swatch-chip-surface-elevated",
    },
    SwatchRole {
        role: SystemColor::SurfaceSubtle,
        name: "SurfaceSubtle",
        group: "Surface",
        card_test_id: "swatch-card-surface-subtle",
        chip_test_id: "swatch-chip-surface-subtle",
    },
    SwatchRole {
        role: SystemColor::LabelPrimary,
        name: "LabelPrimary",
        group: "Label",
        card_test_id: "swatch-card-label-primary",
        chip_test_id: "swatch-chip-label-primary",
    },
    SwatchRole {
        role: SystemColor::LabelSecondary,
        name: "LabelSecondary",
        group: "Label",
        card_test_id: "swatch-card-label-secondary",
        chip_test_id: "swatch-chip-label-secondary",
    },
    SwatchRole {
        role: SystemColor::BorderSubtle,
        name: "BorderSubtle",
        group: "Border",
        card_test_id: "swatch-card-border-subtle",
        chip_test_id: "swatch-chip-border-subtle",
    },
    SwatchRole {
        role: SystemColor::Accent,
        name: "Accent",
        group: "Accent",
        card_test_id: "swatch-card-accent",
        chip_test_id: "swatch-chip-accent",
    },
    SwatchRole {
        role: SystemColor::Success,
        name: "Success",
        group: "Status",
        card_test_id: "swatch-card-success",
        chip_test_id: "swatch-chip-success",
    },
    SwatchRole {
        role: SystemColor::Warning,
        name: "Warning",
        group: "Status",
        card_test_id: "swatch-card-warning",
        chip_test_id: "swatch-chip-warning",
    },
    SwatchRole {
        role: SystemColor::Danger,
        name: "Danger",
        group: "Status",
        card_test_id: "swatch-card-danger",
        chip_test_id: "swatch-chip-danger",
    },
];

/// Custom Light/Dark brand pair card colors.
pub const BRAND_LIGHT_BG: ColorRgba = ColorRgba::rgb(238, 242, 255);
pub const BRAND_DARK_BG: ColorRgba = ColorRgba::rgb(30, 27, 75);
pub const BRAND_LIGHT_FG: ColorRgba = ColorRgba::rgb(49, 46, 129);
pub const BRAND_DARK_FG: ColorRgba = ColorRgba::rgb(224, 231, 255);
pub const BRAND_LIGHT_BORDER: ColorRgba = ColorRgba::rgb(129, 140, 248);
pub const BRAND_DARK_BORDER: ColorRgba = ColorRgba::rgb(99, 102, 241);

/// Fixed RGBA control card colors (intentionally identical in Light and Dark, 0 `AdaptivePaint` rows).
pub const FIXED_CARD_BG: ColorRgba = ColorRgba::rgb(30, 41, 59);
pub const FIXED_CARD_FG: ColorRgba = ColorRgba::rgb(248, 250, 252);
pub const FIXED_CARD_MUTED: ColorRgba = ColorRgba::rgb(203, 213, 225);
pub const FIXED_CARD_BORDER: ColorRgba = ColorRgba::rgb(245, 158, 11);

/// Fixed RGBA colors used when the Precedence Sandbox switches to Tier 3.
pub const SANDBOX_FIXED_BG: ColorRgba = ColorRgba::rgb(51, 65, 85);
pub const SANDBOX_FIXED_FG: ColorRgba = ColorRgba::rgb(248, 250, 252);
pub const SANDBOX_FIXED_BORDER: ColorRgba = ColorRgba::rgb(148, 163, 184);

/// Formats a `ColorRgba` as `#RRGGBB`.
#[must_use]
pub fn format_hex(color: ColorRgba) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

/// Returns the readable short name of a [`SystemColor`] variant.
#[must_use]
pub const fn system_color_name(role: SystemColor) -> &'static str {
    match role {
        SystemColor::None => "None",
        SystemColor::SurfaceCanvas => "SurfaceCanvas",
        SystemColor::SurfaceBase => "SurfaceBase",
        SystemColor::SurfaceElevated => "SurfaceElevated",
        SystemColor::SurfaceSubtle => "SurfaceSubtle",
        SystemColor::LabelPrimary => "LabelPrimary",
        SystemColor::LabelSecondary => "LabelSecondary",
        SystemColor::LabelTertiary => "LabelTertiary",
        SystemColor::BorderSubtle => "BorderSubtle",
        SystemColor::BorderStrong => "BorderStrong",
        SystemColor::Accent => "Accent",
        SystemColor::OnAccent => "OnAccent",
        SystemColor::AccentSubtle => "AccentSubtle",
        SystemColor::Success => "Success",
        SystemColor::Warning => "Warning",
        SystemColor::Danger => "Danger",
        SystemColor::Info => "Info",
    }
}

/// Returns the readable short name of a [`SemanticTone`] variant.
#[must_use]
pub const fn semantic_tone_name(tone: SemanticTone) -> &'static str {
    match tone {
        SemanticTone::Default => "Default",
        SemanticTone::Emphasis => "Emphasis",
        SemanticTone::Accent => "Accent",
        SemanticTone::Good => "Good",
        SemanticTone::Warning => "Warning",
        SemanticTone::Attention => "Attention",
    }
}

/// Returns an [`AdaptiveColor`] for `role` that keeps `bg_system = role` and `dark_bg = Some(dark)`
/// in the sparse `AdaptivePaint` row while driving Light or Dark preview painting on Skia and Web.
#[must_use]
pub const fn preview_system(role: SystemColor, scheme: ColorScheme) -> AdaptiveColor {
    match scheme {
        ColorScheme::Light => AdaptiveColor::system(role),
        ColorScheme::Dark => {
            let (_, dark) = default_system_fallbacks(role);
            AdaptiveColor::system_with_fallbacks(role, dark, dark)
        }
    }
}

/// Returns an [`AdaptiveColor`] for a custom Light/Dark pair with [`SemanticTone::Default`].
#[must_use]
pub const fn preview_pair_default(
    light: ColorRgba,
    dark: ColorRgba,
    scheme: ColorScheme,
) -> AdaptiveColor {
    match scheme {
        ColorScheme::Light => AdaptiveColor::pair(light, dark),
        ColorScheme::Dark => AdaptiveColor::pair(dark, dark),
    }
}

/// Returns an [`AdaptiveColor`] for a custom Light/Dark pair carrying `tone`.
#[must_use]
pub const fn preview_pair(
    light: ColorRgba,
    dark: ColorRgba,
    tone: SemanticTone,
    scheme: ColorScheme,
) -> AdaptiveColor {
    match scheme {
        ColorScheme::Light => AdaptiveColor::pair_with_tone(light, dark, tone),
        ColorScheme::Dark => AdaptiveColor::pair_with_tone(dark, dark, tone),
    }
}

/// Picks a legible foreground color for text rendered on top of `bg`.
#[must_use]
pub const fn contrasting_label(bg: ColorRgba) -> ColorRgba {
    let luma = (bg.r as u32 * 299 + bg.g as u32 * 587 + bg.b as u32 * 114) / 1000;
    if luma >= 145 {
        ColorRgba::rgb(15, 23, 42)
    } else {
        ColorRgba::rgb(248, 250, 252)
    }
}

/// Resolves a node's background color and winning tier directly from real `NodeStore` rows
/// (`Visual` + sparse `AdaptivePaint`) following the exact 3-tier precedence order:
/// 1. `bg_system != SystemColor::None` -> `default_system_fallbacks(bg_system)`
/// 2. `dark_bg` is `Some(dark)` -> Light `Visual::background` vs `dark`
/// 3. Otherwise -> fixed `Visual::background` (0 `AdaptivePaint` rows).
#[must_use]
pub fn resolve_bg_from_store(
    store: &NodeStore,
    node: NodeId,
    scheme: ColorScheme,
) -> (ColorRgba, PrecedenceTier) {
    let base = store
        .try_row::<Visual>(node)
        .map_or(ColorRgba::TRANSPARENT, |v| ColorRgba::from(v.background()));
    if let Some(ap) = store.try_row::<AdaptivePaint>(node) {
        let sys = ap.bg_system();
        if sys != SystemColor::None {
            let (light, dark) = default_system_fallbacks(sys);
            let resolved = match scheme {
                ColorScheme::Light => light,
                ColorScheme::Dark => dark,
            };
            return (resolved, PrecedenceTier::SystemRole);
        }
        if let Some(dark) = ap.dark_bg() {
            let resolved = match scheme {
                ColorScheme::Light => base,
                ColorScheme::Dark => ColorRgba::from(dark),
            };
            return (resolved, PrecedenceTier::CustomPair);
        }
    }
    (base, PrecedenceTier::FixedRgba)
}

/// Snapshot produced by populating and inspecting a real `NodeStore` with the active showcase
/// styles (`SWATCH_ROLES` + Brand pair + Precedence Sandbox + Fixed RGBA Control Card).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreAudit {
    pub total_nodes: usize,
    pub adaptive_rows: usize,
    pub row_bytes: usize,
    pub total_adaptive_bytes: usize,
    pub fixed_node_has_row: bool,
    pub sandbox_has_row: bool,
    pub sandbox_bg_system: SystemColor,
    pub sandbox_bg_tone: SemanticTone,
    pub sandbox_dark_bg: Option<ColorRgba>,
    pub sandbox_resolved_tier: PrecedenceTier,
    pub sandbox_light: ColorRgba,
    pub sandbox_dark: ColorRgba,
    pub sandbox_active: ColorRgba,
}

/// Builds a real `NodeStore`, applies the active `TypedStyleAdaptiveExt` styles for every showcase
/// card, and inspects `store.row_owners::<AdaptivePaint>()` + exact 3-tier resolution.
#[must_use]
pub fn run_store_audit(
    tier: PrecedenceTier,
    selected_role: SystemColor,
    selected_tone: SemanticTone,
    scheme: ColorScheme,
) -> StoreAudit {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let mut children = Vec::with_capacity(SWATCH_ROLES.len() + 3);

    for swatch in SWATCH_ROLES {
        let n = tx.create();
        TypedStyle::new()
            .bg_adaptive(AdaptiveColor::system(swatch.role))
            .apply_to_tx(&mut tx, n);
        children.push(n);
    }

    let brand_node = tx.create();
    TypedStyle::new()
        .bg_adaptive(AdaptiveColor::pair_with_tone(
            BRAND_LIGHT_BG,
            BRAND_DARK_BG,
            selected_tone,
        ))
        .color_adaptive(AdaptiveColor::pair(BRAND_LIGHT_FG, BRAND_DARK_FG))
        .border_adaptive(1.5, AdaptiveColor::pair(BRAND_LIGHT_BORDER, BRAND_DARK_BORDER))
        .apply_to_tx(&mut tx, brand_node);
    children.push(brand_node);

    let preset = tone_preset(selected_tone);
    let sandbox_node = tx.create();
    let sandbox_style = match tier {
        PrecedenceTier::SystemRole => TypedStyle::new()
            .bg_adaptive(AdaptiveColor::system(selected_role))
            .color_adaptive(AdaptiveColor::system(SystemColor::LabelPrimary))
            .border_adaptive(1.5, AdaptiveColor::system(SystemColor::BorderStrong)),
        PrecedenceTier::CustomPair => TypedStyle::new()
            .bg_adaptive(AdaptiveColor::pair_with_tone(
                preset.light_bg,
                preset.dark_bg,
                preset.tone,
            ))
            .color_adaptive(AdaptiveColor::pair_with_tone(
                preset.light_fg,
                preset.dark_fg,
                preset.tone,
            ))
            .border_adaptive(
                1.5,
                AdaptiveColor::pair(preset.light_border, preset.dark_border),
            ),
        PrecedenceTier::FixedRgba => TypedStyle::new()
            .bg_adaptive(AdaptiveColor::fixed(SANDBOX_FIXED_BG))
            .color_adaptive(AdaptiveColor::fixed(SANDBOX_FIXED_FG))
            .border_adaptive(1.5, AdaptiveColor::fixed(SANDBOX_FIXED_BORDER)),
    };
    sandbox_style.apply_to_tx(&mut tx, sandbox_node);
    children.push(sandbox_node);

    let fixed_node = tx.create();
    TypedStyle::new()
        .bg_adaptive(AdaptiveColor::fixed(FIXED_CARD_BG))
        .color_adaptive(AdaptiveColor::fixed(FIXED_CARD_FG))
        .border_adaptive(1.5, AdaptiveColor::fixed(FIXED_CARD_BORDER))
        .apply_to_tx(&mut tx, fixed_node);
    children.push(fixed_node);

    tx.set_children(NodeId::ROOT, &children);
    tx.commit_into(&mut ChangeSet::default());

    let adaptive_rows = store.row_owners::<AdaptivePaint>().len();
    let row_bytes = AdaptivePaint::DESC.words() * core::mem::size_of::<u32>();
    let sandbox_row = store.try_row::<AdaptivePaint>(sandbox_node);
    let (sandbox_light, sandbox_resolved_tier) =
        resolve_bg_from_store(&store, sandbox_node, ColorScheme::Light);
    let (sandbox_dark, _) = resolve_bg_from_store(&store, sandbox_node, ColorScheme::Dark);
    let (sandbox_active, _) = resolve_bg_from_store(&store, sandbox_node, scheme);

    StoreAudit {
        total_nodes: children.len(),
        adaptive_rows,
        row_bytes,
        total_adaptive_bytes: adaptive_rows * row_bytes,
        fixed_node_has_row: store.has::<AdaptivePaint>(fixed_node),
        sandbox_has_row: sandbox_row.is_some(),
        sandbox_bg_system: sandbox_row.map_or(SystemColor::None, |r| r.bg_system()),
        sandbox_bg_tone: sandbox_row.map_or(SemanticTone::Default, |r| r.bg_tone()),
        sandbox_dark_bg: sandbox_row.and_then(|r| r.dark_bg().map(ColorRgba::from)),
        sandbox_resolved_tier,
        sandbox_light,
        sandbox_dark,
        sandbox_active,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_audit_proves_three_tier_precedence_and_zero_fixed_rows() {
        let sys_audit = run_store_audit(
            PrecedenceTier::SystemRole,
            SystemColor::Accent,
            SemanticTone::Emphasis,
            ColorScheme::Dark,
        );
        assert_eq!(sys_audit.total_nodes, 13);
        assert_eq!(sys_audit.adaptive_rows, 12);
        assert_eq!(sys_audit.row_bytes, 16);
        assert_eq!(sys_audit.total_adaptive_bytes, 192);
        assert!(!sys_audit.fixed_node_has_row);
        assert!(sys_audit.sandbox_has_row);
        assert_eq!(sys_audit.sandbox_bg_system, SystemColor::Accent);
        assert_eq!(sys_audit.sandbox_resolved_tier, PrecedenceTier::SystemRole);
        let (acc_l, acc_d) = default_system_fallbacks(SystemColor::Accent);
        assert_eq!(sys_audit.sandbox_light, acc_l);
        assert_eq!(sys_audit.sandbox_dark, acc_d);
        assert_eq!(sys_audit.sandbox_active, acc_d);

        let pair_audit = run_store_audit(
            PrecedenceTier::CustomPair,
            SystemColor::Accent,
            SemanticTone::Warning,
            ColorScheme::Dark,
        );
        assert_eq!(pair_audit.adaptive_rows, 12);
        assert!(!pair_audit.fixed_node_has_row);
        assert!(pair_audit.sandbox_has_row);
        assert_eq!(pair_audit.sandbox_bg_system, SystemColor::None);
        assert_eq!(pair_audit.sandbox_bg_tone, SemanticTone::Warning);
        assert_eq!(pair_audit.sandbox_resolved_tier, PrecedenceTier::CustomPair);
        let warn = tone_preset(SemanticTone::Warning);
        assert_eq!(pair_audit.sandbox_light, warn.light_bg);
        assert_eq!(pair_audit.sandbox_dark, warn.dark_bg);
        assert_eq!(pair_audit.sandbox_active, warn.dark_bg);

        let fixed_audit = run_store_audit(
            PrecedenceTier::FixedRgba,
            SystemColor::Accent,
            SemanticTone::Warning,
            ColorScheme::Dark,
        );
        assert_eq!(fixed_audit.adaptive_rows, 11);
        assert!(!fixed_audit.fixed_node_has_row);
        assert!(!fixed_audit.sandbox_has_row);
        assert_eq!(fixed_audit.sandbox_resolved_tier, PrecedenceTier::FixedRgba);
        assert_eq!(fixed_audit.sandbox_light, SANDBOX_FIXED_BG);
        assert_eq!(fixed_audit.sandbox_dark, SANDBOX_FIXED_BG);
    }

    #[test]
    fn all_swatch_roles_and_tones_differ_between_light_and_dark() {
        for swatch in SWATCH_ROLES {
            let (l, d) = default_system_fallbacks(swatch.role);
            assert_ne!(l, d, "swatch {} should diverge between Light and Dark", swatch.name);
        }
        for preset in TONE_PRESETS {
            assert_ne!(
                preset.light_bg, preset.dark_bg,
                "tone {} should diverge between Light and Dark",
                preset.label
            );
        }
    }
}
