//! Browser Visual Layout Inspector (`nativeview-inspector-web`) for the docs app. The workbench's
//! **Layout inspector** switch, `F12` / `Cmd|Ctrl+Shift+I`, and the overlay's close button all
//! drive the one `inspector_open` docs state; [`request`] (the registered `LayoutInspectorHook`)
//! applies it to the backend.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_inspector_web::{
    InspectorFlags, InspectorShortcutGuard, WebBackendInspectorExt, install_inspector_shortcut,
};

use super::{DocsWebSession, REPAINT_SESSION, schedule_session_repaint, schedule_session_retry};
use crate::host::{DocsHost, LAYOUT_INSPECTOR_FLAGS};

thread_local! {
    static REQUESTED: Cell<Option<bool>> = const { Cell::new(None) };
    static SHORTCUT: RefCell<Option<InspectorShortcutGuard>> = const { RefCell::new(None) };
}

/// Shows or hides the overlay on the next tick: the hook runs inside a reactive update, while the
/// session (and its backend) is borrowed.
pub(crate) fn request(open: bool) {
    REQUESTED.with(|r| r.set(Some(open)));
    REPAINT_SESSION.with(|slot| schedule_session_retry(slot.borrow().clone(), apply));
}

fn apply(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    let Ok(mut guard) = strong.try_borrow_mut() else {
        schedule_session_retry(session, apply);
        return;
    };
    let Some(open) = REQUESTED.with(Cell::take) else { return };
    let flags = if open { LAYOUT_INSPECTOR_FLAGS } else { InspectorFlags::NONE };
    let DocsWebSession { app, backend, .. } = &mut *guard;
    backend.set_inspector_flags_with_store(app.surface().store(), flags);
}

/// Writes `open` into the docs state and repaints, which runs the hook.
fn set_open(host: &DocsHost, session: &Weak<RefCell<DocsWebSession>>, open: bool) {
    let _ = host.state_handle().write_with(|s| s.set_inspector_open(open));
    schedule_session_repaint(session.clone());
}

/// Routes the overlay's close button and the devtools shortcut on `mount_root` into the docs state.
pub(super) fn install(session: &Rc<RefCell<DocsWebSession>>, window: &web_sys::Window, mount_root: &web_sys::Element) {
    let host = Rc::clone(&session.borrow().host);
    let weak = Rc::downgrade(session);
    let (close_host, close_weak) = (Rc::clone(&host), weak.clone());
    session
        .borrow_mut()
        .backend
        .set_inspector_on_close(Some(Rc::new(move || set_open(&close_host, &close_weak, false))));
    let guard = install_inspector_shortcut(window, mount_root, Rc::new(Cell::new(false)), move || {
        let open = !host.state_handle().read_with(|s| s.inspector_open).unwrap_or(false);
        set_open(&host, &weak, open);
        true
    });
    SHORTCUT.with(|slot| *slot.borrow_mut() = guard);
}
