//! The walk for what a column inherits lists exactly its leaves and allocates nothing once warm.

use nativeview_store::Rgba;
use nativeview_tables::tables::{PointerEvents, Visibility, Visual};

use super::*;

#[test]
fn a_flip_on_a_column_lists_its_leaves_without_allocating() {
    let mut f = Fixture::new(Gate::None);
    let column = f.store.parent(f.leaf).expect("column");
    let mut allocs = 0;
    for round in 0..8 {
        let flips = [
            f.commit_allocs(|tx| { tx.edit::<Interaction>(column).pointer_events(Some(PointerEvents::None)); }),
            f.commit_allocs(|tx| { tx.edit::<Visual>(column).visibility(Visibility::Hidden); }),
            f.commit_allocs(|tx| { tx.edit::<Interaction>(column).pointer_events(None); }),
            f.commit_allocs(|tx| { tx.edit::<Visual>(column).visibility(Visibility::Inherit); }),
        ];
        assert_eq!(f.delta.dirty.len(), 51, "the column and its 50 leaves");
        let paint = f.commit_allocs(|tx| { tx.edit::<Visual>(column).background(Rgba::rgb(round, 0, 0)); });
        assert_eq!(f.delta.dirty.len(), 1, "a new background is the column's own business");
        if round >= 4 {
            allocs += flips.iter().sum::<usize>() + paint;
        }
    }
    assert_eq!(allocs, 0);
}
