//! Calling into the JavaScript host: the marker functions a Rust crate declares, the formats their
//! `link_section`s carry, and the lowering of each to plain JavaScript.
//!
//! * [`lower_block`]: a `js!{}` block of JavaScript written in Rust source, whose format is [`block`];
//! * [`lower_extern`]: a call to a `#[js_extern]` interface, whose format is [`descriptor`];
//! * [`map`]: the host `Map` behind `nativeview-js-host`'s collections.

pub(crate) mod block;
pub(crate) mod descriptor;
pub(crate) mod lower_block;
pub(crate) mod lower_extern;
pub(crate) mod map;
