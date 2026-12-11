//! Section-adaptive focus & `"Apply to Stage"` command handling for the persistent Motion stage
//! across `/docs/modules/motion*` sibling guide routes.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::primitives::stage::{StageActionSpec, StageActionStrip};
use nativeview_docs::state::{DocsState, StageCommand};
use nativeview_docs::tokens::text;
use nativeview_motion::MotionValue;
use nativeview_motion::value::with_spring;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Separator, use_theme};
use nativeview_view::{AnyView, Match, Node, Text};

use super::curve::{DETENTS, SpringPreset};

/// Adaptive focus chapter for `/docs/modules/motion*` routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MotionChapter {
    /// `/docs/modules/motion`: balanced overview (all 4 demo chips unexpanded, compact height).
    Overview,
    /// Springs, transitions & keyframes (`getting-started`).
    Spring,
    /// Momentum decay & rubber-band drag.
    Decay,
    /// Presence, FLIP layout & shared elements (`layout-and-presence`).
    Flip,
    /// Scoped `LayoutGroup`, reduced motion & headless testing (`testing-and-platforms`).
    Group,
}

impl MotionChapter {
    pub(super) fn from_slug(slug: Option<&str>) -> Self {
        match slug {
            None => Self::Overview,
            Some(s) if s.contains("decay") => Self::Decay,
            Some(s) if s.contains("layout") || s.contains("presence") || s.contains("flip") => {
                Self::Flip
            }
            Some(s) if s.contains("testing") || s.contains("platform") || s.contains("group") => {
                Self::Group
            }
            Some(_) => Self::Spring,
        }
    }

    /// Demo chip index (`Spring=0`, `Decay=1`, `FLIP=2`, `Group=3`) highlighted for this chapter.
    pub(super) const fn focus_chip(self) -> Option<usize> {
        match self {
            Self::Overview => None,
            Self::Spring => Some(0),
            Self::Decay => Some(1),
            Self::Flip => Some(2),
            Self::Group => Some(3),
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Spring => "Focus · Spring",
            Self::Decay => "Focus · Decay",
            Self::Flip => "Focus · FLIP",
            Self::Group => "Focus · Group",
        }
    }
}

/// Applies a typed [`StageCommand`] targeting `"motion"` and returns live feedback text.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_motion_command(
    cmd: &StageCommand,
    stiffness: LocalSignal<f64>,
    damping: LocalSignal<f64>,
    mass: LocalSignal<f64>,
    detent_idx: LocalSignal<usize>,
    puck_x: MotionValue<f32>,
    chip_order: LocalSignal<Vec<usize>>,
    expanded_chip: LocalSignal<Option<usize>>,
    docs_state: Option<DocsState>,
    local_reduced: LocalSignal<bool>,
) -> Option<String> {
    let val = cmd.value.as_deref().unwrap_or_default();
    match cmd.action.as_str() {
        "motion.preset" => {
            let preset = match val.to_ascii_lowercase().as_str() {
                "gentle" => SpringPreset::Gentle,
                "bouncy" => SpringPreset::Bouncy,
                "stiff" => SpringPreset::Stiff,
                _ => SpringPreset::Snappy,
            };
            let s = preset.spec();
            stiffness.set(f64::from(s.stiffness));
            damping.set(f64::from(s.damping));
            mass.set(f64::from(s.mass));
            let next = if detent_idx.peek() == 2 { 0 } else { 2 };
            detent_idx.set(next);
            puck_x.animate(with_spring(DETENTS[next], s).reduced_motion_instant(true));
            Some(format!("Applied {} spring", preset.label()))
        }
        "motion.focus" => {
            let (chip, name) = match val.to_ascii_lowercase().as_str() {
                "spring" => (Some(0), "Spring"),
                "decay" => (Some(1), "Decay"),
                "flip" => (Some(2), "FLIP"),
                "group" => (Some(3), "Group"),
                _ => (None, "All"),
            };
            expanded_chip.set(chip);
            Some(format!("Focused {name}"))
        }
        "motion.impulse" => {
            let next = if detent_idx.peek() == 2 { 0 } else { 2 };
            detent_idx.set(next);
            let spec = nativeview_motion::SpringSpec::new(
                stiffness.peek() as f32,
                damping.peek() as f32,
                mass.peek() as f32,
            );
            puck_x.animate(with_spring(DETENTS[next], spec).reduced_motion_instant(true));
            Some("Triggered spring impulse".to_owned())
        }
        "motion.reorder" => {
            chip_order.with_mut(|v| v.rotate_right(1));
            Some("Reordered FLIP grid".to_owned())
        }
        "motion.reduced" => {
            let next = if let Some(s) = docs_state {
                let target = !s.reduced_motion();
                s.set_reduced_motion(target);
                target
            } else {
                let target = !local_reduced.peek();
                local_reduced.set(target);
                target
            };
            Some(if next { "Reduced motion on" } else { "Reduced motion off" }.to_owned())
        }
        _ => None,
    }
}

/// Compact chapter-focus header & `"Apply to Stage"` strip shown on Motion sibling routes
/// (empty on the overview route so `/docs/modules/motion` keeps its compact `<= 500px` height).
pub(super) fn chapter_bar(chapter: impl Fn() -> MotionChapter + Copy + 'static) -> AnyView {
    AnyView::new(Match::new(chapter, |ch: &MotionChapter| match ch {
        MotionChapter::Overview => AnyView::empty(),
        other => {
            let actions = match other {
                MotionChapter::Spring => vec![
                    StageActionSpec::new("motion-bouncy", "Bouncy", "motion.preset", Some("bouncy"))
                        .for_stage("motion"),
                    StageActionSpec::new("motion-gentle", "Gentle", "motion.preset", Some("gentle"))
                        .for_stage("motion"),
                    StageActionSpec::new("motion-impulse", "Impulse", "motion.impulse", None)
                        .for_stage("motion"),
                ],
                MotionChapter::Decay => vec![
                    StageActionSpec::new("motion-focus-decay", "Decay", "motion.focus", Some("decay"))
                        .for_stage("motion"),
                    StageActionSpec::new("motion-impulse", "Fling", "motion.impulse", None)
                        .for_stage("motion"),
                ],
                MotionChapter::Flip => vec![
                    StageActionSpec::new("motion-reorder", "Reorder FLIP", "motion.reorder", None)
                        .for_stage("motion"),
                    StageActionSpec::new("motion-focus-group", "Group", "motion.focus", Some("group"))
                        .for_stage("motion"),
                ],
                MotionChapter::Group => vec![
                    StageActionSpec::new("motion-reduced", "Toggle Reduced", "motion.reduced", None)
                        .for_stage("motion"),
                    StageActionSpec::new("motion-stiff", "Stiff", "motion.preset", Some("stiff"))
                        .for_stage("motion"),
                ],
                MotionChapter::Overview => Vec::new(),
            };
            AnyView::new(
                Node::new()
                    .test_id("pg-mod-motion-chapter-bar")
                    .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(6.0))
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::row()
                                    .width_pct(100.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween),
                            )
                            .child(
                                Text(other.label())
                                    .test_id("pg-mod-motion-chapter-badge")
                                    .style(|| {
                                        let theme = use_theme();
                                        text(10.5, 600, theme.status.accent.text)
                                            .padding_xy(7.0, 2.0)
                                            .radius(999.0)
                                            .bg(theme.status.accent.subtle)
                                    }),
                            ),
                    )
                    .child(StageActionStrip::new(Some("Apply".to_owned()), actions))
                    .child(Separator::new()),
            )
        }
    }))
}
