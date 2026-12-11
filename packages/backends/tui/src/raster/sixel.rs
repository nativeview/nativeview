//! Optional Sixel graphics encoder backed by pure-Rust `icy_sixel` (`--features sixel`).

use super::blocks::PixelBuffer;

/// Returns `true` when this build includes the optional `sixel` encoder feature.
#[inline]
pub const fn sixel_supported_by_build() -> bool {
    cfg!(feature = "sixel")
}

/// Encodes `pixels` as a Sixel DCS sequence into `out`.
///
/// Returns `false` when the `sixel` Cargo feature is disabled or encoding fails (callers fall back
/// cleanly to pure-Unicode block rendering).
#[cfg(feature = "sixel")]
pub fn encode_sixel_sequence(
    pixels: &PixelBuffer<'_>,
    tmux_passthrough: bool,
    out: &mut Vec<u8>,
) -> bool {
    use icy_sixel::{sixel_encode, EncodeOptions, QuantizeMethod};

    use super::kitty::write_with_tmux_wrap;
    use super::MAX_DIRECT_PIXEL_DIM;

    if pixels.width > MAX_DIRECT_PIXEL_DIM || pixels.height > MAX_DIRECT_PIXEL_DIM {
        return false;
    }
    let Some(rgba) = pixels.tight_bytes() else {
        return false;
    };
    let opts = EncodeOptions {
        max_colors: 256,
        diffusion: 0.75,
        quantize_method: QuantizeMethod::Wu,
    };
    let Ok(encoded) = sixel_encode(rgba, pixels.width as usize, pixels.height as usize, &opts)
    else {
        return false;
    };
    write_with_tmux_wrap(out, encoded.as_bytes(), tmux_passthrough);
    true
}

/// Fallback stub when the optional `sixel` Cargo feature is not enabled.
#[cfg(not(feature = "sixel"))]
pub fn encode_sixel_sequence(
    _pixels: &PixelBuffer<'_>,
    _tmux_passthrough: bool,
    _out: &mut Vec<u8>,
) -> bool {
    false
}
