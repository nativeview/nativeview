//! Generic IME event forwarding (`winit::event::Ime` -> [`nativeview_backend_skia::EditImeEvent`]) for
//! [`DesktopSession`].

use nativeview_abi::{EventBatchBuf, TimestampUs};
use nativeview_backend_skia::{EditImeEvent, RetainedEditHost};
use winit::event::Ime;

use crate::session::{now_us, DesktopSession};
use crate::{DesktopApp, DesktopHostError};

impl<A: DesktopApp> DesktopSession<A> {
    pub(crate) fn dispatch_and_redraw(
        &mut self,
        events: &EventBatchBuf,
    ) -> Result<(), DesktopHostError> {
        if self.dispatch_app_events(events.as_validated()) {
            self.render_and_rasterize()?;
        } else {
            self.rasterize_current();
        }
        Ok(())
    }

    /// Routes `winit::event::Ime` (`Enabled` / `Preedit` / `Commit` / `Disabled`) to the focused
    /// editable control's registered [`nativeview_backend_skia::EditHandler`].
    pub fn handle_ime(&mut self, ime: &Ime) -> Result<bool, DesktopHostError> {
        self.reset_multi_click();
        let Some(focused_id) = self.replica.backend().focused_node() else {
            return Ok(false);
        };
        let event = match ime {
            Ime::Enabled => EditImeEvent::Enabled,
            Ime::Preedit(text, cursor) => EditImeEvent::Preedit {
                text: text.as_str(),
                cursor: *cursor,
            },
            Ime::Commit(committed) => EditImeEvent::Commit(committed.as_str()),
            Ime::Disabled => EditImeEvent::Disabled,
        };
        let ts = TimestampUs(now_us());
        let surface_id = self.surface_id;
        let mut events = EventBatchBuf::with_capacity(2, 64);
        let outcome = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.handle_focused_ime(store, surface_id, ts, event, &mut events)
        };
        if !outcome.handled {
            return Ok(false);
        }
        if outcome.visual_changed {
            self.mark_a11y_dirty(focused_id);
        }
        {
            let store = self.replica.store();
            let backend = self.replica.backend();
            let _ = backend.sync_edit_geometry_events(store, surface_id, ts, &mut events);
        }
        if !events.is_empty() {
            self.dispatch_and_redraw(&events)?;
        } else if outcome.visual_changed {
            self.rasterize_current();
        }
        Ok(true)
    }
}
