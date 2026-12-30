//! A MIR body as structured JavaScript: the control flow graph handed to the structurizer
//! ([`cfg`]), what the body does with each local ([`uses`], [`tag`]), the expression queue that
//! fuses three-address temporaries back into expressions ([`queue`]) and the region tree printed
//! as statements ([`emit`]). Both lowerings start from the body that [`retype`] hands out.

pub(crate) mod cfg;
pub(crate) mod emit;
pub(crate) mod queue;
pub(crate) mod retype;
pub(crate) mod tag;
pub(crate) mod uses;
