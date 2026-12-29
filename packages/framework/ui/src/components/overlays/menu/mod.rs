//! What [`crate::DropdownMenu`], [`crate::ContextMenu`] and menus that open at a place have in common: the panel, its rows and
//! the submenus. [`crate::parts`] publishes them, so that a copied `DropdownMenu` needs only its own file.

pub(crate) mod panel;
pub mod row;
pub(crate) mod sub;
