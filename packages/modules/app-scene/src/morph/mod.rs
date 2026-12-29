//! Composable cross-surface portal [`LiftController`] and scrubbable multi-detent floating panel
//! morph engine ([`DetentMorphEngine`]), backed by zero-allocation closed-form analytical spring
//! physics ([`MorphSpringSpec`], [`MorphSpringState`]).

mod anchor;
mod detent;
mod lift;
mod spring;

pub use anchor::ScreenAnchorRect;
pub use detent::{
    project_detent, ColorPolarity, DetentKind, DetentMorphConfig, DetentMorphEngine, DetentSpec,
    MorphFrame, MAX_MORPH_DETENTS,
};
pub use lift::{LiftConfig, LiftController, LiftPhase, LiftSnapshot};
pub use spring::{MorphSpringSpec, MorphSpringState};
