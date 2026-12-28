//! Semantic output is independent of terminal size and cell painting.
use nativeview_abi::NodeId;
use nativeview_backend_tui::{LinearReader, ScreenReaderMode};
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRole, TextContent, register_core_tables,
};

#[test]
fn mode_precedence() {
    use ScreenReaderMode::*;
    for (mode, env, term, expected) in [
        (Auto, None, None, false),
        (Auto, None, Some("dumb"), true),
        (Auto, Some("0"), Some("dumb"), false),
        (Auto, Some("1"), Some("xterm"), true),
        (Linear, Some("0"), None, true),
        (Grid, Some("1"), Some("dumb"), false),
    ] {
        assert_eq!(mode.resolve(env, term), expected);
    }
}

#[test]
fn document_order_without_echoes_and_focus_and_live_deltas() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let heading = tx.create();
    tx.edit::<Accessibility>(heading)
        .role(Some(AriaRole::Heading))
        .level(Some(2));
    let label = tx.create();
    tx.edit::<TextContent>(label).text("  Mail\nInbox  ");
    tx.set_children(heading, &[label]);
    let hidden = tx.create();
    tx.edit::<Accessibility>(hidden)
        .hidden(true)
        .label("not spoken");
    let button = tx.create();
    tx.edit::<Accessibility>(button)
        .role(Some(AriaRole::Button))
        .label("حفظ");
    let status = tx.create();
    tx.edit::<Accessibility>(status)
        .live(Some(AriaLive::Polite));
    let text = tx.create();
    tx.edit::<TextContent>(text).text("ready");
    tx.set_children(status, &[text]);
    tx.set_children(NodeId::ROOT, &[heading, hidden, button, status]);
    tx.commit_into(&mut changes);
    let mut reader = LinearReader::default();
    let mut frame = |store: &NodeStore, focus| {
        let mut buf = Vec::new();
        reader.render(store, StaticSemanticOracle, focus, &mut buf);
        String::from_utf8(buf).unwrap()
    };
    assert_eq!(
        frame(&store, None),
        "heading 2 Mail Inbox\r\nbutton حفظ\r\nlive ready\r\n"
    );
    assert_eq!(frame(&store, None), "");
    assert_eq!(frame(&store, Some(button)), "focus button حفظ\r\n");
    assert_eq!(frame(&store, Some(button)), "");
    let mut tx = store.tx();
    tx.edit::<TextContent>(text).text("sent\x1b]0;bad\x07\n✓");
    tx.commit_into(&mut changes);
    assert_eq!(frame(&store, Some(button)), "live sent]0;bad ✓\r\n");
    assert_eq!(frame(&store, Some(hidden)), "");
    assert_eq!(frame(&store, Some(button)), "focus button حفظ\r\n");
    let mut tx = store.tx();
    tx.edit::<Accessibility>(status).hidden(true);
    tx.commit_into(&mut changes);
    assert_eq!(frame(&store, None), "");
    let mut tx = store.tx();
    tx.edit::<Accessibility>(status).hidden(false);
    tx.commit_into(&mut changes);
    assert_eq!(frame(&store, None), "live sent]0;bad ✓\r\n");
}

nativeview_test_support::install_counting_allocator!();

#[test]
fn unchanged_transcript_and_refocusing_do_not_allocate_after_warmup() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let id = tx.create();
    tx.edit::<Accessibility>(id)
        .role(Some(AriaRole::Button))
        .label("Save");
    tx.set_children(NodeId::ROOT, &[id]);
    tx.commit_into(&mut ChangeSet::default());
    let mut reader = LinearReader::default();
    let mut out = Vec::with_capacity(128);
    let mut cycle = || {
        out.clear();
        reader.render(&store, StaticSemanticOracle, None, &mut out);
        reader.render(&store, StaticSemanticOracle, Some(id), &mut out);
        reader.render(&store, StaticSemanticOracle, Some(id), &mut out);
    };
    cycle();
    cycle();
    let (_, allocation) = nativeview_test_support::measure_allocs(cycle);
    assert_eq!(allocation.allocs, 0);
    assert_eq!(out, b"focus button Save\r\n");
}

#[test]
fn three_state_changes_are_announced_without_repeating_the_whole_tree() {
    use nativeview_tables::tables::AriaTriState::{False, Mixed, True};
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let item = tx.create();
    tx.edit::<Accessibility>(item)
        .role(Some(AriaRole::TreeItem))
        .label("Archive");
    tx.set_children(NodeId::ROOT, &[item]);
    tx.commit_into(&mut ChangeSet::default());
    let mut reader = LinearReader::default();
    let mut out = Vec::new();
    for (state, expected) in [
        (
            True,
            "treeitem Archive checked selected expanded pressed\r\n",
        ),
        (
            Mixed,
            "treeitem Archive mixed partially selected partially expanded partially pressed\r\n",
        ),
        (
            False,
            "treeitem Archive unchecked collapsed not pressed\r\n",
        ),
        (False, ""),
    ] {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(item)
            .checked(Some(state))
            .selected(Some(state))
            .expanded(Some(state))
            .pressed(Some(state));
        tx.commit_into(&mut ChangeSet::default());
        out.clear();
        reader.render(&store, StaticSemanticOracle, None, &mut out);
        assert_eq!(out, expected.as_bytes());
    }
}

#[test]
fn live_region_value_without_label_announces_only_changes() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let region = tx.create();
    tx.set_children(NodeId::ROOT, &[region]);
    tx.commit_into(&mut ChangeSet::default());
    let mut reader = LinearReader::default();
    let mut out = Vec::new();
    for (status, expected) in [
        ("", ""),
        ("1 of 3 matches", "live 1 of 3 matches\r\n"),
        ("1 of 3 matches", ""),
        ("2 of 3 matches", "live 2 of 3 matches\r\n"),
        ("", ""),
        ("2 of 3 matches", "live 2 of 3 matches\r\n"),
    ] {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(region)
            .live(Some(AriaLive::Polite))
            .value_text(status);
        tx.commit_into(&mut ChangeSet::default());
        out.clear();
        reader.render(&store, StaticSemanticOracle, None, &mut out);
        assert_eq!(out, expected.as_bytes());
    }
}
