//! Automated WCAG 2.1 and APCA contrast auditing for imported CSS theme layers.

use nativeview_abi::ColorRgba;
use nativeview_style::color::{apca_contrast, composite, wcag_contrast};
use nativeview_style::SemanticColor;

use super::resolve::{ImportedTheme, ResolvedThemeLayer};

/// Minimum WCAG 2.1 contrast ratio required for AA normal text (`4.5:1`).
pub const WCAG_AA_NORMAL_THRESHOLD: f64 = 4.5;
/// Minimum WCAG 2.1 contrast ratio required for AAA normal text (`7.0:1`).
pub const WCAG_AAA_NORMAL_THRESHOLD: f64 = 7.0;
/// Minimum WCAG 2.1 contrast ratio required for AA large text (`3.0:1`).
pub const WCAG_AA_LARGE_THRESHOLD: f64 = 3.0;

/// Paired semantic surface and foreground roles audited whenever both roles are declared.
pub const AUDITED_ROLE_PAIRS: &[(SemanticColor, SemanticColor)] = &[
    (SemanticColor::Background, SemanticColor::Foreground),
    (SemanticColor::Surface, SemanticColor::SurfaceForeground),
    (SemanticColor::Card, SemanticColor::CardForeground),
    (SemanticColor::Popover, SemanticColor::PopoverForeground),
    (SemanticColor::Primary, SemanticColor::PrimaryForeground),
    (SemanticColor::Secondary, SemanticColor::SecondaryForeground),
    (SemanticColor::Muted, SemanticColor::MutedForeground),
    (SemanticColor::Subtle, SemanticColor::SubtleForeground),
    (SemanticColor::Accent, SemanticColor::AccentForeground),
    (
        SemanticColor::Destructive,
        SemanticColor::DestructiveForeground,
    ),
];

/// WCAG 2.1 rating tier for one foreground/background pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContrastGrade {
    /// Meets WCAG AAA normal text (`>= 7.0:1`).
    Aaa,
    /// Meets WCAG AA normal text (`>= 4.5:1`).
    Aa,
    /// Meets WCAG AA large text only (`>= 3.0:1`, fails normal text `--strict`).
    AaLarge,
    /// Fails WCAG AA large and normal text (`< 3.0:1`).
    Fail,
}

impl ContrastGrade {
    /// Classifies a WCAG 2.1 contrast ratio into a [`ContrastGrade`].
    pub fn from_ratio(ratio: f64) -> Self {
        if ratio >= WCAG_AAA_NORMAL_THRESHOLD {
            Self::Aaa
        } else if ratio >= WCAG_AA_NORMAL_THRESHOLD {
            Self::Aa
        } else if ratio >= WCAG_AA_LARGE_THRESHOLD {
            Self::AaLarge
        } else {
            Self::Fail
        }
    }

    /// Returns `true` when this grade meets WCAG AA normal text (`>= 4.5:1`).
    pub fn passes_aa(self) -> bool {
        matches!(self, Self::Aaa | Self::Aa)
    }

    /// Compact tabular status label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Aaa => "AAA",
            Self::Aa => "AA",
            Self::AaLarge => "WARN (AA-Large)",
            Self::Fail => "FAIL (<4.5:1)",
        }
    }
}

/// One audited semantic role pair inside a resolved theme mode.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastAuditRow {
    /// Mode or variant name (for example `"light"`, `"dark"`, `"ocean"`).
    pub mode: String,
    /// Background role name (for example `"primary"`).
    pub background_role: &'static str,
    /// Foreground role name (for example `"primary-foreground"`).
    pub foreground_role: &'static str,
    /// Effective composited background color.
    pub background: ColorRgba,
    /// Effective composited foreground color.
    pub foreground: ColorRgba,
    /// WCAG 2.1 contrast ratio (`1.0..=21.0`).
    pub wcag_ratio: f64,
    /// APCA `Lc` lightness contrast (positive for dark-on-light, negative for light-on-dark).
    pub apca_lc: f64,
    /// WCAG 2.1 grade classification.
    pub grade: ContrastGrade,
}

/// Complete contrast audit across all modes in an [`ImportedTheme`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastAuditReport {
    /// Source file label audited.
    pub source_label: String,
    /// Individual audited role pairs in deterministic order.
    pub rows: Vec<ContrastAuditRow>,
}

impl ContrastAuditReport {
    /// Returns the number of audited pairs passing WCAG AA normal text (`>= 4.5:1`).
    pub fn passing_count(&self) -> usize {
        self.rows.iter().filter(|r| r.grade.passes_aa()).count()
    }

    /// Returns the number of audited pairs below WCAG AA normal text (`< 4.5:1`).
    pub fn failing_count(&self) -> usize {
        self.rows.iter().filter(|r| !r.grade.passes_aa()).count()
    }

