//! `Presence` and presence exits end to end: the view against the native hook, when an exit
//! settles, and how a settled exit reaches `Presence` from a C-ABI hook.

mod c_abi;
#[cfg(feature = "view")]
mod settle;
#[cfg(feature = "view")]
pub(crate) mod view;
#[cfg(feature = "view")]
mod visits;
