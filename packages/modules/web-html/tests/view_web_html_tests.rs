//! Integration tests for `nativeview-web-html` `view` feature (`RawHtml`, `StreamSlot`,
//! `StreamBoundaryView`, and direct `&mut Transaction` modifiers).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface, Show, Text};
use nativeview_web_html::view::{
    stream_slot_modifier, suspense_boundary_modifier, web_html_modifier, NvStreamSlot, RawHtml,
    StreamBoundary as StreamBoundaryBuilder, StreamSlot,
};
use nativeview_web_html::{StreamBoundary, StreamSlotRole, WebHtml};

#[test]
fn raw_html_writes_tag_and_html_and_updates_reactively() {
    let html_slot = Rc::new(RefCell::new(None::<LocalSignal<String>>));
    let tag_slot = Rc::new(RefCell::new(None::<LocalSignal<Option<String>>>));
    let h_cap = Rc::clone(&html_slot);
    let t_cap = Rc::clone(&tag_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let html = LocalSignal::new("<h1>Hello</h1>".to_owned());
        let tag = LocalSignal::new(Some("article".to_owned()));
        *h_cap.borrow_mut() = Some(html);
        *t_cap.borrow_mut() = Some(tag);
        Node::new()
            .child(RawHtml::new(html).tag(tag).test_id("raw"))
            .child(
                nativeview_view::LeafNode::new()
                    .test_id("mod-raw")
                    .with(web_html_modifier("section", "<p>mod</p>")),
            )
    });

    surface.reconcile(FrameId(1));
    let raw = surface.store().get_by_test_id("raw").unwrap();
    let row = surface.store().try_row::<WebHtml>(raw).expect("WebHtml row");
    assert_eq!(row.tag(), "article");
    assert_eq!(row.html(), "<h1>Hello</h1>");
    assert!(surface.store().children(raw).is_empty(), "RawHtml must be a leaf");

    let mod_raw = surface.store().get_by_test_id("mod-raw").unwrap();
    let mod_row = surface.store().try_row::<WebHtml>(mod_raw).expect("modifier WebHtml row");
    assert_eq!(mod_row.tag(), "section");
    assert_eq!(mod_row.html(), "<p>mod</p>");

    // Reactive updates mutate `WebHtml` in-place without replacing the node.
    let html = html_slot.borrow().expect("html signal");
    let tag = tag_slot.borrow().expect("tag signal");
    surface.run_in_runtime(|| {
        html.set("<p>Updated</p>".to_owned());
        tag.set(None);
    });
    surface.reconcile(FrameId(2));

    let raw_after = surface.store().get_by_test_id("raw").unwrap();
    assert_eq!(raw_after, raw);
    let row = surface.store().try_row::<WebHtml>(raw).unwrap();
    assert_eq!(row.tag(), "");
    assert_eq!(row.html(), "<p>Updated</p>");
}

