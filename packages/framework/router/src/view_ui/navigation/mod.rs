//! Navigation chrome and interactive containers.

mod bar;
mod drawer;
mod geometry;
mod motion;
mod pager;
pub(crate) use pager::Pager;
pub use pager::{MaterialTopTabNavigator, TabBarController, TopTabNavigator, try_use_tab_bar};

pub use drawer::{DrawerController, DrawerNavigator, try_use_drawer};
pub use geometry::{DrawerConfig, DrawerEdge, DrawerGeometry, DrawerType};
use motion::Motion;

use nativeview_tables::tables::{FocusRequestToken, Interaction};
use nativeview_view::{Modifier, table_effect};

fn focus_when(active: impl Fn() -> bool + 'static) -> impl Modifier {
    table_effect(active, |tx, node, &requested| {
        if requested {
            let previous = tx
                .store()
                .try_row::<Interaction>(node)
                .map_or(FocusRequestToken::None, |i| i.focus_request());
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(-1))
                .focus_request(previous.next());
        }
    })
}
