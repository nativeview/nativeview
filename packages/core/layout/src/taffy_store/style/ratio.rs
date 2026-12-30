//! Limits of a box with an aspect ratio.

use taffy::geometry::Size;
use taffy::style::{Dimension, LengthPercentageAuto};

/// The largest size of a box with an aspect ratio, as Taffy needs it.
///
/// A limit of one axis holds for the other one as well if that one has no size of its own (CSS Sizing 4, "automatic sizes").
/// Taffy also applies it where a size is set (DioxusLabs/taffy#1418): a box with `width: 100%` gets narrower as soon as its
/// `max-height` is reached. It leaves an axis alone that has a limit already, so this gives it one that no box reaches.
pub(super) fn max_size(
    size: Size<Dimension>,
    max: Size<LengthPercentageAuto>,
) -> Size<LengthPercentageAuto> {
    match (max.width.is_auto(), max.height.is_auto()) {
        (true, false) => Size { width: far_from(size.width), ..max },
        (false, true) => Size { height: far_from(size.height), ..max },
        _ => max,
    }
}

/// A limit that no box of this size reaches, or none for a size that follows from the other axis.
fn far_from(size: Dimension) -> LengthPercentageAuto {
    if size.is_auto() || size.is_sizing_keyword() {
        LengthPercentageAuto::auto()
    } else if size.into_option().is_some() {
        LengthPercentageAuto::length(f32::MAX)
    } else {
        // A share of something that has no size yet is no size either. Then this is no limit, and the other one holds.
        LengthPercentageAuto::percent(1.0e6)
    }
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
    use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack};
    use nativeview_tables::tables::{
        AlignItems, Display, FlexDirection, GridLayout, GridTracks, Layout, TextContent,
    };

    use crate::TaffyStoreLayout;

    type Edit = fn(&mut Transaction<'_>, NodeId);

    /// How large a box of the ratio 2 is in one of 400 × 300.
    fn size(parent: Edit, child: Edit, text: &str) -> (f32, f32) {
        let (mut store, mut layout) = (NodeStore::new(), TaffyStoreLayout::new());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (around, node) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[around]);
        tx.set_children(around, &[node]);
        tx.edit::<Layout>(around).width(px(400.0)).height(px(300.0));
        tx.edit::<Layout>(node).aspect_ratio(Some(2.0));
        parent(&mut tx, around);
        child(&mut tx, node);
        if !text.is_empty() {
            tx.edit::<TextContent>(node).text(text);
        }
        tx.commit_into(&mut changes);
        layout.sync_changes(&store, &changes);
        let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
        assert!(layout.compute_layout(&store, NodeId::ROOT, viewport));
        let rect = layout.layout_of(node).expect("a place");
        (rect.width, rect.height)
    }

    fn px(length: f32) -> Length {
        Length::points(length)
    }

    #[test]
    fn a_limit_leaves_a_size_of_the_other_axis_alone() {
        let parents: [(&str, Edit); 4] = [
            ("column", |tx, id| { tx.edit::<Layout>(id).flex_direction(FlexDirection::Column); }),
            ("row", |tx, id| { tx.edit::<Layout>(id).align_items(AlignItems::FlexStart); }),
            ("grid", |tx, id| {
                tx.edit::<Layout>(id).display(Display::Grid);
                let column = GridTracks::new(vec![GridTrack::Fr(1.0)]);
                tx.edit::<GridLayout>(id).template_columns(Some(&column));
            }),
            ("block", |tx, id| { tx.edit::<Layout>(id).display(Display::Block); }),
        ];
        let boxes: [(Edit, (f32, f32)); 5] = [
            // The width is set, and the height ends at its limit.
            (|tx, id| { tx.edit::<Layout>(id).width(Length::percent(100.0)).max_height(px(120.0)); }, (400.0, 120.0)),
            (|tx, id| { tx.edit::<Layout>(id).width(px(320.0)).max_height(px(120.0)); }, (320.0, 120.0)),
            // The other way round.
            (|tx, id| { tx.edit::<Layout>(id).height(px(100.0)).max_width(px(150.0)); }, (150.0, 100.0)),
            // A limit that is not reached changes nothing.
            (|tx, id| { tx.edit::<Layout>(id).width(px(200.0)).max_height(px(120.0)); }, (200.0, 100.0)),
            // Limits of both axes hold.
            (
                |tx, id| { tx.edit::<Layout>(id).width(px(380.0)).max_width(px(300.0)).max_height(px(120.0)); },
                (300.0, 120.0),
            ),
        ];
        for (parent, edit) in parents {
            for (at, (child, expected)) in boxes.into_iter().enumerate() {
                for text in ["", "A few words"] {
                    assert_eq!(size(edit, child, text), expected, "box {at} in a {parent}, {text:?}");
                }
            }
        }
    }

    /// Without a width of its own, a box keeps its ratio.
    #[test]
    fn a_limit_holds_for_an_axis_without_a_size() {
        let row: Edit = |tx, id| { tx.edit::<Layout>(id).align_items(AlignItems::FlexStart); };
        let limited: Edit = |tx, id| { tx.edit::<Layout>(id).flex_basis(px(300.0)).max_height(px(100.0)); };
        assert_eq!(size(row, limited, ""), (200.0, 100.0));
    }

    /// A share of a width that follows from what is in the box is no width yet. The others in there decide on it.
    #[test]
    fn a_limit_leaves_a_share_of_an_open_width_alone() {
        let parent: Edit = |tx, id| {
            tx.edit::<Layout>(id).width(Length::AUTO).height(Length::AUTO).flex_direction(FlexDirection::Column);
            let (row, beside) = (tx.create(), tx.create());
            tx.set_children(NodeId::ROOT, &[row]);
            tx.set_children(row, &[id]);
            tx.edit::<Layout>(row).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(beside).width(px(200.0)).height(px(10.0));
            tx.append_child(id, beside);
        };
        let child: Edit = |tx, id| { tx.edit::<Layout>(id).width(Length::percent(100.0)).max_height(px(60.0)); };
        assert_eq!(size(parent, child, ""), (200.0, 60.0));
    }

    /// The limit that no box reaches does not make room for columns.
    #[test]
    fn a_grid_with_a_ratio_has_as_many_columns_as_fit() {
        let (mut store, mut layout) = (NodeStore::new(), TaffyStoreLayout::new());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (around, grid) = (tx.create(), tx.create());
        let cells: Vec<NodeId> = (0..5).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &[around]);
        tx.set_children(around, &[grid]);
        tx.set_children(grid, &cells);
        tx.edit::<Layout>(around).width(px(400.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(grid).display(Display::Grid).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).max_height(px(120.0));
        let columns = GridTracks::new(vec![GridTrack::repeat_auto_fill([GridSingleTrack::px(100.0)])]);
        tx.edit::<GridLayout>(grid).template_columns(Some(&columns));
        for cell in &cells {
            tx.edit::<Layout>(*cell).height(px(20.0));
        }
        tx.commit_into(&mut changes);
        layout.sync_changes(&store, &changes);
        let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
        assert!(layout.compute_layout(&store, NodeId::ROOT, viewport));
        let place = |node: NodeId| layout.layout_of(node).map(|rect| (rect.x, rect.width)).expect("a place");
        assert_eq!(place(grid).1, 400.0);
        assert_eq!([0, 1, 2, 3, 4].map(|at| place(cells[at])), [0.0, 100.0, 200.0, 300.0, 0.0].map(|x| (x, 100.0)));
    }
}
