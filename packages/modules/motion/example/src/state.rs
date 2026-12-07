//! Pure state and transition presets for the standalone Motion showcase.

use nativeview_motion::{EasingCurve, SpringSpec, StepPosition, TransitionSpec, Transitions};
use nativeview_store::Rgba;

/// Transition timing presets demonstrated in the Motion showcase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionPreset {
    SnappySpring,
    BouncySpring,
    SmoothEase,
    Stepped,
}

impl MotionPreset {
    pub const ALL: [Self; 4] = [
        Self::SnappySpring,
        Self::BouncySpring,
        Self::SmoothEase,
        Self::Stepped,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SnappySpring => "Snappy Spring",
            Self::BouncySpring => "Bouncy Spring",
            Self::SmoothEase => "Smooth Ease",
            Self::Stepped => "Stepped (5)",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::SnappySpring => "preset-snappy",
            Self::BouncySpring => "preset-bouncy",
            Self::SmoothEase => "preset-ease",
            Self::Stepped => "preset-stepped",
        }
    }

    #[must_use]
    pub fn transitions(self) -> Transitions {
        let spec = match self {
            Self::SnappySpring => TransitionSpec::all(320)
                .easing(EasingCurve::Spring(SpringSpec::snappy())),
            Self::BouncySpring => TransitionSpec::all(460)
                .easing(EasingCurve::Spring(SpringSpec::bouncy())),
            Self::SmoothEase => TransitionSpec::all(280).easing(EasingCurve::EaseInOut),
            Self::Stepped => TransitionSpec::all(300).easing(EasingCurve::Step {
                count: 5,
                position: StepPosition::JumpEnd,
            }),
        };
        Transitions::new([spec])
    }
}

/// Interactive visual + transform poses animated by `nv.motion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagePose {
    Resting,
    Elevated,
    Accent,
}

impl StagePose {
    pub const ALL: [Self; 3] = [Self::Resting, Self::Elevated, Self::Accent];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Resting => "Resting",
            Self::Elevated => "Elevated",
            Self::Accent => "Accent",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Resting => "pose-resting",
            Self::Elevated => "pose-elevated",
            Self::Accent => "pose-accent",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Resting => Self::Elevated,
            Self::Elevated => Self::Accent,
            Self::Accent => Self::Resting,
        }
    }

    #[must_use]
    pub const fn visual(self) -> PoseVisual {
        match self {
            Self::Resting => PoseVisual {
                background: Rgba::rgb(37, 99, 235),
                border_color: Rgba::rgb(147, 197, 253),
                border_radius: 10.0,
                opacity: 0.92,
                translate_x: 0.0,
                translate_y: 0.0,
                scale: 1.0,
                rotate_deg: 0.0,
            },
            Self::Elevated => PoseVisual {
                background: Rgba::rgb(16, 185, 129),
                border_color: Rgba::rgb(167, 243, 208),
                border_radius: 26.0,
                opacity: 1.0,
                translate_x: 160.0,
                translate_y: -10.0,
                scale: 1.12,
                rotate_deg: 6.0,
            },
            Self::Accent => PoseVisual {
                background: Rgba::rgb(244, 63, 94),
                border_color: Rgba::rgb(254, 205, 211),
                border_radius: 44.0,
                opacity: 0.78,
                translate_x: 310.0,
                translate_y: 8.0,
                scale: 0.92,
                rotate_deg: -8.0,
            },
        }
    }
}

/// Resolved visual + transform targets for one [`StagePose`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoseVisual {
    pub background: Rgba,
    pub border_color: Rgba,
    pub border_radius: f32,
    pub opacity: f32,
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale: f32,
    pub rotate_deg: f32,
}
