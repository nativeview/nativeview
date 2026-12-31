//! Navigation chrome and interactive containers.

mod back;
mod bar;
mod drawer;
mod focus;
mod geometry;
mod motion;
mod pager;
pub(crate) use pager::Pager;
pub use pager::{MaterialTopTabNavigator, TabBarController, TopTabNavigator, try_use_tab_bar};

pub use drawer::{DrawerController, DrawerNavigator, try_use_drawer};
pub use geometry::{DrawerConfig, DrawerEdge, DrawerGeometry, DrawerType};
use motion::Motion;

pub(crate) use back::{BackLayers, ModalBack};
pub(crate) use focus::{FocusOrigin, focus_container};
use focus::{focus_when, request_focus};

use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::tables::Scroll;
use nativeview_view::{Modifier, MountCx};

/// Mounts a screen and lets the tab bar follow what scrolls in it. Scroll notifications reach only the node itself, and
/// a screen can come long after the shell around it.
pub(crate) fn observe_screen(cx: &mut MountCx<'_>, mount: impl FnOnce(&mut MountCx<'_>)) {
    let Some(bar) = crate::try_use_tab_bar().filter(|bar| bar.bottom) else {
        return mount(cx);
    };
    fn owners(store: &NodeStore) -> &[NodeId] {
        store.table_storage(Scroll::slot()).map_or(&[], |s| s.owners)
    }
    let start = owners(cx.store()).len();
    mount(cx);
    for i in start..owners(cx.store()).len() {
        let node = owners(cx.store())[i];
        if cx.store().try_row::<Scroll>(node).is_some_and(|s| s.axes().allow().1) {
            bar.scroll_source().apply(cx, node);
        }
    }
}

/// Event delivery can race scope disposal. A late layout must never reset a new gesture.
fn measure<T: PartialEq + 'static>(signal: nativeview_reactive::LocalSignal<T>, value: T) -> bool {
    signal
        .try_with_untracked(|old| *old != value)
        .unwrap_or(false)
        && signal.try_set(value).is_ok()
}
