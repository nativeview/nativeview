use core::{cell::Cell, fmt};
use nativeview_abi::SurfaceId;

thread_local! {
    static WARNING_SINK: Cell<Option<fn(fmt::Arguments<'_>)>> = const { Cell::new(None) };
}

/// Routes surface diagnostics to the current thread's host. Diagnostics default to stderr.
pub fn set_surface_warning_sink(sink: fn(fmt::Arguments<'_>)) {
    WARNING_SINK.set(Some(sink));
}

pub(super) fn emit_unpolled_work_warning(surface_id: SurfaceId) {
    let sink = WARNING_SINK
        .get()
        .unwrap_or(|message| eprintln!("{message}"));
    sink(format_args!(
        "nativeview-view: surface {surface_id:?} has queued async tasks (`spawn_in_scope` / `LazyView`) but `ReactiveSurface::poll_work()` has never been called; futures will not make progress. Use `nativeview-web-runtime` or drive `ReactiveSurface::poll_work()` + `ReactiveSurface::wait_for_work()` from your host loop."
    ));
}
