//! Web DOM & SSR adapter for `nativeview-date-text` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_date_text::{write_iso8601_utc, DateText, StackTextBuf};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// `WebTableSystem` plugin for [`DateText`] (`nv.date_text`), rendering semantic
/// `<time datetime="...">` elements across SSR and live DOM.
#[derive(Debug, Default, Clone, Copy)]
pub struct DateTextWebSystem {
    pinned_epoch_s: Option<i64>,
}

impl DateTextWebSystem {
    /// Creates a plugin reading the platform wall clock at render/commit time.
    #[inline]
    pub const fn new() -> Self {
        Self {
            pinned_epoch_s: None,
        }
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic SSR and tests.
    #[inline]
    pub const fn with_fixed_now(epoch_s: i64) -> Self {
        Self {
            pinned_epoch_s: Some(epoch_s),
        }
    }

    #[inline]
    fn sample_clock(&self) -> i64 {
        match self.pinned_epoch_s {
            Some(ts) => ts,
            None => {
                #[cfg(target_arch = "wasm32")]
                {
                    (js_sys::Date::now() * 0.001) as i64
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |dur| dur.as_secs() as i64)
                }
            }
        }
    }
}

impl WebTableSystem for DateTextWebSystem {
    fn slot(&self) -> TableSlot {
        DateText::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("time")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<DateText>(node) else {
            return;
        };
        write_attr("data-nv-date-mode", row.mode().as_str(), out);
        if let Some(epoch_s) = row.datetime_epoch_s() {
            let mut iso = StackTextBuf::new();
            write_iso8601_utc(epoch_s, &mut iso);
            write_attr("datetime", iso.as_str(), out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        let Some(row) = store.try_row::<DateText>(node) else {
            return false;
        };
        let mut stack = StackTextBuf::new();
        let text = row.resolve_str(self.sample_clock(), &mut stack);
        push_text_escaped(text, out);
        true
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<DateText>(node) else {
            return;
        };
        ctx.set_attr(node, "data-nv-date-mode", row.mode().as_str());
        let mut stack = StackTextBuf::new();
        if let Some(epoch_s) = row.datetime_epoch_s() {
            write_iso8601_utc(epoch_s, &mut stack);
            ctx.set_attr(node, "datetime", stack.as_str());
        } else {
            ctx.remove_attr(node, "datetime");
        }
        let text = row.resolve_str(self.sample_clock(), &mut stack);
        let mut escaped = String::with_capacity(text.len());
        push_text_escaped(text, &mut escaped);
        ctx.set_inner_html(node, escaped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_date_text::DateTextMode;
    use nativeview_engine::StoreBackend;
    use nativeview_store::ChangeSet;

    #[test]
    fn date_text_web_renders_time_element_with_iso_datetime_and_escaped_fallback() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let countdown = tx.create();
        let fallback_only = tx.create();
        tx.edit::<DateText>(countdown)
            .start_epoch_s(1_709_215_509)
            .target_epoch_s(1_709_215_599)
            .mode(DateTextMode::BoundedCountdown);
        tx.edit::<DateText>(fallback_only)
            .mode(DateTextMode::Timer)
            .fallback("<pending>");
        tx.set_children(NodeId::ROOT, &[countdown, fallback_only]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(DateTextWebSystem::with_fixed_now(1_709_215_539));
        let html = web.render_html(&store);
        assert!(html.contains("<time"), "{html}");
        assert!(html.contains("datetime=\"2024-02-29T14:06:39Z\""), "{html}");
        assert!(html.contains(">1:00</time>"), "{html}");
        assert!(html.contains("&lt;pending&gt;</time>"), "escapes fallback text: {html}");

        web.commit(&store, &changes).expect("commit");
        assert_eq!(web.renderer().plugin_inner_html(countdown), Some("1:00"));
        assert_eq!(
            web.renderer().plugin_inner_html(fallback_only),
            Some("&lt;pending&gt;")
        );
    }
}
