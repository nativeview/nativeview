use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NvTable, TableSlot};

use super::*;

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "web.test.deco_inner_html", storage = "sparse")]
struct TestInnerHtml {
    /// `0` clears plugin innerHTML; `1` writes `"Book a table"`; `2` writes `"Table booked"`.
    #[effect(paint)]
    state: u32,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "web.test.deco_overlay", storage = "sparse")]
struct TestOverlay {
    #[effect(paint)]
    active: bool,
}

struct TestInnerHtmlSys;

impl WebTableSystem for TestInnerHtmlSys {
    fn slot(&self) -> TableSlot {
        TestInnerHtml::slot()
    }

    fn priority(&self) -> u8 {
        10
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::NONE
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        match store.try_row::<TestInnerHtml>(node).map_or(0, |r| r.state()) {
            1 => ctx.set_inner_html(node, "Book a table".to_owned()),
            2 => ctx.set_inner_html(node, "Table booked".to_owned()),
            _ => ctx.clear_inner_html(node),
        }
    }
}

struct TestOverlaySys;

impl WebTableSystem for TestOverlaySys {
    fn slot(&self) -> TableSlot {
        TestOverlay::slot()
    }

    fn priority(&self) -> u8 {
        50
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::DECORATION
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let active = store.try_row::<TestOverlay>(node).is_some_and(|r| r.active());
        if !active {
            let _ = ctx.clear_decoration(node);
            return;
        }
        if ctx.current_decoration_element(node).is_some() {
            return;
        }
        let doc = web_sys::window().expect("window").document().expect("document");
        let label = doc.create_element("label").expect("label");
        let _ = label.set_attribute("data-nv-test-deco", "");
        ctx.set_decoration_element(node, "label[data-nv-test-deco]", label);
    }
}

#[wasm_bindgen_test]
fn set_and_clear_inner_html_preserve_trailing_decorations() {
    let container = make_mount_container("nv-wasm-dom-decorations-inner-html");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(TestInnerHtmlSys);
    backend.register_table_system(TestOverlaySys);

    let btn = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<TestInnerHtml>(n).state(1);
        tx.edit::<TestOverlay>(n).active(true);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial commit");

    let el = query_node(&container, btn).expect("mounted button");
    assert_eq!(el.text_content().as_deref(), Some("Book a table"));
    let deco = el
        .query_selector("label[data-nv-decoration][data-nv-test-deco]")
        .expect("query")
        .expect("initial decoration attached");

    // Mutate only `TestInnerHtml` (leaving `TestOverlay` untouched so its `commit_node` does not
    // re-run): `set_inner_html` replaces children and must re-append the existing decoration.
    {
        let mut tx = store.tx();
        tx.edit::<TestInnerHtml>(btn).state(2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("label update commit");

    assert_eq!(el.text_content().as_deref(), Some("Table booked"));
    let after_update = el
        .query_selector("label[data-nv-decoration][data-nv-test-deco]")
        .expect("query")
        .expect("decoration must survive set_inner_html");
    assert!(deco.is_same_node(Some(&after_update)), "same decoration element re-appended");

    // Clearing plugin innerHTML must also preserve the trailing decoration.
    {
        let mut tx = store.tx();
        tx.edit::<TestInnerHtml>(btn).state(0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("clear commit");

    let after_clear = el
        .query_selector("label[data-nv-decoration][data-nv-test-deco]")
        .expect("query")
        .expect("decoration must survive clear_inner_html");
    assert!(deco.is_same_node(Some(&after_clear)), "same decoration element after clear");

    drop(backend);
    container.remove();
}
