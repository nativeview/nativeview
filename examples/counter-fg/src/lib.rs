//! `examples/counter` ported to the fine-grained runtime (`nve-reactive` + `view!`).
//!
//! Same UI, same CommandBuffer kinds. Native builds implement `NveApp` (Tier-2 state via a
//! persisted signal); `wasm32` builds export the raw boundary ABI of the boundary track
//! (`nve_init`/`nve_events`/`nve_dispatch`/`nve_frame_len`, zero imports, no wasm-bindgen) so the
//! module runs under `nve_dom.js` unchanged.

use nve_reactive::{persisted, view, View};

/// `file!()` of the `view!` below: the dev server and the hot-patch test compile this file with
/// `nve_view_compiler::compile_source(SOURCE_FILE, …)` to get the same template ids.
pub const SOURCE_FILE: &str = file!();

pub fn counter_app() -> View {
    let mut count = persisted("counter/count", || 0i32);
    view! {
        view {
            style: "width: 100%; height: 100%; padding: 24px; gap: 16px; background-color: #0f172a;",
            view {
                style: "width: 100%; padding: 20px; gap: 8px; background-color: #1e293b; border-radius: 16px;",
                text { style: "color: #38bdf8; font-size: 14px;", "NATIVE VIEW ENGINE" }
                text { style: "color: #ffffff; font-size: 28px;", "Count: {count}" }
            }
            view {
                style: "width: 100%; flex-direction: row; gap: 12px;",
                pressable {
                    style: "width: 160px; height: 48px; justify-content: center; align-items: center; background-color: #2563eb; border-radius: 12px;",
                    onpress: move |_| count += 1,
                    text { style: "color: #ffffff; font-size: 16px;", "Increment +" }
                }
                pressable {
                    style: "width: 120px; height: 48px; justify-content: center; align-items: center; background-color: #334155; border-radius: 12px;",
                    onpress: move |_| count.set(0),
                    text { style: "color: #e2e8f0; font-size: 16px;", "Reset" }
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use nve_abi::{FrameId, SurfaceId};
    use nve_engine::NveApp;
    use nve_reactive::Surface;

    /// `NveApp` over the fine-grained surface: no VDOM, frames come straight from slot effects.
    pub struct CounterFgModule {
        surface: Surface,
        state: Vec<u8>,
    }

    impl NveApp for CounterFgModule {
        fn create(surface_id: SurfaceId) -> Self {
            Self { surface: Surface::new(surface_id, super::counter_app), state: Vec::new() }
        }
        fn render(&mut self, frame_id: FrameId) -> &[u8] {
            self.surface.render(frame_id)
        }
        fn dispatch_events(&mut self, encoded_events: &[u8]) -> bool {
            self.surface.dispatch(encoded_events)
        }
        fn snapshot_state(&mut self) -> &[u8] {
            self.state = nve_reactive::snapshot();
            &self.state
        }
        fn restore_state(&mut self, state: &[u8]) {
            if nve_reactive::restore(state) {
                // Persisted signals pick the staged values up when the view is rebuilt.
                self.surface.remount(super::counter_app);
            }
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub use native::CounterFgModule;

#[cfg(target_arch = "wasm32")]
mod wasm;
