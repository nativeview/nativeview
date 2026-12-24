//! Effects and cleanups keep the writer they were made for (`origins` feature, development builds
//! only).
//!
//! A modifier such as `.tab_index(move || ..)` writes from an effect that runs again long after the
//! modifier was applied. Its later writes still lead to the modifier.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_store::origins::{enter, writer};

use crate::effect::EffectFn;
use crate::scope::NodeCleanupFn;

pub(crate) fn keep_writer(run: EffectFn) -> EffectFn {
    let writer = writer();
    match run {
        EffectFn::Plain(f) => EffectFn::Plain(Rc::new(move || {
            let _writer = enter(writer);
            f();
        })),
        EffectFn::WithPayload(f) => {
            EffectFn::WithPayload(Rc::new(RefCell::new(move |payload: &mut dyn Any| {
                let _writer = enter(writer);
                (f.borrow_mut())(payload);
            })))
        }
    }
}

pub(crate) fn keep_writer_of_cleanup(run: NodeCleanupFn) -> NodeCleanupFn {
    let writer = writer();
    Box::new(move |payload, node_scope_disposing| {
        let _writer = enter(writer);
        run(payload, node_scope_disposing);
    })
}
