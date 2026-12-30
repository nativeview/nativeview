use core::cell::{Cell, RefCell};
use core::fmt;
use core::panic::Location;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{CapturedError, FlushResult};

/// Where something was made.
type Place = &'static Location<'static>;

thread_local! {
    static WARNING_SINK: Cell<Option<fn(fmt::Arguments<'_>)>> = const { Cell::new(None) };
    /// The loops that were reported already. In a build without places, they all count as one.
    static KNOWN_LOOPS: RefCell<Vec<Option<Place>>> = const { RefCell::new(Vec::new()) };
}

/// Routes surface diagnostics to the current thread's host. Diagnostics default to stderr.
pub fn set_surface_warning_sink(sink: fn(fmt::Arguments<'_>)) {
    WARNING_SINK.set(Some(sink));
}

fn emit(message: fmt::Arguments<'_>) {
    let sink = WARNING_SINK
        .get()
        .unwrap_or(|message| eprintln!("{message}"));
    sink(message);
}

/// Says that something changes what it depends on again and again, once for each place. Without that, all that people see
/// is a part of the screen that does not follow.
#[inline]
pub(super) fn report_loop(result: &FlushResult) {
    if result.cycle_detected {
        emit_loop(result.cycle_at);
    }
}

#[cold]
#[inline(never)]
fn emit_loop(at: Option<Place>) {
    let is_new = KNOWN_LOOPS.with_borrow_mut(|known| {
        let is_new = !known.contains(&at);
        if is_new {
            known.push(at);
        }
        is_new
    });
    if is_new {
        let at = at.map_or_else(String::new, |at| format!(", made at {at},"));
        emit(format_args!(
            "nativeview-view: an effect{at} keeps changing what it depends on, so it would run forever. It was stopped, and what it writes can be out of date."
        ));
    }
}

/// Says what went wrong where no `ErrorBoundary` takes it. A panic has been written out already.
#[cold]
#[inline(never)]
pub(super) fn report_error(error: &CapturedError) {
    if !error.is_panic() {
        emit(format_args!(
            "nativeview-view: no `ErrorBoundary` shows this error, and the component it comes from does not update any more: {error}"
        ));
    }
}

pub(super) fn emit_unpolled_work_warning(surface_id: SurfaceId) {
    emit(format_args!(
        "nativeview-view: surface {surface_id:?} has queued async tasks (`spawn_in_scope` / `LazyView`) but `ReactiveSurface::poll_work()` has never been called; futures will not make progress. Use `nativeview-web-runtime` or drive `ReactiveSurface::poll_work()` + `ReactiveSurface::wait_for_work()` from your host loop."
    ));
}
