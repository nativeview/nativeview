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
pub(crate) use focus::observe_screen;
use focus::{DrawerContent, FocusOrigin, focus_when, request_focus};

use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_view::MountCx;

/// Focus and scroll notifications are target-only. Bind each source in its own
/// mount scope, including routes created long after the surrounding shell.
fn observe_mount<T: NvTable>(
    cx: &mut MountCx<'_>,
    mount: impl FnOnce(&mut MountCx<'_>),
    mut bind: impl FnMut(&mut MountCx<'_>, NodeId),
) {
    fn owners<T: NvTable>(store: &NodeStore) -> &[NodeId] {
        store.table_storage(T::slot()).map_or(&[], |s| s.owners)
    }
    let start = owners::<T>(cx.store()).len();
    mount(cx);
    for i in start..owners::<T>(cx.store()).len() {
        let node = owners::<T>(cx.store())[i];
        bind(cx, node);
    }
}

/// Event delivery can race scope disposal. A late layout must never reset a new gesture.
fn measure<T: PartialEq + 'static>(signal: nativeview_reactive::LocalSignal<T>, value: T) -> bool {
    signal
        .try_with_untracked(|old| *old != value)
        .unwrap_or(false)
        && signal.try_set(value).is_ok()
}
