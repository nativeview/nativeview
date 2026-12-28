//! Desktop wheel/trackpad scroll input translation and vsync momentum ticking.

pub(crate) mod input;
pub(crate) mod tick;

#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod keydown_tests;
#[cfg(test)]
mod keyboard_tests;
