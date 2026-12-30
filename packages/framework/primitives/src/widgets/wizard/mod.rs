//! Headless multi-step wizard state machine ([`WizardState`], [`WizardHandle`], [`use_wizard`]).

pub mod handle;
pub mod state;
mod validation;

pub use handle::{WizardHandle, use_wizard};
pub use state::{
    StepStatus, ValidationTicket, WizardDirection, WizardMode, WizardState, WizardStep,
    WizardValidationResult,
};
