//! Six composable procedural tactile hardware controls sharing [`super::stage::TactileStageState`].

pub mod clock;
pub mod fader;
pub mod rotary;
pub mod switches;

pub use clock::{AnalogClock, INITIAL_CLOCK_SECONDS};
pub use fader::MixerFader;
pub use rotary::{KnurledKnob, ThermostatDial};
pub use switches::{MechanicalToggle, PillSwitch};
