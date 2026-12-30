//! Host focus requests: one node now, or whichever item of a roving group is active.

use nativeview_reactive::{LocalSignal, StoredValue, create_effect, on_post_mount};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::{FocusRequestToken, Interaction};
use nativeview_view::{Modifier, Prop, table_effect};

/// Asks the host to move focus to `node` by advancing its [`FocusRequestToken`].
pub fn request_host_focus(tx: &mut Transaction<'_>, node: NodeId) {
    let previous = tx
        .store()
        .try_row::<Interaction>(node)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    tx.edit::<Interaction>(node).focus_request(previous.next());
}

/// Moves host focus along with the active item of a roving group (grid cells, stepper steps, radios).
///
/// The group calls [`Self::request`] when the keyboard moved the active item, and every item carries
/// [`Self::follow`]. Each request focuses one item once. When the active item changes for another
/// reason, such as typing in a search field or a press on a button next to the group, or when its
/// node mounts again, focus stays where it is.
#[derive(Clone, Copy)]
pub struct RovingFocusRequest {
    requested: LocalSignal<u32>,
    served: StoredValue<u32>,
}

impl RovingFocusRequest {
    /// Creates a request in the current reactive scope.
    #[must_use]
    pub fn new() -> Self {
        let requested = LocalSignal::new(0u32);
        let served = StoredValue::new(0u32);
        // The group outlives individual cells. Register expiry in its scope, even when
        // the key handler that made the request is about to be unmounted.
        create_effect(move || {
            let generation = requested.get();
            if generation != 0 {
                on_post_mount(move || {
                    if requested.try_with_untracked(|n| *n).ok() == Some(generation) {
                        let _ = served.try_set(generation);
                    }
                });
            }
        });
        Self { requested, served }
    }

    /// Focuses the item that is active after the current update.
    pub fn request(self) {
        let _ = self.requested.try_write(|n| *n = n.wrapping_add(1).max(1));
    }

    /// Lets an item take the focus while `is_active` says it is the active one.
    pub fn follow(self, is_active: impl Fn() -> bool + 'static) -> impl Modifier {
        let target = Prop::Derived(Box::new(move || {
            let requested = self.requested.try_with(|n| *n).unwrap_or(0);
            is_active().then_some(requested)
        }));
        table_effect(target, move |tx, node, requested: &Option<u32>| {
            let served = self.served.try_with(|n| *n).ok();
            if let Some(generation) = *requested
                && Some(generation) != served
            {
                let _ = self.served.try_set(generation);
                request_host_focus(tx, node);
            }
        })
    }
}

impl Default for RovingFocusRequest {
    fn default() -> Self {
        Self::new()
    }
}
