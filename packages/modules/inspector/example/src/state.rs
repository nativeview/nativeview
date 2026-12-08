//! Pure-spec state, `InspectorFlags` presets, `InspectorHeatTracker` model, `InspectorNodeSnapshot`
//! formatting, and UI-to-host synchronization bridge for the `nativeview-inspector` showcase.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_inspector::{
    CompactEdges, InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, LayoutWarningFlags,
    NodeHeat,
};
#[cfg(test)]
use nativeview_layout::ZOrder;
use nativeview_layout::{ResolvedBoxEdges, SceneDirtyKind, StackingReasonFlags};
use nativeview_reactive::SharedSignal;

/// Default visual overlay flags enabled on startup (picker remains off so toolbar clicks pass through).
pub const DEFAULT_INSPECTOR_FLAGS: InspectorFlags = InspectorFlags::BOX_MODEL
    .with(InspectorFlags::PAINT_FLASHES)
    .with(InspectorFlags::STACKING_BADGES)
    .with(InspectorFlags::LAYOUT_WARNINGS);

/// Explicit asymmetric margins `[top, right, bottom, left]` on `sample-box-card`.
pub const BOX_CARD_MARGIN: [f32; 4] = [12.0, 10.0, 8.0, 14.0];
/// Explicit border width on `sample-box-card`.
pub const BOX_CARD_BORDER: f32 = 4.0;
/// Explicit asymmetric padding `[top, right, bottom, left]` on `sample-box-card`.
pub const BOX_CARD_PADDING: [f32; 4] = [14.0, 18.0, 14.0, 18.0];
/// Explicit `z-index` on `sample-stacking-card` to establish a real stacking context.
pub const STACKING_CARD_Z_INDEX: i32 = 4;

/// Toolbar toggle mapping one button directly to a real [`InspectorFlags`] bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagToggle {
    BoxModel,
    PaintFlashes,
    StackingBadges,
    LayoutWarnings,
    PickerMode,
}

impl FlagToggle {
    /// All 5 real [`InspectorFlags`] toggles exposed in the showcase toolbar.
    pub const ALL: [Self; 5] = [
        Self::BoxModel,
        Self::PaintFlashes,
        Self::StackingBadges,
        Self::LayoutWarnings,
        Self::PickerMode,
    ];

    /// Underlying [`InspectorFlags`] bit controlled by this toggle.
    #[must_use]
    pub const fn flag(self) -> InspectorFlags {
        match self {
            Self::BoxModel => InspectorFlags::BOX_MODEL,
            Self::PaintFlashes => InspectorFlags::PAINT_FLASHES,
            Self::StackingBadges => InspectorFlags::STACKING_BADGES,
            Self::LayoutWarnings => InspectorFlags::LAYOUT_WARNINGS,
            Self::PickerMode => InspectorFlags::PICKER_MODE,
        }
    }

    /// Human-readable toolbar button label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BoxModel => "Box Model",
            Self::PaintFlashes => "Paint Flashes",
            Self::StackingBadges => "Stacking",
            Self::LayoutWarnings => "Warnings",
            Self::PickerMode => "Picker",
        }
    }

    /// Stable `data-testid` for the toolbar toggle button.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::BoxModel => "flag-btn-box-model",
            Self::PaintFlashes => "flag-btn-paint-flashes",
            Self::StackingBadges => "flag-btn-stacking",
            Self::LayoutWarnings => "flag-btn-warnings",
            Self::PickerMode => "flag-btn-picker",
        }
    }
}

/// Inspectable sample cards rendered inside the showcase layout stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SampleTarget {
    #[default]
    BoxCard,
    StackingCard,
    OverflowCard,
    ChurnCard,
}

impl SampleTarget {
    /// All 4 inspectable cards in display order.
    pub const ALL: [Self; 4] = [
        Self::BoxCard,
        Self::StackingCard,
        Self::OverflowCard,
        Self::ChurnCard,
    ];

