//! Multi-control `WebTableCaps::VALUE_CONTROL` opt-in isolation and zero-plugin `WebBackend` tests.

use nativeview_backend_web::{WebBackend, WebEventState, WebTableCaps, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::TextContent;
use nativeview_text_input::TextInput;
use nativeview_text_input_web::TextInputWebSystem;

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.web_select_ctrl", storage = "sparse")]
struct TestSelectControl {
    #[effect(paint)]
    pub selected: nativeview_store::Str,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.web_all_caps_non_ctrl", storage = "sparse")]
struct TestAllCapsPlugin {
    #[effect(paint)]
    pub active: bool,
}

struct SelectControlSystem;
impl WebTableSystem for SelectControlSystem {
    fn slot(&self) -> TableSlot {
        TestSelectControl::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::VALUE_CONTROL
    }
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("select")
    }
    fn control_value<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.try_row::<TestSelectControl>(node).map(|r| r.selected())
    }
}

struct AllCapsNonControlSystem;
impl WebTableSystem for AllCapsNonControlSystem {
    fn slot(&self) -> TableSlot {
        TestAllCapsPlugin::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::ALL
    }
}

#[test]
fn plain_controls_inherit_alignment_without_overriding_their_own_style() {
    use nativeview_tables::tables::{TextAlign, Typography};
    let mut web = WebBackend::new();
    web.register_table_system(TextInputWebSystem::new());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let parent = tx.create();
    let input = tx.create();
    let area = tx.create();
    let own = tx.create();
    tx.set_children(NodeId::ROOT, &[parent]);
    tx.set_children(parent, &[input, area, own]);
    tx.edit::<Typography>(parent).text_align(TextAlign::Center);
    tx.edit::<Typography>(own).text_align(TextAlign::Right);
    tx.edit::<TextInput>(input).value("name");
    tx.edit::<TextInput>(area).multiline(true).value("notes");
    tx.edit::<TextInput>(own).value("price");
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("commit");
    let page = web.render_ssr(&store);
    let css = format!("{}{}", page.html, page.style_css);
    assert!(css.contains("text-align:inherit"), "{css}");
    assert!(css.contains("text-align:right"), "{css}");
    assert!(css.contains("text-align:center"), "{css}");
}

#[test]
fn value_control_is_opt_in_and_text_input_never_hijacks_other_controls() {
    let mut web = WebBackend::new();
    let ti_sys = TextInputWebSystem::new();
    web.register_table_system(ti_sys.clone());
    web.register_table_system(SelectControlSystem);
    web.register_table_system(AllCapsNonControlSystem);

    let reg = web.table_registry();
    assert!(!WebTableCaps::ALL.contains(WebTableCaps::VALUE_CONTROL));
    assert_eq!(reg.value_control_mask() & TestAllCapsPlugin::slot().bit(), 0);
    assert_ne!(reg.value_control_mask() & TextInput::slot().bit(), 0);
    assert_ne!(reg.value_control_mask() & TestSelectControl::slot().bit(), 0);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut ev_state = WebEventState::new();
    let control_mask = web.table_registry().value_control_mask();

    // Mount only a `<select>` + `AllCapsNonControlSystem` node (zero `TextInput` nodes).
    let (sel, plain) = {
        let mut tx = store.tx();
        let s = tx.create();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[s, p]);
        tx.edit::<TestSelectControl>(s).selected("opt-a");
        tx.edit::<TestAllCapsPlugin>(p);
        tx.commit_into(&mut changes);
        (s, p)
    };
    web.commit(&store, &changes).unwrap();
    ev_state.sync_with_controls(&store, &changes, control_mask, |_, _, _| {});

    assert!(ev_state.is_value_control(sel));
    assert!(!ev_state.is_value_control(plain));
    assert_eq!(ev_state.value_control_count, 1);
    assert_eq!(ti_sys.mounted_node_count(), 0);
    assert!(!ti_sys.wants_root_listeners(&ev_state));
    assert!(!ti_sys.handles_input_target(&ev_state, sel));

    // Add a `TextInput` node alongside `<select>`: TextInputWebSystem activates only for its own node.
    let inp = {
        let mut tx = store.tx();
        let i = tx.create();
        tx.set_children(NodeId::ROOT, &[sel, plain, i]);
        tx.edit::<TextInput>(i).value("hello");
        tx.commit_into(&mut changes);
        i
    };
    web.commit(&store, &changes).unwrap();
    ev_state.sync_with_controls(&store, &changes, control_mask, |_, _, _| {});

    assert_eq!(ev_state.value_control_count, 2);
    assert_eq!(ti_sys.mounted_node_count(), 1);
    assert!(ti_sys.wants_root_listeners(&ev_state));
    assert!(ti_sys.handles_input_target(&ev_state, inp));
    assert!(!ti_sys.handles_input_target(&ev_state, sel));

    // Remove the `TextInput` node while `<select>` stays live: TextInputWebSystem detaches again.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[sel, plain]);
        tx.remove(inp);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    ev_state.sync_with_controls(&store, &changes, control_mask, |_, _, _| {});

    assert_eq!(ev_state.value_control_count, 1);
    assert_eq!(ti_sys.mounted_node_count(), 0);
    assert!(!ti_sys.wants_root_listeners(&ev_state));
    assert!(!ti_sys.handles_input_target(&ev_state, inp));
    assert!(!ti_sys.handles_input_target(&ev_state, sel));
}

#[test]
fn zero_plugin_web_backend_handles_text_input_nodes_without_plugin() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    assert!(web.table_registry().is_empty());
    assert_eq!(web.table_registry().value_control_mask(), 0);

    {
        let mut tx = store.tx();
        let inp = tx.create();
        let lbl = tx.create();
        tx.set_children(NodeId::ROOT, &[inp, lbl]);
        tx.edit::<TextInput>(inp).value("unplugged");
        tx.edit::<TextContent>(lbl).text("Plain text");
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(!ssr.html.contains("<input "), "{}", ssr.html);
    assert!(!ssr.html.contains("<textarea "), "{}", ssr.html);
    assert!(ssr.html.contains("Plain text"), "{}", ssr.html);
}
