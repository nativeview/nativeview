//! Descriptors, validation and string helpers of flat `u32`-word resources: operation streams
//! ([`op`]) and records read by field ([`record`], checked by [`rules`]).

pub(crate) mod op;
pub(crate) mod op_str;
pub(crate) mod record;
pub(crate) mod resource_uri;
pub(crate) mod rules;
