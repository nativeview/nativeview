//! Everything on screen leads back to the place that wrote it.
#![cfg(all(feature = "origins", feature = "macros"))]

#[macro_use]
mod support;

mod passed_on;
mod written;
