//! Sparse 1-word `Shortcuts` core table (`nve.shortcuts`).
//!
//! Attached strictly on the root `ShortcutProvider` node (0 bytes on all other nodes). Backends
//! such as `nve-backend-web` sync active [`ShortcutBindings`] directly from `NodeStore` so
//! `attach_keydown` can call `ev.prevent_default()` synchronously with zero DAG violations.

use nve_store::{NveTable, Res};

use super::resources::ShortcutBindings;

/// Sparse 1-word declarative keyboard shortcut binding table (`nve.shortcuts`).
#[derive(NveTable)]
#[nve_table(name = "nve.shortcuts", storage = "sparse", flags = "publish")]
pub struct Shortcuts {
    #[effect(events)]
    pub bindings: Res<ShortcutBindings>,
}

const _: () = {
    assert!(Shortcuts::DESC.defaults.len() == 1);
};
