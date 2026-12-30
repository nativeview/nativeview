//! Comprehensive Wave 8A-1 integration tests for `nativeview-primitives` (`controls` + `craft`).

use nativeview_reactive::{
    ReactiveRuntime, ScopeId, create_child_scope, current_scope_id, dispose_scope, in_scope,
};

nativeview_test_support::install_counting_allocator!();

pub(crate) fn run_with_disposable_scope<T>(
    setup: impl FnOnce() -> T,
    after_dispose: impl FnOnce(T),
) {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let scope: ScopeId = create_child_scope(current_scope_id()).expect("child scope");
        let val = in_scope(scope, setup);
        dispose_scope(scope);
        after_dispose(val);
    });
}

mod controls;
mod craft;
