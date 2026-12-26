//! Web DOM & SSR adapter for `nativeview-date-text` (`WebTableSystem`).

use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_date_text::{write_iso8601_utc, DateText, StackTextBuf};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

#[cfg(any(target_arch = "wasm32", test))]
mod live;
#[cfg(target_arch = "wasm32")]
mod ticker;

#[cfg(target_arch = "wasm32")]
static NEXT_SYSTEM_ID: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

/// `WebTableSystem` plugin for [`DateText`] (`nv.date_text`), rendering semantic
/// `<time datetime="...">` elements across SSR and live DOM.
///
/// In the browser the text follows the clock on its own: one timer for the page wakes when the
/// next text changes and stops once none can change anymore.
#[derive(Debug, Clone)]
pub struct DateTextWebSystem {
    pinned_epoch_s: Option<i64>,
    /// Node IDs repeat between surfaces; this tells their live texts apart.
    #[cfg(target_arch = "wasm32")]
    id: u64,
}

impl Default for DateTextWebSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTextWebSystem {
    /// Creates a plugin that shows and follows the wall clock.
    #[must_use]
    pub fn new() -> Self {
        Self::at(None)
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic SSR and tests: its text does not tick.
    #[must_use]
    pub fn with_fixed_now(epoch_s: i64) -> Self {
        Self::at(Some(epoch_s))
    }

    fn at(pinned_epoch_s: Option<i64>) -> Self {
        Self {
            pinned_epoch_s,
            #[cfg(target_arch = "wasm32")]
            id: NEXT_SYSTEM_ID.fetch_add(1, core::sync::atomic::Ordering::Relaxed),
        }
    }

    fn sample_clock(&self) -> i64 {
        self.pinned_epoch_s.unwrap_or_else(|| {
            #[cfg(target_arch = "wasm32")]
            {
                ticker::now_ms().div_euclid(1_000)
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |dur| dur.as_secs() as i64)
            }
        })
    }

    /// Shows the current text on `el` and keeps it current. The commit compares with the text it
    /// wrote last, not with what the timer wrote since, so the text is written here again.
    #[cfg(target_arch = "wasm32")]
    fn follow(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<DateText>(node) else {
            return ticker::forget(self.id, node);
        };
        if self.pinned_epoch_s.is_some() {
            return;
        }
        let now_ms = ticker::now_ms();
        el.set_text_content(Some(row.resolve_str(now_ms.div_euclid(1_000), &mut StackTextBuf::new())));
        ticker::follow(self.id, node, el, row, now_ms);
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
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER | WebTableCaps::REMOVE_NODE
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
        ctx.request_connected_sync(node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.follow(store, node, el);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        self.follow(store, node, el);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        ticker::forget(self.id, _node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        ticker::forget_all(self.id);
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