#[test]
fn stream_slot_and_stream_boundary_match_dioxus_table_contracts_and_cleanup() {
    let role_slot = Rc::new(RefCell::new(None::<LocalSignal<StreamSlotRole>>));
    let show_slot = Rc::new(RefCell::new(None::<LocalSignal<bool>>));
    let r_cap = Rc::clone(&role_slot);
    let s_cap = Rc::clone(&show_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let role = LocalSignal::new(StreamSlotRole::Input);
        let visible = LocalSignal::new(true);
        *r_cap.borrow_mut() = Some(role);
        *s_cap.borrow_mut() = Some(visible);

        Node::new().child(Show::new(visible, move || {
            StreamBoundaryBuilder::new("susp-feed")
                .test_id("boundary")
                .child(
                    NvStreamSlot::new("draft")
                        .role(role)
                        .test_id("slot-leaf"),
                )
                .child(
                    StreamSlot::new("feed")
                        .test_id("slot-default"),
                )
                .child(
                    Node::new()
                        .test_id("manual")
                        .with(suspense_boundary_modifier("manual-susp"))
                        .with(stream_slot_modifier("manual-slot", StreamSlotRole::Input))
                        .child(Text("inner")),
                )
        }))
    });

    surface.reconcile(FrameId(1));

    let boundary = surface.store().get_by_test_id("boundary").unwrap();
    let b_row = surface
        .store()
        .try_row::<StreamBoundary>(boundary)
        .expect("StreamBoundary row on wrapper");
    assert_eq!(b_row.suspense(), "susp-feed");
    assert_eq!(b_row.stream_slot(), "");
    assert_eq!(b_row.slot_role(), None);
    assert_eq!(surface.store().children(boundary).len(), 3);

    let slot_leaf = surface.store().get_by_test_id("slot-leaf").unwrap();
    let sl_row = surface.store().try_row::<StreamBoundary>(slot_leaf).unwrap();
    assert_eq!(sl_row.stream_slot(), "draft");
    assert_eq!(sl_row.slot_role(), Some(StreamSlotRole::Input));
    assert_eq!(sl_row.suspense(), "");
    assert!(surface.store().children(slot_leaf).is_empty());

    let slot_default = surface.store().get_by_test_id("slot-default").unwrap();
    let sd_row = surface.store().try_row::<StreamBoundary>(slot_default).unwrap();
    assert_eq!(sd_row.stream_slot(), "feed");
    assert_eq!(sd_row.slot_role(), Some(StreamSlotRole::Output));

    let manual = surface.store().get_by_test_id("manual").unwrap();
    let m_row = surface.store().try_row::<StreamBoundary>(manual).unwrap();
    assert_eq!(m_row.suspense(), "manual-susp");
    assert_eq!(m_row.stream_slot(), "manual-slot");
    assert_eq!(m_row.slot_role(), Some(StreamSlotRole::Input));

    // Reactive role update `Input -> Output`.
    let role = role_slot.borrow().expect("role signal");
    surface.run_in_runtime(|| role.set(StreamSlotRole::Output));
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface
            .store()
            .try_row::<StreamBoundary>(slot_leaf)
            .unwrap()
            .slot_role(),
        Some(StreamSlotRole::Output)
    );

    // Hiding the Show branch tears down all boundary nodes cleanly with zero leaked rows.
    let visible = show_slot.borrow().expect("visible signal");
    surface.run_in_runtime(|| visible.set(false));
    surface.reconcile(FrameId(3));
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        assert!(
            !surface.store().has::<StreamBoundary>(id),
            "unmounted stream boundary must leave no StreamBoundary rows"
        );
        stack.extend_from_slice(surface.store().children(id));
    }
}

#[test]
fn stream_slot_container_fallback_children_input_role_and_for_slot() {
    use nativeview_tables::tables::TextContent;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .child(
                NvStreamSlot::new("composer")
                    .role(StreamSlotRole::Input)
                    .test_id("input-slot")
                    .child(Text("Draft form").test_id("draft-txt")),
            )
            .child(
                StreamSlot::new("feed-fallback")
                    .test_id("output-slot")
                    .children((
                        Text("Skeleton A").test_id("skel-a"),
                        Text("Skeleton B").test_id("skel-b"),
                    )),
            )
            .child(
                StreamBoundaryBuilder::for_slot("for-slot-id", StreamSlotRole::Input)
                    .test_id("boundary-for-slot")
                    .child(Text("Inline control").test_id("inline-ctrl")),
            )
    });

    surface.reconcile(FrameId(1));

    let input_slot = surface.store().get_by_test_id("input-slot").unwrap();
    let in_row = surface.store().try_row::<StreamBoundary>(input_slot).unwrap();
    assert_eq!(in_row.stream_slot(), "composer");
    assert_eq!(in_row.slot_role(), Some(StreamSlotRole::Input));
    assert_eq!(surface.store().children(input_slot).len(), 1);
    let draft = surface.store().get_by_test_id("draft-txt").unwrap();
    assert_eq!(surface.store().parent(draft), Some(input_slot));
    assert_eq!(
        surface.store().try_row::<TextContent>(draft).unwrap().text(),
        "Draft form"
    );

    let output_slot = surface.store().get_by_test_id("output-slot").unwrap();
    let out_row = surface.store().try_row::<StreamBoundary>(output_slot).unwrap();
    assert_eq!(out_row.stream_slot(), "feed-fallback");
    assert_eq!(out_row.slot_role(), Some(StreamSlotRole::Output));
    assert_eq!(surface.store().children(output_slot).len(), 2);

    let for_slot = surface.store().get_by_test_id("boundary-for-slot").unwrap();
    let fs_row = surface.store().try_row::<StreamBoundary>(for_slot).unwrap();
    assert_eq!(fs_row.suspense(), "");
    assert_eq!(fs_row.stream_slot(), "for-slot-id");
    assert_eq!(fs_row.slot_role(), Some(StreamSlotRole::Input));
    assert_eq!(surface.store().children(for_slot).len(), 1);
}

