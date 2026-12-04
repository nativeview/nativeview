//! [`HtmlTableCellWebSystem`]: HTML `<th>`/`<td>` attributes (`scope`, `colspan`, `rowspan`,
//! `headers`, `abbr`) emitted identically on SSR and live DOM commits.

use nativeview_abi::num::format_u64;
use nativeview_backend_web::html::write_attr as push_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_web_html::HtmlTableCell;

/// `WebTableSystem` plugin for [`HtmlTableCell`] (`nv.html.table_cell`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlTableCellWebSystem;

impl WebTableSystem for HtmlTableCellWebSystem {
    fn slot(&self) -> TableSlot {
        HtmlTableCell::slot()
    }

    fn priority(&self) -> u8 {
        40
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<HtmlTableCell>(node) else {
            return;
        };
        if let Some(scope) = row.scope() {
            push_attr("scope", scope.as_html_attr(), out);
        }
        let mut buf = [0u8; 24];
        let cs = row.colspan();
        if cs > 1 {
            push_attr("colspan", format_u64(&mut buf, u64::from(cs)), out);
        }
        let rs = row.rowspan();
        if rs > 1 {
            push_attr("rowspan", format_u64(&mut buf, u64::from(rs)), out);
        }
        let headers = row.headers();
        if !headers.is_empty() {
            push_attr("headers", headers, out);
        }
        let abbr = row.abbr();
        if !abbr.is_empty() {
            push_attr("abbr", abbr, out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<HtmlTableCell>(node) else {
            return;
        };
        if let Some(scope) = row.scope() {
            ctx.set_attr(node, "scope", scope.as_html_attr());
        } else {
            ctx.remove_attr(node, "scope");
        }
        let mut buf = [0u8; 24];
        let cs = row.colspan();
        if cs > 1 {
            ctx.set_attr(node, "colspan", format_u64(&mut buf, u64::from(cs)));
        } else {
            ctx.remove_attr(node, "colspan");
        }
        let rs = row.rowspan();
        if rs > 1 {
            ctx.set_attr(node, "rowspan", format_u64(&mut buf, u64::from(rs)));
        } else {
            ctx.remove_attr(node, "rowspan");
        }
        for (attr, val) in [("headers", row.headers()), ("abbr", row.abbr())] {
            if !val.is_empty() {
                ctx.set_attr(node, attr, val);
            } else {
                ctx.remove_attr(node, attr);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_backend_web::WebStoreRenderer;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_web_html::{HtmlCellScope, HtmlSemantics, HtmlTableCell, SemanticElement};

    use crate::register_web_html_systems;

    #[test]
    fn html_table_cell_emits_and_clears_attrs_identically_on_live_and_ssr() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (cap, cg, col, th, td) = {
            let mut tx = store.tx();
            let cap = tx.create();
            tx.edit::<HtmlSemantics>(cap).element(Some(SemanticElement::Caption));
            let cg = tx.create();
            tx.edit::<HtmlSemantics>(cg).element(Some(SemanticElement::Colgroup));
            let col = tx.create();
            tx.edit::<HtmlSemantics>(col).element(Some(SemanticElement::Col));
            tx.set_children(cg, &[col]);

            let th = tx.create();
            tx.edit::<HtmlSemantics>(th).element(Some(SemanticElement::Th));
            tx.edit::<HtmlTableCell>(th)
                .scope(Some(HtmlCellScope::Col))
                .colspan(2)
                .rowspan(3)
                .headers("grp-a")
                .abbr("Rev");

            let td = tx.create();
            tx.edit::<HtmlSemantics>(td).element(Some(SemanticElement::Td));
            tx.edit::<HtmlTableCell>(td).colspan(1).rowspan(0);

            tx.set_children(NodeId::ROOT, &[cap, cg, th, td]);
            tx.commit_into(&mut changes);
            (cap, cg, col, th, td)
        };

        let mut renderer = WebStoreRenderer::new();
        register_web_html_systems(renderer.registry_mut());
        renderer.commit(&store, &changes).unwrap();

        assert_eq!(renderer.realized(cap).unwrap().tag, "caption");
        assert_eq!(renderer.realized(cg).unwrap().tag, "colgroup");
        assert_eq!(renderer.realized(col).unwrap().tag, "col");

        let ssr = renderer.render_ssr(&store, NodeId::ROOT);
        assert!(ssr.contains("<caption "));
        assert!(ssr.contains("<colgroup "));
        assert!(ssr.contains("<col ") && !ssr.contains("</col>"), "col must be void: {ssr}");
        assert!(ssr.contains("scope=\"col\""));
        assert!(ssr.contains("colspan=\"2\""));
        assert!(ssr.contains("rowspan=\"3\""));
        assert!(ssr.contains("headers=\"grp-a\""));
        assert!(ssr.contains("abbr=\"Rev\""));
        // Default colspan=1 / rowspan=0 must be omitted on <td>.
        assert!(!ssr.contains("colspan=\"1\""));
        assert!(!ssr.contains("rowspan=\"0\""));

        let th_attrs = renderer.plugin_attrs(th);
        for (k, v) in [
            ("scope", "col"),
            ("colspan", "2"),
            ("rowspan", "3"),
            ("headers", "grp-a"),
            ("abbr", "Rev"),
        ] {
            assert!(
                th_attrs.iter().any(|(ak, av)| ak == k && av == v),
                "missing live attr {k}={v} in {th_attrs:?}"
            );
        }
        assert!(renderer.plugin_attrs(td).is_empty());

        // Reset every HtmlTableCell field -> live and SSR attributes cleanly removed.
        {
            let mut tx = store.tx();
            tx.edit::<HtmlTableCell>(th)
                .scope(None)
                .colspan(1)
                .rowspan(0)
                .headers("")
                .abbr("");
            tx.commit_into(&mut changes);
        }
        renderer.commit(&store, &changes).unwrap();
        assert!(
            renderer.plugin_attrs(th).is_empty(),
            "reset cell attrs must be removed: {:?}",
            renderer.plugin_attrs(th)
        );
        let ssr_after = renderer.render_ssr(&store, NodeId::ROOT);
        for attr in ["scope=", "colspan=", "rowspan=", "headers=", "abbr="] {
            assert!(!ssr_after.contains(attr), "stale {attr} remained in SSR: {ssr_after}");
        }
    }
}
