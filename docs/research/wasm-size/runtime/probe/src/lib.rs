use wasm_bindgen::prelude::*;
#[wasm_bindgen]
extern "C" { fn render(v: i32); }

#[cfg(not(any(feature = "syc", feature = "rg")))]
mod imp {
    use super::*;
    use std::cell::Cell;
    thread_local!(static C: Cell<i32> = const { Cell::new(0) });
    #[wasm_bindgen] pub fn start() { render(0) }
    #[wasm_bindgen] pub fn click() { C.with(|c| { c.set(c.get() + 1); render(c.get()) }) }
}

#[cfg(feature = "syc")]
mod imp {
    use super::*;
    use sycamore_reactive::*;
    thread_local!(static S: std::cell::Cell<Option<Signal<i32>>> = const { std::cell::Cell::new(None) });
    #[wasm_bindgen] pub fn start() {
        let root = create_root(|| {
            let s = create_signal(0);
            let d = create_memo(move || s.get() * 2);
            create_effect(move || render(d.get()));
            S.with(|c| c.set(Some(s)));
        });
        std::mem::forget(root);
    }
    #[wasm_bindgen] pub fn click() { S.with(|c| if let Some(s) = c.get() { s.set(s.get() + 1) }) }
}

#[cfg(feature = "rg")]
mod imp {
    use super::*;
    use reactive_graph::{computed::Memo, effect::Effect, owner::Owner, signal::RwSignal, traits::*};
    thread_local!(static S: std::cell::Cell<Option<RwSignal<i32>>> = const { std::cell::Cell::new(None) });
    #[wasm_bindgen] pub fn start() {
        let owner = Owner::new();
        owner.set();
        let s = RwSignal::new(0);
        let d = Memo::new(move |_| s.get() * 2);
        Effect::new_isomorphic(move |_| render(d.get()));
        S.with(|c| c.set(Some(s)));
        std::mem::forget(owner);
    }
    #[wasm_bindgen] pub fn click() { S.with(|c| if let Some(s) = c.get() { s.set(s.get_untracked() + 1) }) }
}
