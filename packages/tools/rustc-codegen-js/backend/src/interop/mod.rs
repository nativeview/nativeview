//! Calling into the JavaScript host: the marker functions a Rust crate declares, recognized by
//! their `link_section`, and the lowering of each to plain JavaScript.
//!
//! * [`map`]: the host `Map` behind `nativeview-js-host`'s collections;
//! * [`hmap`], [`vec`], [`str`], [`alloc_markers`]: the JS-native storage of the patched sysroot's
//!   `HashMap`, `Vec`, `String`, `Box`, `Rc` and `Arc`.

pub(crate) mod alloc_markers;
pub(crate) mod hmap;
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
