//! Desktop wheel/trackpad scroll input translation and vsync momentum ticking.

pub(crate) mod input;
pub(crate) mod tick;

#[cfg(test)]
mod keydown_tests;
#[cfg(test)]
mod physics_e2e_tests;