    /// Stable `data-testid` placed on the sample card node in `app.rs`.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::BoxCard => "sample-box-card",
            Self::StackingCard => "sample-stacking-card",
            Self::OverflowCard => "sample-overflow-card",
            Self::ChurnCard => "sample-churn-card",
        }
    }

    /// Stable `data-testid` placed on the target-selection toolbar button.
    #[must_use]
    pub const fn button_test_id(self) -> &'static str {
        match self {
            Self::BoxCard => "target-btn-box",
            Self::StackingCard => "target-btn-stacking",
            Self::OverflowCard => "target-btn-overflow",
            Self::ChurnCard => "target-btn-churn",
        }
    }

    /// Short display title for target pills and telemetry header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BoxCard => "Box Card",
            Self::StackingCard => "Stacking Card",
            Self::OverflowCard => "Overflow Card",
            Self::ChurnCard => "Churn Card",
        }
    }

    /// Deterministic synthetic [`NodeId`] used by [`ShowcaseHeatModel`] for cross-target tracking.
    #[must_use]
    pub const fn heat_node_id(self) -> NodeId {
        match self {
            Self::BoxCard => NodeId::new(1, 1),
            Self::StackingCard => NodeId::new(2, 1),
            Self::OverflowCard => NodeId::new(3, 1),
            Self::ChurnCard => NodeId::new(4, 1),
        }
    }

    /// Builds a pure-spec [`InspectorNodeSnapshot`] matching this card's declared layout & style
    /// properties plus live heat counters from `heat`.
    #[cfg(test)]
    #[must_use]
    pub fn baseline_snapshot(self, churn_count: u32, heat: &ShowcaseHeatModel) -> InspectorNodeSnapshot {
        let node_id = self.heat_node_id();
        let nh = heat.heat_of(self);
        match self {
            Self::BoxCard => {
                let border_box = LayoutRect { x: 46.0, y: 204.0, width: 256.0, height: 118.0 };
                let edges = ResolvedBoxEdges {
                    margin: BOX_CARD_MARGIN,
                    border: [BOX_CARD_BORDER; 4],
                    padding: BOX_CARD_PADDING,
                    content_w: 212.0,
                    content_h: 82.0,
                };
                InspectorNodeSnapshot {
                    node_id,
                    border_box,
                    edges,
                    is_real_sc: false,
                    z_index: None,
                    sc_reason: StackingReasonFlags::NONE,
                    warnings: LayoutWarningFlags::NONE,
                    paint_count: nh.paint_reemits,
                    layout_count: nh.layout_commits,
                    recompose_count: nh.dirty_commits,
                    last_dirty_kind: nh.last_kind,
                }
            }
            Self::StackingCard => {
                let border_box = LayoutRect { x: 326.0, y: 204.0, width: 256.0, height: 118.0 };
                let edges = ResolvedBoxEdges {
                    margin: [8.0, 8.0, 8.0, 8.0],
                    border: [2.0, 2.0, 2.0, 2.0],
                    padding: [14.0, 14.0, 14.0, 14.0],
                    content_w: 224.0,
                    content_h: 86.0,
                };
                InspectorNodeSnapshot {
                    node_id,
                    border_box,
                    edges,
                    is_real_sc: true,
                    z_index: Some(ZOrder(STACKING_CARD_Z_INDEX)),
                    sc_reason: StackingReasonFlags::Z_INDEX.with(StackingReasonFlags::OPACITY),
                    warnings: LayoutWarningFlags::NONE,
                    paint_count: nh.paint_reemits,
                    layout_count: nh.layout_commits,
                    recompose_count: nh.dirty_commits,
                    last_dirty_kind: nh.last_kind,
                }
            }
            Self::OverflowCard => {
                let border_box = LayoutRect { x: 46.0, y: 356.0, width: 256.0, height: 92.0 };
                let edges = ResolvedBoxEdges {
                    margin: [6.0, 6.0, 6.0, 6.0],
                    border: [2.0, 2.0, 2.0, 2.0],
                    padding: [10.0, 10.0, 10.0, 10.0],
                    content_w: 380.0,
                    content_h: 124.0,
                };
                InspectorNodeSnapshot {
                    node_id,
                    border_box,
                    edges,
                    is_real_sc: false,
                    z_index: None,
                    sc_reason: StackingReasonFlags::NONE,
                    warnings: LayoutWarningFlags::OVERFLOW_CLIP,
                    paint_count: nh.paint_reemits,
                    layout_count: nh.layout_commits,
                    recompose_count: nh.dirty_commits,
                    last_dirty_kind: nh.last_kind,
                }
            }
            Self::ChurnCard => {
                let pad = if churn_count.is_multiple_of(2) { 12.0 } else { 18.0 };
                let border_box = LayoutRect { x: 326.0, y: 356.0, width: 256.0, height: 112.0 };
                let edges = ResolvedBoxEdges {
                    margin: [6.0, 6.0, 6.0, 6.0],
                    border: [2.0, 2.0, 2.0, 2.0],
                    padding: [pad, pad, pad, pad],
                    content_w: 252.0 - pad * 2.0,
                    content_h: 108.0 - pad * 2.0,
                };
                InspectorNodeSnapshot {
                    node_id,
                    border_box,
                    edges,
                    is_real_sc: false,
                    z_index: None,
                    sc_reason: StackingReasonFlags::NONE,
                    warnings: LayoutWarningFlags::NONE,
                    paint_count: nh.paint_reemits,
                    layout_count: nh.layout_commits,
                    recompose_count: nh.dirty_commits,
                    last_dirty_kind: nh.last_kind,
                }
            }
        }
    }
}

