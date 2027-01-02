//! A paragraph lays its boxes out in lines, whatever its `display` says: they are no flex items, so `z-index` needs a
//! `position`, as in a browser.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, SceneStackingStyleSource, TaffyStoreLayout, resolve_node_sc_state};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Display, Layout, Position, TextContent, Visual};

fn badge(tx: &mut Transaction<'_>, position: Position) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .display(Display::InlineBlock)
        .position(position)
        .width(Length::points(20.0))
        .height(Length::points(20.0));
    tx.edit::<Visual>(id).z_index(Some(5));
    id
}

#[test]
fn z_index_needs_a_position_in_a_paragraph() {
    for display in [None, Some(Display::Block), Some(Display::Flex)] {
        for in_span in [false, true] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let (plain, relative) = {
                let mut tx = store.tx();
                let paragraph = tx.create();
                tx.edit::<TextContent>(paragraph).text("Words ");
                if let Some(display) = display {
                    tx.edit::<Layout>(paragraph).display(display);
                }
                let (plain, relative) = (badge(&mut tx, Position::Static), badge(&mut tx, Position::Relative));
                if in_span {
                    let span = tx.create();
                    tx.edit::<TextContent>(span).text("more ");
                    tx.set_children(span, &[plain, relative]);
                    tx.set_children(paragraph, &[span]);
                } else {
                    tx.set_children(paragraph, &[plain, relative]);
                }
                tx.set_children(NodeId::ROOT, &[paragraph]);
                tx.commit_into(&mut changes);
                (plain, relative)
            };
            let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
            scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
            scene.commit_frame(&store, &changes);
            let style = SceneStackingStyleSource::new(scene.style_cascade(), |_: NodeId, base| base);
            let z = |id| resolve_node_sc_state(&store, &style, id, false).1;
            assert_eq!(z(plain), 0, "{display:?}, in a span: {in_span}");
            assert_eq!(z(relative), 5, "{display:?}, in a span: {in_span}");
        }
    }
}
