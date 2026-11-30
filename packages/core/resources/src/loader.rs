//! Pluggable native/codec image decoder hook (`ImageDecodeHook`) so `nve-resources` stays
//! decoupled from platform/GPU decoders (`skia_safe::Codec`, Apple ImageIO, Android BitmapFactory).

use std::sync::RwLock;

use crate::image::{DecodedImage, ImageDecodeError};

/// Function-pointer image decoder for formats beyond the built-in pure-Rust PNG decoder (JPEG,
/// WebP, GIF, AVIF, etc.). Returns `None` if the format is unrecognized.
pub type ImageDecodeHook =
    fn(bytes: &[u8], max_edge: Option<u32>) -> Option<Result<DecodedImage, ImageDecodeError>>;

static DECODERS: RwLock<Vec<ImageDecodeHook>> = RwLock::new(Vec::new());

/// Registers a process-wide [`ImageDecodeHook`] (idempotent by function pointer identity).
pub fn register_image_decoder(hook: ImageDecodeHook) {
    if let Ok(mut guard) = DECODERS.write() {
        let ptr = hook as usize;
        if !guard.iter().any(|existing| (*existing as usize) == ptr) {
            guard.push(hook);
        }
    }
}

/// Tries every registered [`ImageDecodeHook`] in registration order without holding the lock
/// across decoder execution.
pub(crate) fn decode_via_registered_loaders(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<Result<DecodedImage, ImageDecodeError>> {
    let snapshot: Vec<ImageDecodeHook> = {
        let guard = DECODERS.read().ok()?;
        if guard.is_empty() {
            return None;
        }
        guard.clone()
    };
    for hook in snapshot {
        if let Some(res) = hook(bytes, max_edge) {
            return Some(res);
        }
    }
    None
}