/// Real [`InspectorHeatTracker`] model updated when interactive churn actions mutate styles/layout.
#[derive(Debug, Clone)]
pub struct ShowcaseHeatModel {
    tracker: InspectorHeatTracker,
    churn_count: u32,
}

impl Default for ShowcaseHeatModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ShowcaseHeatModel {
    /// Creates an empty heat model sized for the 4 sample cards.
    #[must_use]
    pub fn new() -> Self {
        Self {
            tracker: InspectorHeatTracker::new(),
            churn_count: 0,
        }
    }

    /// Records one interactive layout + paint churn commit across the sample cards.
    pub fn record_churn(&mut self) {
        self.churn_count = self.churn_count.saturating_add(1);
        self.tracker.begin_commit(8, SceneDirtyKind::LayoutOrTree);
        let churn_id = SampleTarget::ChurnCard.heat_node_id();
        self.tracker.record_dirty(churn_id, SceneDirtyKind::LayoutOrTree);
        self.tracker.record_paint_reemit(churn_id, SceneDirtyKind::LayoutOrTree);

        let box_id = SampleTarget::BoxCard.heat_node_id();
        self.tracker.record_dirty(box_id, SceneDirtyKind::PaintOnly);
        self.tracker.record_paint_reemit(box_id, SceneDirtyKind::PaintOnly);
    }

    /// Clears all cumulative heat and flash TTL state.
    pub fn reset(&mut self) {
        self.tracker.clear();
        self.churn_count = 0;
    }

    /// Number of interactive churn triggers since launch or last reset.
    #[must_use]
    pub const fn churn_count(&self) -> u32 {
        self.churn_count
    }

    /// Returns per-node [`NodeHeat`] for `target`.
    #[must_use]
    pub fn heat_of(&self, target: SampleTarget) -> NodeHeat {
        self.tracker
            .heat_of(target.heat_node_id())
            .unwrap_or_default()
    }

    /// Number of currently active flash borders tracked by [`InspectorHeatTracker`].
    #[must_use]
    pub fn active_flash_count(&self) -> usize {
        self.tracker.active_flashes().len()
    }

