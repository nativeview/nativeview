//! `Callback::render` runs in the caller's scope, so what it creates goes away with the caller.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, current_scope_id, dispose_scope, in_scope, on_cleanup, Callback,
    ReactiveRuntime, ScopeId,
};

#[test]
fn a_rendered_view_belongs_to_the_scope_it_is_mounted_in() {
    ReactiveRuntime::new().run(|| {
        let owner = create_child_scope(ScopeId::ROOT).expect("owner");
        let alive: Rc<Cell<i32>> = Rc::default();
        let count = Rc::clone(&alive);
        let row = Callback::new_in_scope(owner, move |id: u32| {
            count.set(count.get() + 1);
            let count = Rc::clone(&count);
            on_cleanup(move || count.set(count.get() - 1));
            (id, current_scope_id())
        });
        for id in 0..100 {
            let mount = create_child_scope(owner).expect("mount");
            assert_eq!(in_scope(mount, || row.render(id)), (id, mount));
            assert_eq!(alive.get(), 1);
            dispose_scope(mount);
            assert_eq!(alive.get(), 0, "nothing outlives the row");
        }
        // An event handler keeps running in the scope that created it.
        let mount = create_child_scope(owner).expect("mount");
        assert_eq!(in_scope(mount, || row.call(7)), (7, owner));
        dispose_scope(owner);
        assert_eq!(alive.get(), 0);
        assert_eq!(row.try_render(1), None, "the callback is gone with its owner");
    });
}
