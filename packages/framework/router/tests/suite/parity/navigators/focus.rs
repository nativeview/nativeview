use super::*;
use nativeview_reactive::Signal;
use nativeview_tables::tables::{FocusRequestToken, Interaction};
use nativeview_view::{table_effect, table_fn};

fn focusable() -> Node {
    Node::new().test_id("opener").with(table_fn(|tx, id| {
        tx.edit::<Interaction>(id)
            .focusable(true)
            .tab_index(Some(0));
    }))
}

fn request(s: &ReactiveSurface, name: &str) -> FocusRequestToken {
    s.store()
        .try_row::<Interaction>(mounted_node(s, name))
        .expect("interaction row")
        .focus_request()
}

#[test]
fn focus_restoration_skips_disabled_and_inert_ancestors() {
    for inert in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let blocked = Signal::new(false);
            DrawerNavigator::new(
                Text("Menu"),
                LazyChildren::new(move || {
                    out.set(Some((try_use_drawer().expect("drawer"), blocked)));
                    Node::new()
                        .with(table_effect(blocked, move |tx, node, &value| {
                            tx.edit::<Interaction>(node)
                                .inert(inert && value)
                                .disabled(!inert && value);
                        }))
                        .child(Node::new().child(focusable()))
                }),
            )
            .reduced_motion(true)
        });
        s.reconcile(FrameId(1));
        let (drawer, blocked) = handle.get().unwrap();
        let mut events = EventBatchBuf::new();
        events.push_focus(SID, mounted_node(&s, "opener"), TimestampUs(1));
        s.dispatch_events(events.as_validated());
        s.run_in_runtime(|| drawer.open());
        s.reconcile(FrameId(2));
        s.run_in_runtime(|| blocked.set(true));
        s.reconcile(FrameId(3));
        s.run_in_runtime(|| drawer.close());
        s.reconcile(FrameId(4));
        assert_eq!(request(&s, "opener"), FocusRequestToken::None);
        assert_ne!(request(&s, "nv-drawer-content"), FocusRequestToken::None);
    }
}

#[test]
fn show_opener_restores_focus_only_while_still_mounted() {
    use nativeview_view::Show;
    for remove in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let shown = Signal::new(false);
            DrawerNavigator::new(
                Text("Panel"),
                LazyChildren::new(move || {
                    let drawer = try_use_drawer().expect("drawer");
                    out.set(Some((drawer, shown)));
                    Show::new(shown, move || focusable().with(drawer.focus_source()))
                }),
            )
            .reduced_motion(true)
        });
        s.reconcile(FrameId(1));
        let (drawer, shown) = handle.get().unwrap();
        s.run_in_runtime(|| shown.set(true));
        s.reconcile(FrameId(2));
        let mut events = EventBatchBuf::new();
        events.push_focus(SID, mounted_node(&s, "opener"), TimestampUs(10));
        s.dispatch_events(events.as_validated());
        s.run_in_runtime(|| drawer.open());
        s.reconcile(FrameId(3));
        if remove {
            s.run_in_runtime(|| shown.set(false));
            s.reconcile(FrameId(4));
        }
        s.run_in_runtime(|| drawer.close());
        s.reconcile(FrameId(5));
        assert_ne!(
            request(
                &s,
                if remove {
                    "nv-drawer-content"
                } else {
                    "opener"
                }
            ),
            FocusRequestToken::None
        );
    }
}
