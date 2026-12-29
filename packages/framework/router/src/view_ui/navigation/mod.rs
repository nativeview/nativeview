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

pub(crate) use back::DrawerBack;
use focus::{DrawerContent, focus_when, request_focus};

/// Event delivery can race scope disposal. A late layout must never reset a new gesture.
fn measure<T: PartialEq + 'static>(signal: nativeview_reactive::LocalSignal<T>, value: T) -> bool {
    signal
        .try_with_untracked(|old| *old != value)
        .unwrap_or(false)
        && signal.try_set(value).is_ok()
}
