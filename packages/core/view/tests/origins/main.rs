//! Everything on screen leads back to the place that wrote it.
#![cfg(test)]
#![cfg(all(feature = "origins", feature = "macros"))]

#[macro_use]
mod support;

mod edits;
mod passed_on;
mod session;
mod values;
mod written;
