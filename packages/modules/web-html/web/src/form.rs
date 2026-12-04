//! `WebTableSystem` plugin for [`HtmlForm`] (`nv.html.form`): `<form>` tag, SSR & live DOM
//! attributes, lazy `wasm32` `submit` root delegation, and pre-hydration `Submit` replay.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_web::html::write_attr as push_attr;
use nativeview_backend_web::{
    is_safe_web_url, WebEventState, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_web_html::{HtmlForm, HtmlFormEvent, HtmlFormEventBufExt};

/// `WebTableSystem` plugin for [`HtmlForm`] (`nv.html.form`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlFormWebSystem;

impl WebTableSystem for HtmlFormWebSystem {
    fn slot(&self) -> TableSlot {
        HtmlForm::slot()
    }

    fn priority(&self) -> u8 {
        50
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SUBMIT_TARGET
    }

    fn tracked_events_word(&self) -> Option<u8> {
        Some(HtmlForm::DESC.events_word)
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("form")
    }

    fn matches_submit_replay(
        &self,
        store: &NodeStore,
        state: &WebEventState,
        node: NodeId,
    ) -> bool {
        store.has::<HtmlForm>(node)
            || state.listens_slot(HtmlForm::slot(), node, HtmlFormEvent::Submit.event_id())
    }

    fn push_submit_replay(
        &self,
        surface_id: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: &str,
        events: &mut EventBatchBuf,
    ) -> bool {
        events.push_form_submit(surface_id, node, timestamp, value);
        true
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<HtmlForm>(node) else {
            return;
        };
        let action = row.action();
        if !action.is_empty() && is_safe_web_url(action) {
            push_attr("action", action, out);
        }
        let target = row.target();
        if !target.is_empty() {
            push_attr("target", target, out);
        }
        let name = row.name();
        if !name.is_empty() {
            push_attr("name", name, out);
        }
        if let Some(m) = row.method() {
            push_attr("method", m.as_html_attr(), out);
        }
        if let Some(e) = row.enctype() {
            push_attr("enctype", e.as_html_attr(), out);
        }
        if row.novalidate() {
            out.push_str(" novalidate");
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<HtmlForm>(node) else {
            return;
        };
        let action = row.action();
        if !action.is_empty() && is_safe_web_url(action) {
            ctx.set_attr(node, "action", action);
        } else {
            ctx.remove_attr(node, "action");
        }
        for (attr, val) in [("target", row.target()), ("name", row.name())] {
            if !val.is_empty() {
                ctx.set_attr(node, attr, val);
            } else {
                ctx.remove_attr(node, attr);
            }
        }
        if let Some(m) = row.method() {
            ctx.set_attr(node, "method", m.as_html_attr());
        } else {
            ctx.remove_attr(node, "method");
        }
        if let Some(e) = row.enctype() {
            ctx.set_attr(node, "enctype", e.as_html_attr());
        } else {
            ctx.remove_attr(node, "enctype");
        }
        if row.novalidate() {
            ctx.set_attr(node, "novalidate", "");
        } else {
            ctx.remove_attr(node, "novalidate");
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let slot = HtmlForm::slot();
        let submit_ev = HtmlFormEvent::Submit.event_id();
        if !ctx.state.has_active_slot_event(slot, submit_ev) {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        ctx.on_root("submit", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let Some(&(id, _)) =
                sinks.find(&chain, |st, id| st.listens_slot(slot, id, submit_ev))
            else {
                return;
            };
            ev.prevent_default();
            sinks.emit(|q, sid, ts| q.push_form_submit(sid, id, ts, ""));
        });
    }
}
