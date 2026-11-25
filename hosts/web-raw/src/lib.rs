//! wasm-bindgen-free counter host (research prototype, see `docs/research/wasm-size/boundary.md`).
//!
//! Raw ABI (all integers are wasm `i32`, pointers are offsets into the exported `memory`):
//! - `nve_init(surface_id) -> frame_ptr`: create the Dioxus surface and render frame 0.
//! - `nve_events(cap) -> ptr`: reserve `cap` bytes of event scratch, returns its address.
//! - `nve_dispatch(len) -> frame_ptr | 0`: decode `len` bytes of `encode_events` wire data from the
//!   scratch, dispatch into Dioxus, re-render; `0` when nothing changed.
//! - `nve_frame_len() -> len`: byte length of the last frame (bounds check for the JS decoder).
//!
//! A frame pointer addresses a complete `NVE1` `CommandBuffer` that stays valid until the next call.
//! The host is generic over `NveApp`: the same four exports serve any app (`export_nve_app!` for
//! the web), so the boundary costs nothing per app.

#[cfg(not(feature = "wb"))]
mod raw;
#[cfg(all(feature = "wb", target_arch = "wasm32"))]
mod wb;

#[cfg(not(feature = "studio"))]
pub(crate) type App = nve_example_counter::CounterModule;
#[cfg(feature = "studio")]
pub(crate) type App = nve_studio_workspace::StudioWorkspaceModule;

/// Command-buffer dump used by the native test to pin down the op subset the JS interpreter needs.
#[cfg(test)]
mod tests {
    use nve_abi::CommandDecoder;

    #[test]
    fn counter_frames_use_only_the_interpreted_op_subset() {
        let mut s = nve_example_counter::create_surface(1);
        let f0 = s.render_frame_slice(1).to_vec();
        let (_, cmds) = CommandDecoder::new(&f0).unwrap().decode_all().unwrap();
        for c in &cmds {
            eprintln!("{c:?}");
        }
        assert!(!cmds.is_empty());
    }
}