    /// Returns `true` when every audited pair meets WCAG AA normal text (`>= 4.5:1`).
    pub fn all_pass_aa(&self) -> bool {
        self.failing_count() == 0
    }

    /// Formats a clean ASCII table suitable for terminal output and CI logs.
    pub fn format_table(&self) -> String {
        let mut out = format!("WCAG 2.1 Contrast Audit ({})\n", self.source_label);
        if self.rows.is_empty() {
            out.push_str("No paired semantic foreground/background roles found to audit.\n");
            return out;
        }

        let mode_w = self
            .rows
            .iter()
            .map(|r| r.mode.len())
            .max()
            .unwrap_or(4)
            .max(4);
        let pair_w = self
            .rows
            .iter()
            .map(|r| r.background_role.len() + 3 + r.foreground_role.len())
            .max()
            .unwrap_or(4)
            .max(4);

        out.push_str(&format!(
            "{:<mode_w$} | {:<pair_w$} | {:<10} | {:<10} | {:>7} | {:>7} | Status\n",
            "Mode",
            "Pair",
            "Foreground",
            "Background",
            "WCAG",
            "APCA",
            mode_w = mode_w,
            pair_w = pair_w,
        ));
        out.push_str(&format!(
            "{:-<mode_w$}-+-{:-<pair_w$}-+------------+------------+---------+---------+----------------\n",
            "",
            "",
            mode_w = mode_w,
            pair_w = pair_w,
        ));

        for row in &self.rows {
            let pair = format!("{} / {}", row.background_role, row.foreground_role);
            let fg_hex = format_hex_rgb(row.foreground);
            let bg_hex = format_hex_rgb(row.background);
            out.push_str(&format!(
                "{:<mode_w$} | {:<pair_w$} | {:<10} | {:<10} | {:>5.2}:1 | {:>+6.1}  | {}\n",
                row.mode,
                pair,
                fg_hex,
                bg_hex,
                row.wcag_ratio,
                row.apca_lc,
                row.grade.label(),
                mode_w = mode_w,
                pair_w = pair_w,
            ));
        }

        let total = self.rows.len();
        let failing = self.failing_count();
        if failing == 0 {
            out.push_str(&format!(
                "Summary: {total}/{total} pairs pass WCAG AA (>= 4.5:1)\n"
            ));
        } else {
            out.push_str(&format!(
                "Summary: {failing}/{total} pairs failed WCAG AA (>= 4.5:1)\n"
            ));
        }
        out
    }
}

/// Audits every paired semantic role across light, dark (when present), and named variants.
pub fn audit_theme_contrast(theme: &ImportedTheme) -> ContrastAuditReport {
    let mut rows = Vec::new();
    audit_layer(&theme.light, &mut rows);
    if theme.has_dark_rules {
        audit_layer(&theme.dark, &mut rows);
    }
    for layer in theme.variants.values() {
        audit_layer(layer, &mut rows);
    }
    ContrastAuditReport {
        source_label: theme.source_label.clone(),
        rows,
    }
}

fn audit_layer(layer: &ResolvedThemeLayer, out: &mut Vec<ContrastAuditRow>) {
    let canvas_fallback = if layer.is_dark {
        ColorRgba::BLACK
    } else {
        ColorRgba::WHITE
    };
    let canvas = layer
        .colors
        .get(&SemanticColor::Background)
        .copied()
        .map(|bg| {
            if bg.a < 255 {
                composite(bg, canvas_fallback)
            } else {
                bg
            }
        })
        .unwrap_or(canvas_fallback);

    for &(bg_role, fg_role) in AUDITED_ROLE_PAIRS {
        let (Some(&raw_bg), Some(&raw_fg)) =
            (layer.colors.get(&bg_role), layer.colors.get(&fg_role))
        else {
            continue;
        };
        let eff_bg = if raw_bg.a < 255 {
            composite(raw_bg, canvas)
        } else {
            raw_bg
        };
        let eff_fg = if raw_fg.a < 255 {
            composite(raw_fg, eff_bg)
        } else {
            raw_fg
        };
        let wcag_ratio = wcag_contrast(eff_fg, eff_bg);
        let apca_lc = apca_contrast(eff_fg, eff_bg);
        let grade = ContrastGrade::from_ratio(wcag_ratio);
        out.push(ContrastAuditRow {
            mode: layer.mode_name.clone(),
            background_role: bg_role.as_str(),
            foreground_role: fg_role.as_str(),
            background: eff_bg,
            foreground: eff_fg,
            wcag_ratio,
            apca_lc,
            grade,
        });
    }
}

fn format_hex_rgb(c: ColorRgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}