    /// Last recorded commit [`SceneDirtyKind`].
    #[must_use]
    pub fn last_kind(&self) -> SceneDirtyKind {
        self.tracker.last_commit_kind()
    }

    /// Normalized `[0.0, 1.0]` heat bar heights for each of the 4 sample cards.
    #[must_use]
    pub fn card_heat_ratios(&self) -> [f32; 4] {
        let mut out = [0.0f32; 4];
        for (slot, target) in out.iter_mut().zip(SampleTarget::ALL) {
            let commits = self.heat_of(target).dirty_commits as f32;
            *slot = (commits / 6.0).clamp(0.0, 1.0);
        }
        out
    }
}

fn set_if_changed<T: PartialEq + Send + Sync + 'static>(sig: &SharedSignal<T>, next: T) {
    let _ = sig.update_if(|cur| {
        if *cur == next {
            false
        } else {
            *cur = next;
            true
        }
    });
}

/// Thread-safe reactive synchronization bridge connecting the `ShowcaseApp` toolbar to host-side
/// `SkiaInspector` (desktop) or `WebInspectorState` (Web/WASM) in both directions.
#[derive(Clone)]
pub struct InspectorUiBridge {
    flags: SharedSignal<InspectorFlags>,
    target: SharedSignal<SampleTarget>,
    live_snapshot: SharedSignal<Option<(SampleTarget, InspectorNodeSnapshot)>>,
    version: Arc<AtomicU64>,
}

impl Default for InspectorUiBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InspectorUiBridge {
    /// Creates a bridge initialized to [`DEFAULT_INSPECTOR_FLAGS`] and [`SampleTarget::BoxCard`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            flags: SharedSignal::new(DEFAULT_INSPECTOR_FLAGS),
            target: SharedSignal::new(SampleTarget::BoxCard),
            live_snapshot: SharedSignal::new(None),
            version: Arc::new(AtomicU64::new(1)),
        }
    }

    #[must_use]
    pub fn flags_signal(&self) -> SharedSignal<InspectorFlags> {
        self.flags.clone()
    }

    #[must_use]
    pub fn target_signal(&self) -> SharedSignal<SampleTarget> {
        self.target.clone()
    }

    #[must_use]
    pub fn live_snapshot_signal(&self) -> SharedSignal<Option<(SampleTarget, InspectorNodeSnapshot)>> {
        self.live_snapshot.clone()
    }

    #[must_use]
    pub fn flags(&self) -> InspectorFlags {
        self.flags.get()
    }

    /// Updates [`InspectorFlags`] from UI interaction and bumps the UI sync version.
    pub fn set_flags(&self, flags: InspectorFlags) {
        set_if_changed(&self.flags, flags);
        if !flags.is_enabled() {
            self.clear_live_snapshot();
        }
        self.bump_version();
    }

    /// Updates [`InspectorFlags`] from a host transition (`F12`, `Escape`, picker, Web HUD) and
    /// wakes subscribed reactive UI signals without bumping UI `version`.
    pub fn set_flags_from_host(&self, flags: InspectorFlags) {
        set_if_changed(&self.flags, flags);
        if !flags.is_enabled() {
            self.clear_live_snapshot();
        }
    }

    #[must_use]
    pub fn target(&self) -> SampleTarget {
        self.target.get()
    }

    /// Updates the selected [`SampleTarget`] card and bumps the UI sync version.
    pub fn set_target(&self, target: SampleTarget) {
        set_if_changed(&self.target, target);
        self.bump_version();
    }

    /// Increments the monotonic UI-originated sync version counter and returns the new value.
    pub fn bump_version(&self) -> u64 {
        let next = self.version.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        if next == 0 {
            self.version.store(1, Ordering::Release);
            1
        } else {
            next
        }
    }

    #[must_use]
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Records a host-measured [`InspectorNodeSnapshot`] for `target`, waking UI only on change.
    pub fn set_live_snapshot(&self, target: SampleTarget, snapshot: InspectorNodeSnapshot) {
        set_if_changed(&self.live_snapshot, Some((target, snapshot)));
    }

    #[must_use]
    pub fn live_snapshot_for(&self, target: SampleTarget) -> Option<InspectorNodeSnapshot> {
        self.live_snapshot
            .get()
            .and_then(|(t, snap)| (t == target).then_some(snap))
    }

    /// Clears any cached live host snapshot (e.g. when inspector is disabled or reset).
    pub fn clear_live_snapshot(&self) {
        set_if_changed(&self.live_snapshot, None);
    }
}

