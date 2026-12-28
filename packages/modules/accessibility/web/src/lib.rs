//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.table_semantics`
//! ([`TableSemanticsWebSystem`]).
//!
//! Emits WAI-ARIA table/grid metadata (`aria-rowcount`, `aria-colcount`, `aria-rowindex`,
//! `aria-colindex`, `aria-rowspan`, `aria-colspan`, `aria-sort`) identically in SSR
//! (`write_ssr_attrs`) and live DOM (`commit_node`) with dirty-word gating and stack-formatted
//! integers (zero heap allocations on SSR).
//!
//! ## Registration
//!
//! [`install_accessibility_web`] registers the system on a `WebBackend`;
//! [`register_accessibility_web_tables`] does the same on a bare `WebTableRegistry`.
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_accessibility_web::install_accessibility_web(&mut web);
//! ```

use nativeview_abi::num::format_u64;
pub use nativeview_accessibility::{
    ALL_SET_SEMANTICS_ATTRS, ALL_TABLE_SEMANTICS_ATTRS, AriaSortDirection, SetSemantics,
    TableSemantics, TableSortDirection,
};
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

const ROW_COUNT_MASK: u32 = 1u32 << TableSemantics::ROW_COUNT.word();
const COL_COUNT_MASK: u32 = 1u32 << TableSemantics::COL_COUNT.word();
const ROW_INDEX_MASK: u32 = 1u32 << TableSemantics::ROW_INDEX.word();
const COL_INDEX_MASK: u32 = 1u32 << TableSemantics::COL_INDEX.word();
const ROW_SPAN_MASK: u32 = 1u32 << TableSemantics::ROW_SPAN.word();
const COL_SPAN_MASK: u32 = 1u32 << TableSemantics::COL_SPAN.word();
const SORT_MASK: u32 = 1u32 << TableSemantics::SORT.word();

const POS_IN_SET_MASK: u32 = 1u32 << SetSemantics::POS_IN_SET.word();
const SET_SIZE_MASK: u32 = 1u32 << SetSemantics::SET_SIZE.word();

/// [`WebTableSystem`] plugin for [`SetSemantics`] (`nv.set_semantics`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SetSemanticsWebSystem;

impl SetSemanticsWebSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

/// [`WebTableSystem`] plugin for [`TableSemantics`] (`nv.table_semantics`).
#[derive(Debug, Default, Clone, Copy)]
pub struct TableSemanticsWebSystem;

impl TableSemanticsWebSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

/// Registers [`TableSemanticsWebSystem`] and [`SetSemanticsWebSystem`] into a [`WebTableRegistry`].
#[inline]
pub fn register_accessibility_web_tables(registry: &mut WebTableRegistry) {
    registry.register(TableSemanticsWebSystem);
    registry.register(SetSemanticsWebSystem);
}

/// Installs [`TableSemanticsWebSystem`] and [`SetSemanticsWebSystem`] on a [`WebBackend`].
#[inline]
pub fn install_accessibility_web(backend: &mut WebBackend) {
    backend.register_table_system(TableSemanticsWebSystem);
    backend.register_table_system(SetSemanticsWebSystem);
}

impl WebTableSystem for SetSemanticsWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        SetSemantics::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        10
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        if let Some(ss) = store.try_row::<SetSemantics>(node) {
            ss.visit_aria_attrs(|name, val| write_attr(name, val, out));
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(ss) = store.try_row::<SetSemantics>(node) else {
            for attr in ALL_SET_SEMANTICS_ATTRS {
                ctx.remove_attr(node, attr);
            }
            return;
        };
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        let mut buf = [0u8; 24];
        for (mask, attr, val) in [
            (POS_IN_SET_MASK, "aria-posinset", ss.pos_in_set()),
            (SET_SIZE_MASK, "aria-setsize", ss.set_size()),
        ] {
            if sync_all || (dirty_words & mask) != 0 {
                if val > 0 {
                    ctx.set_attr(node, attr, format_u64(&mut buf, u64::from(val)));
                } else {
                    ctx.remove_attr(node, attr);
                }
            }
        }
    }
}

impl WebTableSystem for TableSemanticsWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TableSemantics::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        10
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        if let Some(ts) = store.try_row::<TableSemantics>(node) {
            ts.visit_aria_attrs(|name, val| write_attr(name, val, out));
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(ts) = store.try_row::<TableSemantics>(node) else {
            for attr in ALL_TABLE_SEMANTICS_ATTRS {
                ctx.remove_attr(node, attr);
            }
            return;
        };
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        let mut buf = [0u8; 24];

        for (mask, attr, val) in [
            (ROW_COUNT_MASK, "aria-rowcount", ts.row_count()),
            (COL_COUNT_MASK, "aria-colcount", ts.col_count()),
            (ROW_INDEX_MASK, "aria-rowindex", ts.row_index().raw()),
            (COL_INDEX_MASK, "aria-colindex", ts.col_index().raw()),
        ] {
            if sync_all || (dirty_words & mask) != 0 {
                if val > 0 {
                    ctx.set_attr(node, attr, format_u64(&mut buf, u64::from(val)));
                } else {
                    ctx.remove_attr(node, attr);
                }
            }
        }

        for (mask, attr, val) in [
            (ROW_SPAN_MASK, "aria-rowspan", ts.row_span()),
            (COL_SPAN_MASK, "aria-colspan", ts.col_span()),
        ] {
            if sync_all || (dirty_words & mask) != 0 {
                if val > 1 {
                    ctx.set_attr(node, attr, format_u64(&mut buf, u64::from(val)));
                } else {
                    ctx.remove_attr(node, attr);
                }
            }
        }

        if sync_all || (dirty_words & SORT_MASK) != 0 {
            if let Some(sort) = ts.sort() {
                ctx.set_attr(node, "aria-sort", sort.as_aria_str());
            } else {
                ctx.remove_attr(node, "aria-sort");
            }
        }
    }
}
