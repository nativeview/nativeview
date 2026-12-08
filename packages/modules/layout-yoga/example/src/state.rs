//! Shared `NodeStore` preset state and Taffy-vs-Yoga `LayoutRect` parity computation.

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::NodeId;
use nativeview_tables::tables::register_core_tables;

use crate::scenes::build_scene;

/// Logical width of each side-by-side preview stage.
pub const STAGE_WIDTH: f32 = 420.0;
/// Logical height of each side-by-side preview stage.
pub const STAGE_HEIGHT: f32 = 228.0;
/// Maximum acceptable per-coordinate `LayoutRect` delta in logical pixels.
pub const PARITY_TOLERANCE_PX: f32 = 0.5;
/// Tighter tolerance verified on fractional DPR rounding parity.
pub const FRACTIONAL_PARITY_TOLERANCE_PX: f32 = 0.01;

/// Interactive layout preset evaluated identically by `TaffyStoreLayout` and `YogaLayoutEngine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParityPreset {
    FlexRowWrap,
    RtlSafeArea,
    AspectRatioClamps,
    NestedScrollAbsolute,
}

impl ParityPreset {
    pub const ALL: [Self; 4] = [
        Self::FlexRowWrap,
        Self::RtlSafeArea,
        Self::AspectRatioClamps,
        Self::NestedScrollAbsolute,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FlexRowWrap => "Flex Row/Wrap",
            Self::RtlSafeArea => "RTL + SafeArea",
            Self::AspectRatioClamps => "Aspect + Clamps",
            Self::NestedScrollAbsolute => "Scroll & Absolute",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::FlexRowWrap => "preset-flex-wrap",
            Self::RtlSafeArea => "preset-rtl-safearea",
            Self::AspectRatioClamps => "preset-aspect-clamp",
            Self::NestedScrollAbsolute => "preset-scroll-abs",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::FlexRowWrap => {
                "Wrapping row container with row_gap != column_gap, align_content, align_self, ContentBox border, and flex_grow."
            }
            Self::RtlSafeArea => {
                "Inherited Direction::Rtl with logical inline padding folded together with physical left/right safe-area notch insets."
            }
            Self::AspectRatioClamps => {
                "Fractional 16:9 aspect-ratio transfer (150x84.375 -> 84.0 @ 1x vs 84.5 @ 2x) with percentage widths and min/max clamps."
            }
            Self::NestedScrollAbsolute => {
                "Vertical Scroll container preserving child intrinsic height alongside Position::Absolute pinned overlays."
            }
        }
    }
}

/// Viewport scale factor option for checking subpixel grid rounding parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScalePreset {
    OneX,
    TwoX,
}

impl ScalePreset {
    pub const ALL: [Self; 2] = [Self::OneX, Self::TwoX];

    #[must_use]
    pub const fn factor(self) -> f32 {
        match self {
            Self::OneX => 1.0,
            Self::TwoX => 2.0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OneX => "1x DPR",
            Self::TwoX => "2x DPR",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::OneX => "dpr-1x",
            Self::TwoX => "dpr-2x",
        }
    }
}

/// Visual role used to distinguish containers, flex leaves, scroll tracks, and absolute overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRole {
    Container,
    SubContainer,
    LeafPrimary,
    LeafSecondary,
    LeafAccent,
    OverlayBadge,
}

/// Layout result for a single scene node across Taffy and (when built in) RN Yoga.
#[derive(Debug, Clone, PartialEq)]
pub struct ComparedNode {
    pub label: &'static str,
    pub role: NodeRole,
    pub taffy: Option<LayoutRect>,
    pub yoga: Option<LayoutRect>,
    pub delta_px: Option<f32>,
}

/// Availability state of [`YogaLayoutEngine`] for the current build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YogaEngineStatus {
    Available,
    Unavailable(String),
}

impl YogaEngineStatus {
    #[must_use]
    pub const fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

/// Complete comparison snapshot for one `(ParityPreset, ScalePreset)` configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct ParitySnapshot {
    pub preset: ParityPreset,
    pub scale: ScalePreset,
    pub yoga_status: YogaEngineStatus,
    pub nodes: Vec<ComparedNode>,
    pub max_delta_px: Option<f32>,
}

