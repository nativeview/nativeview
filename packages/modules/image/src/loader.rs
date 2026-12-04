//! Pluggable native/codec image decoder hook (`ImageDecodeHook`) so `nativeview-image` stays decoupled
//! from platform/GPU decoders (`skia_safe::Codec`, Apple ImageIO, Android BitmapFactory).

use std::sync::RwLock;

use crate::cache::{DecodedImage, ImageDecodeError};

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
/// across decoder execution (allocation-free up to 8 registered hooks).
pub(crate) fn decode_via_registered_loaders(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<Result<DecodedImage, ImageDecodeError>> {
    const STACK_CAP: usize = 8;
    let mut stack = [None::<ImageDecodeHook>; STACK_CAP];
    let mut count = 0usize;
    let mut overflow: Option<Vec<ImageDecodeHook>> = None;
    {
        let guard = DECODERS.read().ok()?;
        if guard.is_empty() {
            return None;
        }
        if guard.len() <= STACK_CAP {
            for (slot, &hook) in stack.iter_mut().zip(guard.iter()) {
                *slot = Some(hook);
            }
            count = guard.len();
        } else {
            overflow = Some(guard.clone());
        }
    }
    if let Some(hooks) = overflow {
        for hook in hooks {
            if let Some(res) = hook(bytes, max_edge) {
                return Some(res);
            }
        }
    } else {
        for hook in stack[..count].iter().flatten() {
            if let Some(res) = hook(bytes, max_edge) {
                return Some(res);
            }
        }
    }
    None
}