/// Formats active [`InspectorFlags`] plus raw bitmask for the telemetry panel.
#[must_use]
pub fn format_flags(flags: InspectorFlags) -> String {
    if flags.is_empty() {
        return "NONE (0x00)".to_owned();
    }
    let mut parts: Vec<&'static str> = Vec::with_capacity(5);
    if flags.contains(InspectorFlags::BOX_MODEL) {
        parts.push("BOX");
    }
    if flags.contains(InspectorFlags::PAINT_FLASHES) {
        parts.push("FLASH");
    }
    if flags.contains(InspectorFlags::STACKING_BADGES) {
        parts.push("SC");
    }
    if flags.contains(InspectorFlags::LAYOUT_WARNINGS) {
        parts.push("WARN");
    }
    if flags.contains(InspectorFlags::PICKER_MODE) {
        parts.push("PICK");
    }
    format!("{} (0x{:02X})", parts.join(" | "), flags.bits())
}

/// Formats resolved margin/border/padding quads using [`CompactEdges`].
#[must_use]
pub fn format_edges(edges: ResolvedBoxEdges) -> String {
    format!(
        "m:{}  b:{}  p:{}",
        CompactEdges(edges.margin),
        CompactEdges(edges.border),
        CompactEdges(edges.padding),
    )
}

/// Formats border box bounds in logical viewport points.
#[must_use]
pub fn format_bounds(rect: LayoutRect) -> String {
    format!(
        "{:.0}x{:.0} @ ({:.0}, {:.0})",
        rect.width, rect.height, rect.x, rect.y
    )
}

/// Formats diagnostic [`LayoutWarningFlags`].
#[must_use]
pub fn format_warnings(warnings: LayoutWarningFlags) -> String {
    if warnings.is_empty() {
        return "NONE".to_owned();
    }
    let mut parts: Vec<&'static str> = Vec::with_capacity(3);
    if warnings.contains(LayoutWarningFlags::OVERFLOW_CLIP) {
        parts.push("OVERFLOW_CLIP (!CLIP)");
    }
    if warnings.contains(LayoutWarningFlags::ZERO_SIZE_COLLAPSE) {
        parts.push("ZERO_SIZE_COLLAPSE (!0x0)");
    }
    if warnings.contains(LayoutWarningFlags::OFFSCREEN) {
        parts.push("OFFSCREEN (!OFF)");
    }
    parts.join(" | ")
}