impl ParitySnapshot {
    /// Returns `true` when every tracked node produced a `TaffyStoreLayout` rect.
    #[must_use]
    pub fn all_taffy_present(&self) -> bool {
        !self.nodes.is_empty() && self.nodes.iter().all(|n| n.taffy.is_some())
    }

    /// Returns `true` when every tracked node produced a `YogaLayoutEngine` rect.
    #[must_use]
    pub fn all_yoga_present(&self) -> bool {
        !self.nodes.is_empty() && self.nodes.iter().all(|n| n.yoga.is_some())
    }

    /// Returns `true` when Yoga is available, every tracked node produced both rects, and every
    /// compared node stays within [`PARITY_TOLERANCE_PX`].
    #[must_use]
    pub fn within_tolerance(&self) -> bool {
        self.yoga_status.is_available()
            && self.all_taffy_present()
            && self.all_yoga_present()
            && self
                .max_delta_px
                .is_some_and(|delta| delta.is_finite() && delta < PARITY_TOLERANCE_PX)
    }
}

/// Computes the maximum absolute coordinate delta across `x`, `y`, `width`, and `height`.
#[must_use]
pub fn rect_max_delta(a: LayoutRect, b: LayoutRect) -> f32 {
    (a.x - b.x)
        .abs()
        .max((a.y - b.y).abs())
        .max((a.width - b.width).abs())
        .max((a.height - b.height).abs())
}

/// Runs the exact same `NodeStore` scene through [`TaffyStoreLayout`] and [`YogaLayoutEngine`].
#[must_use]
pub fn compute_parity(preset: ParityPreset, scale: ScalePreset) -> ParitySnapshot {
    register_core_tables();
    let scene = build_scene(preset);
    let vp = Viewport {
        width: STAGE_WIDTH,
        height: STAGE_HEIGHT,
        scale_factor: scale.factor(),
    };

    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&scene.store, &scene.changes);
    let _ = taffy.compute_layout(&scene.store, NodeId::ROOT, vp);

    let (yoga_status, mut yoga_engine) = match YogaLayoutEngine::new() {
        Ok(mut engine) => {
            engine.sync_changes(&scene.store, &scene.changes);
            let _ = engine.compute_layout(&scene.store, NodeId::ROOT, vp);
            (YogaEngineStatus::Available, Some(engine))
        }
        Err(err) => (YogaEngineStatus::Unavailable(err.message().to_owned()), None),
    };

    let mut all_compared = !scene.tracked.is_empty();
    let mut max_delta: Option<f32> = None;
    let mut nodes = Vec::with_capacity(scene.tracked.len());
    for (id, label, role) in scene.tracked {
        let taffy_rect = taffy.layout_of(id);
        let yoga_rect = yoga_engine.as_mut().and_then(|eng| eng.layout_of(id));
        let delta_px = match (taffy_rect, yoga_rect) {
            (Some(tr), Some(yr)) => Some(rect_max_delta(tr, yr)),
            _ => {
                if yoga_status.is_available() {
                    all_compared = false;
                }
                None
            }
        };
        if let Some(d) = delta_px {
            max_delta = Some(max_delta.map_or(d, |cur| cur.max(d)));
        }
        nodes.push(ComparedNode {
            label,
            role,
            taffy: taffy_rect,
            yoga: yoga_rect,
            delta_px,
        });
    }
    if !all_compared {
        max_delta = None;
    }

    ParitySnapshot {
        preset,
        scale,
        yoga_status,
        nodes,
        max_delta_px: max_delta,
    }
}

