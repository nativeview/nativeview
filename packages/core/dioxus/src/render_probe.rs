//! Per-component render counters for re-render regression tests.
//!
//! Components call [`record_render`] with their name at the top of their body. Without the
//! opt-in `render-probe` Cargo feature (enable it only from `[dev-dependencies]`) the call is an
//! empty `#[inline(always)]` function, so release and WASM builds pay nothing. With the feature,
//! nothing is counted unless a [`RenderProbe`] is live on the rendering thread, and an idle
//! thread pays one thread-local `Cell<bool>` read.
//!
//! ```ignore
//! let probe = RenderProbe::start();
//! harness.type_text("composer", "hi");
//! assert_eq!(probe.take().get("Sidebar"), None); // the sidebar never re-rendered
//! ```

#[cfg(feature = "render-probe")]
pub use probe::{record_render, RenderProbe};

/// No-op: render counting is compiled out without the `render-probe` feature.
#[cfg(not(feature = "render-probe"))]
#[inline(always)]
pub fn record_render(_name: &'static str) {}

#[cfg(feature = "render-probe")]
mod probe {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::marker::PhantomData;

    type Counts = BTreeMap<&'static str, u32>;

    thread_local! {
        static ACTIVE: Cell<bool> = const { Cell::new(false) };
        static COUNTS: RefCell<Option<Counts>> = const { RefCell::new(None) };
    }

    /// Counts one render of component `name` while a [`RenderProbe`] is live on this thread.
    #[inline]
    pub fn record_render(name: &'static str) {
        if !ACTIVE.with(Cell::get) {
            return;
        }
        COUNTS.with(|counts| {
            if let Some(counts) = counts.borrow_mut().as_mut() {
                *counts.entry(name).or_default() += 1;
            }
        });
    }

    /// Records renders on the current thread from [`Self::start`] until dropped. Probes nest: an
    /// inner probe counts from zero and restores the outer probe's counts when dropped. The
    /// probe is bound to its thread (`!Send + !Sync`) because the counters are thread-local.
    #[must_use = "renders are only counted while the probe is alive"]
    pub struct RenderProbe {
        outer: Option<Counts>,
        _thread_bound: PhantomData<*const ()>,
    }

    impl RenderProbe {
        /// Starts counting (from zero) on the current thread.
        pub fn start() -> Self {
            let outer = COUNTS.with(|counts| counts.borrow_mut().replace(Counts::new()));
            ACTIVE.with(|a| a.set(true));
            Self { outer, _thread_bound: PhantomData }
        }

        /// Renders per component since the start or the previous `take`, then restarts from zero.
        pub fn take(&self) -> Counts {
            COUNTS.with(|counts| counts.borrow_mut().replace(Counts::new()).unwrap_or_default())
        }
    }

    impl Drop for RenderProbe {
        fn drop(&mut self) {
            let outer = self.outer.take();
            ACTIVE.with(|a| a.set(outer.is_some()));
            COUNTS.with(|counts| *counts.borrow_mut() = outer);
        }
    }
}
