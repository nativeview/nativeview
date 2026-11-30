//! X5 [`ResourceLoader`]: pluggable native/codec image decoder seam so `nve-resources` stays
//! decoupled from platform/GPU decoders (`skia_safe::Codec`, Apple ImageIO, Android BitmapFactory).

use std::sync::RwLock;

use crate::image::{DecodedImage, ImageDecodeError};

/// Pluggable image decoder for formats beyond the built-in pure-Rust PNG decoder (JPEG, WebP, GIF,
/// AVIF, etc.).
pub trait ResourceLoader: Send + Sync {
    /// Attempts to decode `bytes` (optionally scaled to `max_edge`). Returns `None` if this loader
    /// does not recognize the format, or `Some(Result)` if it handled it.
    fn decode_image(
        &self,
        bytes: &[u8],
        max_edge: Option<u32>,
    ) -> Option<Result<DecodedImage, ImageDecodeError>>;
}

static LOADERS: RwLock<Vec<&'static dyn ResourceLoader>> = RwLock::new(Vec::new());

/// Registers a process-wide [`ResourceLoader`] (idempotent by pointer identity).
pub fn register_resource_loader(loader: &'static dyn ResourceLoader) {
    if let Ok(mut guard) = LOADERS.write() {
        let ptr = std::ptr::from_ref(loader) as *const ();
        if !guard
            .iter()
            .any(|existing| (std::ptr::from_ref(*existing) as *const ()) == ptr)
        {
            guard.push(loader);
        }
    }
}

/// Tries every registered [`ResourceLoader`] in registration order.
pub(crate) fn decode_via_registered_loaders(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<Result<DecodedImage, ImageDecodeError>> {
    let guard = LOADERS.read().ok()?;
    for loader in guard.iter() {
        if let Some(res) = loader.decode_image(bytes, max_edge) {
            return Some(res);
        }
    }
    None
}