/// Computes the maximum per-node rect shift between `1x` and `2x` DPR for `preset` across Taffy
/// and (when available) Yoga. Returns `Err` if any tracked node is missing a layout rect.
pub fn max_dpr_rounding_shift(preset: ParityPreset) -> Result<(f32, Option<f32>), String> {
    let one_x = compute_parity(preset, ScalePreset::OneX);
    let two_x = compute_parity(preset, ScalePreset::TwoX);
    if one_x.nodes.len() != two_x.nodes.len() || one_x.nodes.is_empty() {
        return Err(format!(
            "`{}` returned mismatched node counts across DPR scales ({} vs {})",
            preset.label(),
            one_x.nodes.len(),
            two_x.nodes.len()
        ));
    }

    let mut taffy_shift = 0.0f32;
    let mut yoga_shift: Option<f32> = None;
    for (a, b) in one_x.nodes.iter().zip(two_x.nodes.iter()) {
        let ta = a
            .taffy
            .ok_or_else(|| format!("missing 1x Taffy rect for `{}`", a.label))?;
        let tb = b
            .taffy
            .ok_or_else(|| format!("missing 2x Taffy rect for `{}`", b.label))?;
        taffy_shift = taffy_shift.max(rect_max_delta(ta, tb));

        if one_x.yoga_status.is_available() || two_x.yoga_status.is_available() {
            let ya = a
                .yoga
                .ok_or_else(|| format!("missing 1x Yoga rect for `{}`", a.label))?;
            let yb = b
                .yoga
                .ok_or_else(|| format!("missing 2x Yoga rect for `{}`", b.label))?;
            let d = rect_max_delta(ya, yb);
            yoga_shift = Some(yoga_shift.map_or(d, |cur| cur.max(d)));
        }
    }

    Ok((taffy_shift, yoga_shift))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_match_between_taffy_and_yoga_when_available() {
        for preset in ParityPreset::ALL {
            for scale in ScalePreset::ALL {
                let snap = compute_parity(preset, scale);
                assert!(!snap.nodes.is_empty(), "{preset:?} produced no tracked nodes");
                for node in &snap.nodes {
                    assert!(
                        node.taffy.is_some(),
                        "{preset:?} ({scale:?}) missing Taffy rect for `{}`",
                        node.label
                    );
                }
                if YogaLayoutEngine::is_available() {
                    assert!(
                        snap.yoga_status.is_available(),
                        "{preset:?} expected available Yoga engine"
                    );
                    for node in &snap.nodes {
                        assert!(
                            node.yoga.is_some(),
                            "{preset:?} ({scale:?}) missing Yoga rect for `{}`",
                            node.label
                        );
                        assert!(
                            node.delta_px.is_some(),
                            "{preset:?} ({scale:?}) missing delta_px for `{}`",
                            node.label
                        );
                    }
                    let max_d = snap
                        .max_delta_px
                        .expect("max_delta_px present when Yoga enabled");
                    assert!(
                        max_d < PARITY_TOLERANCE_PX,
                        "{preset:?} ({scale:?}) exceeded parity tolerance: max_delta_px={max_d}"
                    );
                    assert!(snap.within_tolerance());
                } else {
                    assert!(
                        !snap.yoga_status.is_available(),
                        "{preset:?} expected YogaUnavailableError fallback"
                    );
                    for node in &snap.nodes {
                        assert!(node.yoga.is_none());
                        assert!(node.delta_px.is_none());
                    }
                    assert!(snap.max_delta_px.is_none());
                }
            }
        }
    }

    #[test]
    fn aspect_ratio_preset_exercises_fractional_dpr_rounding_with_exact_parity() {
        let (taffy_shift, yoga_shift) = max_dpr_rounding_shift(ParityPreset::AspectRatioClamps)
            .expect("fractional DPR rounding shift computation");
        assert!(
            taffy_shift >= 0.25,
            "expected distinct 1x vs 2x Taffy rounded rects on AspectRatioClamps, got {taffy_shift}"
        );
        if YogaLayoutEngine::is_available() {
            let y_shift = yoga_shift.expect("Yoga shift present when Yoga enabled");
            assert!(
                y_shift >= 0.25,
                "expected distinct 1x vs 2x Yoga rounded rects on AspectRatioClamps, got {y_shift}"
            );
            for scale in ScalePreset::ALL {
                let snap = compute_parity(ParityPreset::AspectRatioClamps, scale);
                let max_d = snap
                    .max_delta_px
                    .expect("max_delta_px present when Yoga enabled");
                assert!(
                    max_d <= FRACTIONAL_PARITY_TOLERANCE_PX,
                    "AspectRatioClamps ({scale:?}) exceeded fractional parity tolerance: {max_d} > {FRACTIONAL_PARITY_TOLERANCE_PX}"
                );
            }
        } else {
            assert!(yoga_shift.is_none());
        }
    }
}