/// Formats stacking-context status and reasons for an [`InspectorNodeSnapshot`].
#[must_use]
pub fn format_stacking(snap: &InspectorNodeSnapshot) -> String {
    if !snap.is_real_sc {
        return "Flow (non-SC)".to_owned();
    }
    let z_part = match snap.z_index {
        Some(z) => format!("SC z={}", z.0),
        None => "SC".to_owned(),
    };
    let mut reasons: Vec<&'static str> = Vec::with_capacity(4);
    if snap.sc_reason.contains(StackingReasonFlags::Z_INDEX) {
        reasons.push("Z_INDEX");
    }
    if snap.sc_reason.contains(StackingReasonFlags::OPACITY) {
        reasons.push("OPACITY");
    }
    if snap.sc_reason.contains(StackingReasonFlags::TRANSFORM) {
        reasons.push("TRANSFORM");
    }
    if snap.sc_reason.contains(StackingReasonFlags::ISOLATION) {
        reasons.push("ISOLATION");
    }
    if reasons.is_empty() {
        z_part
    } else {
        format!("{z_part} ({})", reasons.join(" | "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_formatting_and_bit_ops_match_inspector_flags() {
        assert_eq!(format_flags(InspectorFlags::NONE), "NONE (0x00)");
        assert_eq!(
            format_flags(DEFAULT_INSPECTOR_FLAGS),
            "BOX | FLASH | SC | WARN (0x0F)"
        );
        let toggled = DEFAULT_INSPECTOR_FLAGS.toggle(InspectorFlags::PICKER_MODE);
        assert!(toggled.contains(InspectorFlags::PICKER_MODE));
        assert_eq!(format_flags(toggled), "BOX | FLASH | SC | WARN | PICK (0x1F)");
    }

    #[test]
    fn compact_edges_and_overflow_warning_snapshots_are_accurate() {
        let heat = ShowcaseHeatModel::new();
        let box_snap = SampleTarget::BoxCard.baseline_snapshot(0, &heat);
        assert_eq!(format_edges(box_snap.edges), "m:12/10/8/14  b:4  p:14/18");
        assert_eq!(format_warnings(box_snap.warnings), "NONE");

        let sc_snap = SampleTarget::StackingCard.baseline_snapshot(0, &heat);
        assert!(sc_snap.is_real_sc);
        assert_eq!(format_stacking(&sc_snap), "SC z=4 (Z_INDEX | OPACITY)");

        let ov_snap = SampleTarget::OverflowCard.baseline_snapshot(0, &heat);
        assert!(ov_snap.warnings.contains(LayoutWarningFlags::OVERFLOW_CLIP));
        assert_eq!(format_warnings(ov_snap.warnings), "OVERFLOW_CLIP (!CLIP)");
    }

    #[test]
    fn heat_model_records_churn_and_resets_cleanly() {
        let mut heat = ShowcaseHeatModel::new();
        assert_eq!(heat.churn_count(), 0);
        assert_eq!(heat.active_flash_count(), 0);

        heat.record_churn();
        heat.record_churn();
        assert_eq!(heat.churn_count(), 2);
        assert_eq!(heat.active_flash_count(), 2);
        assert_eq!(heat.last_kind(), SceneDirtyKind::LayoutOrTree);
        let churn_heat = heat.heat_of(SampleTarget::ChurnCard);
        assert_eq!(churn_heat.dirty_commits, 2);
        assert_eq!(churn_heat.layout_commits, 2);
        assert_eq!(churn_heat.paint_reemits, 2);

        heat.reset();
        assert_eq!(heat.churn_count(), 0);
        assert_eq!(heat.active_flash_count(), 0);
        assert_eq!(heat.heat_of(SampleTarget::ChurnCard).dirty_commits, 0);
    }

    #[test]
    fn bridge_synchronizes_flags_target_and_live_snapshot() {
        let bridge = InspectorUiBridge::new();
        assert_eq!(bridge.flags(), DEFAULT_INSPECTOR_FLAGS);
        assert_eq!(bridge.target(), SampleTarget::BoxCard);
        let v0 = bridge.version();

        bridge.set_flags(InspectorFlags::NONE);
        assert_eq!(bridge.flags(), InspectorFlags::NONE);
        assert!(bridge.version() > v0);

        let snap = SampleTarget::OverflowCard.baseline_snapshot(1, &ShowcaseHeatModel::new());
        bridge.set_target(SampleTarget::OverflowCard);
        bridge.set_live_snapshot(SampleTarget::OverflowCard, snap);
        assert_eq!(bridge.live_snapshot_for(SampleTarget::OverflowCard), Some(snap));
        assert_eq!(bridge.live_snapshot_for(SampleTarget::BoxCard), None);
    }
}
