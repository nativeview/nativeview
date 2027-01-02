//! The one delayed task a primitive waits for (a hover delay, a leave grace).

use nativeview_reactive::{StoredValue, Task};

/// Cancels the task in `slot` and empties it (nothing happens once the slot is disposed).
pub(crate) fn cancel_task(slot: StoredValue<Option<Task>>) {
    if let Some(task) = slot.try_write(Option::take).ok().flatten() {
        task.cancel();
    }
}
