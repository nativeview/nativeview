//! Single-sourced C++ Direct-FFI & `desktop-menu` pack conformance generator
//! (`pack_direct_conformance.generated.hpp`).

use askama::Template;

use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

use super::{CXX, render_with_cap};

/// Zero-cost `#[repr(transparent)]` menu item identifier for pack-direct conformance vectors.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MenuItemId(pub u32);

impl MenuItemId {
    /// Returns the underlying `u32` menu item identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl core::fmt::Display for MenuItemId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Zero-cost `#[repr(transparent)]` byte length for conformance test payloads.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PayloadByteLen(pub usize);

impl PayloadByteLen {
    /// Returns the underlying `usize` byte length.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0
    }
}

impl core::fmt::Display for PayloadByteLen {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Expected state of one realized native OS menu item.
#[derive(Debug, Clone)]
pub struct PackDirectExpectedMenuItem {
    /// Stable menu item identifier.
    pub item_id: MenuItemId,
    /// Expected realized item label/title.
    pub label: &'static str,
    /// Expected enabled state.
    pub enabled: bool,
    /// Expected checked/toggled state.
    pub checked: bool,
}

/// Plain data evaluated from `nativeview_host_conformance::direct_pack_vectors()`.
#[derive(Debug, Clone)]
pub struct PackDirectConformanceVectors {
    /// Host identifiers covered by the generated C++ suite.
    pub hosts: Vec<&'static str>,
    /// Wire-encoded canonical 6-item `desktop-menu` tree.
    pub menu_items_wire: Vec<u8>,
    /// Wire-encoded incremental `MenuItemPatch` for item 11.
    pub menu_patch_wire: Vec<u8>,
    /// Named invalid DAG menu trees that must fail with `NV_MOD_INVALID_ARG`.
    pub invalid_menu_wires: Vec<(&'static str, Vec<u8>)>,
    /// Expected native menu item snapshots immediately after `set_app_menu`.
    pub expected_menu_initial: Vec<PackDirectExpectedMenuItem>,
    /// Expected native menu item snapshots after `update_item`.
    pub expected_menu_patched: Vec<PackDirectExpectedMenuItem>,
    /// UTF-8 clipboard round-trip payload bytes.
    pub clipboard_utf8_bytes: Vec<u8>,
    /// Length of the >16 KiB clipboard round-trip payload.
    pub clipboard_large_len: PayloadByteLen,
    /// Embedded-NUL clipboard payload bytes that must be rejected.
    pub clipboard_nul_bytes: Vec<u8>,
    /// All `StandardPathKind` discriminants verified against `filesystem::standard_path`.
    pub standard_path_kinds: Vec<u8>,
    /// Valid URL accepted by `linking::can_open_url`.
    pub linking_valid_url: &'static str,
    /// Invalid URL byte sequences rejected by `linking::can_open_url`.
    pub linking_invalid_can_open_urls: Vec<Vec<u8>>,
    /// Blocked-scheme URL rejected by `linking::open_url`.
    pub linking_blocked_open_url: &'static str,
}

#[derive(Template)]
#[template(path = "c/pack_direct_conformance.hpp", escape = "none")]
struct CxxPackDirectConformance<'a> {
    v: &'a PackDirectConformanceVectors,
    module_headers: &'a [&'a str],
}

fn validate(v: &PackDirectConformanceVectors) -> Result<(), CodegenError> {
    let plain = |s: &str| {
        s.bytes()
            .all(|b| (b' '..=b'~').contains(&b) && !matches!(b, b'"' | b'\'' | b'\\'))
    };
    let bad = |msg: String| {
        Err(CodegenError::validation(format!(
            "pack direct conformance: {msg}"
        )))
    };
    for h in &v.hosts {
        if !plain(h) {
            return bad(format!("host `{h}` needs escaping"));
        }
    }
    if v.menu_items_wire.is_empty()
        || v.menu_patch_wire.is_empty()
        || v.clipboard_utf8_bytes.is_empty()
        || v.clipboard_nul_bytes.is_empty()
        || v.standard_path_kinds.is_empty()
    {
        return bad("generated C++ byte arrays must be non-empty".to_owned());
    }
    for (name, bytes) in &v.invalid_menu_wires {
        if !plain(name) {
            return bad(format!("invalid menu case `{name}` needs escaping"));
        }
        if bytes.is_empty() {
            return bad(format!(
                "invalid menu case `{name}` wire payload must be non-empty"
            ));
        }
    }
    for item in v
        .expected_menu_initial
        .iter()
        .chain(v.expected_menu_patched.iter())
    {
        if !plain(item.label) {
            return bad(format!("menu label `{}` needs escaping", item.label));
        }
    }
    if !plain(v.linking_valid_url) || !plain(v.linking_blocked_open_url) {
        return bad("linking URL constant needs escaping".to_owned());
    }
    Ok(())
}

/// Generates `pack_direct_conformance.generated.hpp` in `packages/core/host-cxx/tests/support/`.
pub fn generate_pack_direct_conformance_files(
    v: &PackDirectConformanceVectors,
    module_headers: &[&str],
) -> Result<Vec<GeneratedFile>, CodegenError> {
    validate(v)?;
    let path = format!(
        "{CXX}/tests/support/include/nv/host/testing/pack_direct_conformance.generated.hpp"
    );
    Ok(vec![render_with_cap(
        &CxxPackDirectConformance { v, module_headers },
        path,
        256 * 1024,
    )?])
}