#[test]
fn stream_slot_modifier_empty_slot_id_clears_slot_role_none() {
    let id_slot = Rc::new(RefCell::new(None::<LocalSignal<String>>));
    let role_slot = Rc::new(RefCell::new(None::<LocalSignal<StreamSlotRole>>));
    let id_cap = Rc::clone(&id_slot);
    let role_cap = Rc::clone(&role_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let slot_id = LocalSignal::new("live-slot".to_owned());
        let role = LocalSignal::new(StreamSlotRole::Input);
        *id_cap.borrow_mut() = Some(slot_id);
        *role_cap.borrow_mut() = Some(role);
        Node::new()
            .child(
                StreamSlot::new(slot_id)
                    .role(role)
                    .test_id("dyn-slot"),
            )
            .child(StreamSlot::new("").role(StreamSlotRole::Input).test_id("static-empty"))
    });

    surface.reconcile(FrameId(1));

    let static_empty = surface.store().get_by_test_id("static-empty").unwrap();
    let se_row = surface.store().try_row::<StreamBoundary>(static_empty).unwrap();
    assert_eq!(se_row.stream_slot(), "");
    assert_eq!(se_row.slot_role(), None);

    let dyn_slot = surface.store().get_by_test_id("dyn-slot").unwrap();
    let row = surface.store().try_row::<StreamBoundary>(dyn_slot).unwrap();
    assert_eq!(row.stream_slot(), "live-slot");
    assert_eq!(row.slot_role(), Some(StreamSlotRole::Input));

    // Clearing reactive `slot_id` to "" must also clear `slot_role` to `None`.
    let slot_id = id_slot.borrow().expect("slot_id");
    let role = role_slot.borrow().expect("role");
    surface.run_in_runtime(|| slot_id.set(String::new()));
    surface.reconcile(FrameId(2));
    let row = surface.store().try_row::<StreamBoundary>(dyn_slot).unwrap();
    assert_eq!(row.stream_slot(), "");
    assert_eq!(row.slot_role(), None);

    // Changing role while `slot_id` is empty must keep `slot_role == None`.
    surface.run_in_runtime(|| role.set(StreamSlotRole::Output));
    surface.reconcile(FrameId(3));
    let row = surface.store().try_row::<StreamBoundary>(dyn_slot).unwrap();
    assert_eq!(row.stream_slot(), "");
    assert_eq!(row.slot_role(), None);

    // Restoring a non-empty `slot_id` restores the latest reactive role.
    surface.run_in_runtime(|| slot_id.set("restored-slot".to_owned()));
    surface.reconcile(FrameId(4));
    let row = surface.store().try_row::<StreamBoundary>(dyn_slot).unwrap();
    assert_eq!(row.stream_slot(), "restored-slot");
    assert_eq!(row.slot_role(), Some(StreamSlotRole::Output));
}
