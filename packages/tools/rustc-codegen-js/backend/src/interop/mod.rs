//! Calling into the JavaScript host: the marker functions a Rust crate declares, the formats their
//! `link_section`s carry, and the lowering of each to plain JavaScript.
//!
//! * [`lower_block`]: a `js!{}` block of JavaScript written in Rust source, whose format is [`block`];
//! * [`lower_extern`]: a call to a `#[js_extern]` interface, whose format is [`descriptor`];
//! * [`map`]: the host `Map` behind `nativeview-js-host`'s collections.

pub(crate) mod alloc_markers;
pub(crate) mod block;
pub(crate) mod descriptor;
pub(crate) mod hmap;
pub(crate) mod lower_block;
pub(crate) mod lower_extern;
pub(crate) mod map;
pub(crate) mod str;
pub(crate) mod vec;

/// The payload after `prefix` in the `link_section` of `def_id`, or `None` when it has none or
/// another prefix: how a marker function hands its format to the backend.
pub(crate) fn link_section_payload(
    tcx: rustc_middle::ty::TyCtxt<'_>,
    def_id: rustc_hir::def_id::DefId,
    prefix: &str,
) -> Option<String> {
    let section = tcx.codegen_fn_attrs(def_id).link_section?;
    section.as_str().strip_prefix(prefix).map(str::to_owned)
}
