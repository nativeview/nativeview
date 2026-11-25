//! NVE-native fine-grained runtime (prototype, see `docs/design/fine-grained-runtime.md`).
//!
//! No virtual DOM: `view!` compiles every template at build time into pre-encoded `NVE1`
//! CommandBuffer ops (static styles parsed into typed `LayoutProps`/`StyleProps` bytes by the
//! macro, so there is no runtime CSS parser). Components are plain functions that run once.
//! Dynamic parts are signal effects that write exactly the op they own (`SetText`, `SetStyle`,
//! `SetRawProp`, `SetChildren`). Every host (web, Skia, Fabric, Apple, Android, headless) consumes
//! the frames unchanged.
//!
//! ```ignore
//! fn counter() -> View {
//!     let count = signal(0);
//!     view! {
//!         text { style: "color: #ffffff; font-size: 28px;", "Count: {count}" }
//!         pressable { onpress: move |_| count += 1, text { "Increment +" } }
//!     }
//! }
//! ```

extern crate self as nve_reactive;

mod control;
mod event;
mod frame;
#[cfg(feature = "dev")]
mod hot;
mod persist;
mod rt;
mod signal;
mod slots;
mod surface;
mod view;
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod web;

pub use control::{fnv64, Key, ListSource};
pub use event::{dispatch_event, dispatch_ring, Event};
#[cfg(feature = "dev")]
pub use hot::{patch_template, PatchError};
pub use nve_view_macro::view;
pub use persist::{persisted, restore, snapshot, Persist};
pub use rt::{stats, Stats};
pub use signal::{dispose, effect, flush, memo, scope, signal, untrack, Memo, Scope, Signal};
pub use slots::{Color, IntoColor, IntoF32, StylePatch, TextPart};
pub use surface::Surface;
pub use view::{IntoChild, Part, Template, View};

/// Items referenced by `view!` expansions. Not a stable API.
#[doc(hidden)]
pub mod __rt {
    pub use crate::control::{each, show};
    pub use crate::event::on;
    pub use crate::slots::{raw, style, text};
    pub use crate::view::{children, instantiate};
}

/// Exports `app` through the raw wasm boundary (`web.rs`); expands to nothing off `wasm32`.
#[macro_export]
macro_rules! export_web {
    ($app:path) => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nve_init(surface_id: u32) -> *const u8 {
            $crate::web::init(surface_id, $app)
        }
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nve_events(cap: usize) -> *mut u8 {
            $crate::web::events(cap)
        }
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nve_dispatch(len: usize) -> *const u8 {
            $crate::web::dispatch(len)
        }
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nve_frame_len() -> usize {
            $crate::web::frame_len()
        }
    };
}
